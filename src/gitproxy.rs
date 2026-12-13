//! 本地 Git 专用智能代理
//! 只处理 git 发出的 CONNECT 请求；对 GitHub 域名内部做多 IP 轮换 + 重试，
//! 绕过 DNS 污染与间歇性连接失败。TLS 端到端，代理不解密、不需要证书。
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Default)]
pub struct ProxyStats {
    pub running: bool,
    pub port: u16,
    pub total: u64,
    pub success: u64,
    pub failed: u64,
    pub retries: u64,
    pub last_ip: String,
    pub cached_ips: Vec<String>,
}

pub struct State {
    pub stats: ProxyStats,
    cache: HashMap<String, Vec<String>>,
    /// 上次发起 DoH 刷新的时间，用于限流（失败重试时不能每次都起线程打 DoH）
    last_refresh: Option<Instant>,
    /// 各域名下各 IP 的握手失败次数（按域名 → IP → 次数），达到阈值才降级排序
    bad_ips: HashMap<String, HashMap<String, u32>>,
}

impl State {
    fn is_bad(&self, host: &str, ip: &str) -> bool {
        self.bad_ips
            .get(host)
            .and_then(|m| m.get(ip))
            .map_or(false, |n| *n >= BAD_IP_THRESHOLD)
    }

    fn mark_bad(&mut self, host: &str, ip: &str) {
        let m = self.bad_ips.entry(host.to_string()).or_default();
        *m.entry(ip.to_string()).or_insert(0) += 1;
    }

    fn mark_good(&mut self, host: &str, ip: &str) {
        if let Some(m) = self.bad_ips.get_mut(host) {
            m.remove(ip);
        }
    }
}

/// DoH 刷新最小间隔
const REFRESH_MIN_INTERVAL: Duration = Duration::from_secs(30);
/// 单次 TCP 连接超时
const CONNECT_TIMEOUT: Duration = Duration::from_millis(2000);
/// 单个请求连接上游的总时间预算：旧实现是 4 轮 × 全部 IP × 2.5s，最坏接近 100 秒，
/// git 早就自己超时了，重试等于没起作用
const CONNECT_BUDGET: Duration = Duration::from_millis(8000);
/// TLS 握手成功后上游至少会回这么多字节（ServerHello + 证书链通常 1.5KB 以上）。
/// 客户端已发数据而上游回得比这还少就断开，基本可判定握手失败。
const TLS_HANDSHAKE_MIN_REPLY: u64 = 512;
/// 同一 IP 握手失败达到这么多次才降级排序。
/// 单次失败可能是用户取消操作等偶发情况，立刻换 IP 反而会跳到本网络下同样不可用的 IP。
const BAD_IP_THRESHOLD: u32 = 2;

static PROXY_STATE: OnceLock<Arc<Mutex<State>>> = OnceLock::new();

/// 本机代理身份探针：GUI 与 `--mcp` 是两个独立进程，谁先起来谁持有 17891 端口，
/// 另一个通过 GET /__accel_probe 确认端口上是本工具的代理，而不是别的程序。
const PROBE_TOKEN: &str = "github-accelerator-proxy/1";
/// 绑定端口被占用时的重试次数与间隔：覆盖两个进程同时启动、旧 owner 正在退出的竞争窗口。
const BIND_RETRIES: u32 = 5;
const BIND_RETRY_INTERVAL: Duration = Duration::from_millis(120);
/// owner 退出后，共享进程每隔多久检查一次并尝试接管端口。
const TAKEOVER_INTERVAL: Duration = Duration::from_secs(2);

/// 无 SNI 模式用的证书校验器：连接目标是 DoH 验证过的 GitHub 官方 IP，
/// 且用 IP 作为 ServerName（本来就没有主机名可校验），因此跳过标准主机名验证。
/// 等价于此前的 Python 原型 CERT_NONE；TLS 加密本身仍然有效。
#[derive(Debug)]
struct NoCertVerifier {
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for NoCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// 无 SNI 连接用的 rustls 配置（进程内只建一次）
fn nosni_tls_config() -> Arc<ClientConfig> {
    static TLS_CFG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    // ring 暂不支持后量子算法，但对 GitHub 的常规 TLS 连接无影响
    #[allow(deprecated)]
    let make_provider = || Arc::new(rustls::crypto::ring::default_provider());
    TLS_CFG
        .get_or_init(|| {
            let provider = make_provider();
            Arc::new(
                ClientConfig::builder_with_provider(provider.clone())
                    .with_safe_default_protocol_versions()
                    .expect("rustls 默认协议版本配置失败")
                    .dangerous()
                    .with_custom_certificate_verifier(Arc::new(NoCertVerifier { provider }))
                    .with_no_client_auth(),
            )
        })
        .clone()
}

/// 探测指定端口上是否已经运行着本工具的代理。
/// 只连 127.0.0.1，发一个专用探针请求，靠响应里的 token 确认是自己人，
/// 避免把别的程序占用的端口误当成代理而静默跳过启动。
fn probe_proxy(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_millis(300)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    let req = format!(
        "GET /__accel_probe HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        port
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 512];
    match stream.read(&mut buf) {
        Ok(n) => String::from_utf8_lossy(&buf[..n]).contains(PROBE_TOKEN),
        Err(_) => false,
    }
}

/// 把监听循环挂到一个 listener 上。owner 进程和接管者共用这一段。
fn serve_listener(listener: TcpListener, state: Arc<Mutex<State>>) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            if let Ok(client) = stream {
                let s = state.clone();
                thread::spawn(move || handle_client(client, s));
            }
        }
    });
}

/// 共享模式：端口上已有本工具的另一个进程在服务。
/// 本进程不再重复 bind，但保持 PROXY_STATE 为 running，让 gitproxy_enable / status 照常工作；
/// 同时开守护线程，一旦 owner 退出（端口消失）就抢注接管，避免代理随 owner 一起死掉。
fn serve_shared(port: u16, state: Arc<Mutex<State>>) {
    thread::spawn(move || loop {
        thread::sleep(TAKEOVER_INTERVAL);
        if probe_proxy(port) {
            continue; // owner 还活着
        }
        // owner 已退出：抢注端口。抢不到说明别的共享者先接管了，下一轮继续等。
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            serve_listener(listener, state.clone());
            let warm = state.clone();
            thread::spawn(move || refresh_cache(&warm, None));
            break;
        }
    });
}

/// 启动代理服务器（非阻塞，在后台线程运行）。
/// GUI 与 --mcp 是两个进程，都会调用这里；通过 probe + takeover 保证只有一个真正 bind，
/// 另一个共享同一端口，避免 os error 10048 让整个功能显示“启动失败”。
pub fn start(port: u16) -> Result<(), String> {
    let state = Arc::new(Mutex::new(State {
        stats: ProxyStats {
            running: true,
            port,
            ..Default::default()
        },
        cache: HashMap::new(),
        last_refresh: None,
        bad_ips: HashMap::new(),
    }));
    let _ = PROXY_STATE.set(state.clone());

    // 竞争窗口内重试 bind：两个进程几乎同时启动时，占位方可能还没进入 accept，
    // 也可能旧 owner 刚退出、端口处于 TIME_WAIT。重试若干次再判定。
    let mut listener = None;
    let mut last_err = None;
    for _ in 0..BIND_RETRIES {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => {
                listener = Some(l);
                break;
            }
            Err(e) => {
                last_err = Some(e);
                thread::sleep(BIND_RETRY_INTERVAL);
            }
        }
    }

    match listener {
        Some(listener) => {
            let warm = state.clone();
            thread::spawn(move || refresh_cache(&warm, None));
            serve_listener(listener, state);
        }
        None => {
            // 端口被占：只有确认是本工具自己的代理才共享，其它程序占用仍是真错误。
            if probe_proxy(port) {
                serve_shared(port, state);
            } else {
                let detail = last_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "未知错误".into());
                return Err(format!("代理端口 {} 启动失败: {}", port, detail));
            }
        }
    }
    Ok(())
}

pub fn get_stats() -> Option<ProxyStats> {
    PROXY_STATE
        .get()
        .map(|s| s.lock().map(|st| st.stats.clone()).unwrap_or_default())
}

fn handle_client(mut client: TcpStream, state: Arc<Mutex<State>>) {
    // 请求头阶段加超时，避免半开连接一直占着线程；进入隧道前再放开
    let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(match client.try_clone() {
        Ok(c) => c,
        Err(_) => return,
    });
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() || first.is_empty() {
        return;
    }
    let mut headers: Vec<String> = Vec::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                if line == "\r\n" || line == "\n" {
                    break;
                }
                headers.push(line);
            }
            Err(_) => return,
        }
    }

    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0];
    let target = parts[1];

    // 跨进程共享探针：GUI / --mcp 两个进程靠它确认 17891 上是本工具的代理，
    // 从而安全地共享端口而不是互相报 os error 10048。
    if method == "GET" && (target == "/__accel_probe" || target.starts_with("/__accel_probe?")) {
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\n\
             Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
            PROBE_TOKEN.len(), PROBE_TOKEN
        );
        let _ = client.write_all(response.as_bytes());
        return;
    }

    // 浏览器加速用的 PAC 脚本：浏览器访问 AutoConfigURL 时发的是普通 GET，
    // 由本代理直接提供，避免再起一个 HTTP 服务或往磁盘落文件。
    if method == "GET" && (target == "/proxy.pac" || target.starts_with("/proxy.pac?")) {
        let body = crate::browser::pac_script();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ns-proxy-autoconfig; charset=utf-8\r\n\
             Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
            body.len(), body
        );
        let _ = client.write_all(response.as_bytes());
        return;
    }

    if method != "CONNECT" {
        // 无 SNI 模式（URL 重写）：目标是绝对 URL，形如
        //   GET http://127.0.0.1:17891/https://github.com/xxx HTTP/1.1
        // 客户端用普通 HTTP 连本代理，代理侧用官方 IP + 空 SNI + Host 头重建 HTTPS 请求。
        // 这样绕过基于 SNI 的阻断；CONNECT 隧道模式做不到（Schannel 不接受无 SNI 上游）。
        let url_target = target.trim_start_matches('/');
        if url_target.starts_with("http://") || url_target.starts_with("https://") {
            handle_nosni_relay(&mut client, &mut reader, method, url_target, &headers, &state);
            return;
        }
        let _ = client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let _ = client.set_read_timeout(None);

    let (host, port) = match target.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(443)),
        None => (target.to_string(), 443),
    };

    if let Ok(mut st) = state.lock() {
        st.stats.total += 1;
    }

    let is_github = is_github_host(&host);
    let upstream = if is_github {
        connect_with_retry(&host, port, &state)
    } else {
        // 非 GitHub 域名：走系统 DNS 直连，避免影响其他仓库
        direct_connect(&host, port).map(|s| (s, host.clone()))
    };

    match upstream {
        Some((mut upstream, ip)) => {
            if let Ok(mut st) = state.lock() {
                st.stats.last_ip = ip.clone();
            }
            if client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .is_err()
            {
                return;
            }
            // 读请求头时已被 BufReader 缓冲的客户端数据必须先转发，否则这部分数据会丢
            let pending = reader.buffer().to_vec();
            if !pending.is_empty() {
                let _ = upstream.write_all(&pending);
            }
            let (c2u, u2c) = tunnel(client, upstream);
            // TCP 连得上不代表 TLS 握手能成功（IP 不服务该域名、中间设备干扰）。
            // 隧道是裸转发，代理看不到握手结果，只能从字节数推断：
            // 客户端已发数据、上游却几乎没回任何字节就断开 → 握手失败，下次换 IP。
            if is_github {
                if let Ok(mut st) = state.lock() {
                    if c2u > 0 && u2c < TLS_HANDSHAKE_MIN_REPLY {
                        st.mark_bad(&host, &ip);
                    } else if u2c >= TLS_HANDSHAKE_MIN_REPLY {
                        st.mark_good(&host, &ip);
                    }
                }
            }
        }
        None => {
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
            if let Ok(mut st) = state.lock() {
                st.stats.failed += 1;
            }
            let s = state.clone();
            let h = host.clone();
            thread::spawn(move || refresh_cache(&s, Some(&h)));
        }
    }
}

fn direct_connect(host: &str, port: u16) -> Option<TcpStream> {
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    for addr in addrs {
        if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_millis(4000)) {
            let _ = s.set_nodelay(true);
            return Some(s);
        }
    }
    None
}

fn connect_with_retry(
    host: &str,
    port: u16,
    state: &Arc<Mutex<State>>,
) -> Option<(TcpStream, String)> {
    let ips = resolve_ips(host, state);
    let deadline = Instant::now() + CONNECT_BUDGET;
    let mut retries = 0u64;
    for _round in 0..2 {
        for ip in &ips {
            if Instant::now() >= deadline {
                break;
            }
            let addr: SocketAddr = match format!("{}:{}", ip, port).parse() {
                Ok(a) => a,
                Err(_) => continue,
            };
            match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    if let Ok(mut st) = state.lock() {
                        st.stats.success += 1;
                        st.stats.retries += retries;
                    }
                    return Some((s, ip.clone()));
                }
                Err(_) => retries += 1,
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    if let Ok(mut st) = state.lock() {
        st.stats.retries += retries;
    }
    None
}

fn resolve_ips(host: &str, state: &Arc<Mutex<State>>) -> Vec<String> {
    // DoH 实测到的 IP 优先，硬编码兜底放最后：
    // 失效的兜底 IP 排在前面会先白白吃掉连接超时，真正可用的 IP 反而排不上。
    let mut ips: Vec<String> = Vec::new();
    if let Ok(st) = state.lock() {
        if let Some(cached) = st.cache.get(host) {
            ips.extend(cached.iter().cloned());
        }
        // 缓存没有该域名（如 api.github.com）时现场 DoH 查询，只保留 GitHub 官方段。
        // 否则会落到下面的通用兜底 IP（185.199.x = Pages），导致 API 请求 404。
        if ips.is_empty() {
            let fresh: Vec<String> = crate::network::doh_query(host)
                .into_iter()
                .filter(|ip| is_official_github_ip(ip))
                .collect();
            ips.extend(fresh);
        }
        // 兜底按域名取（gist/codeload 与 github.com 不在同一组 IP 上，用通用 IP 会 TLS 握手失败）
        for ip in crate::network::get_fallback_ips(host) {
            if !ips.contains(&ip) {
                ips.push(ip);
            }
        }
        // 握手失败过的 IP 排到末尾，但仍保留：全部都失败过时也不至于无 IP 可试
        if ips.iter().any(|ip| st.is_bad(host, ip)) {
            ips.sort_by_key(|ip| st.is_bad(host, ip));
        }
    }
    ips
}

fn refresh_cache(state: &Arc<Mutex<State>>, focus: Option<&str>) {
    {
        let mut st = match state.lock() {
            Ok(s) => s,
            Err(_) => return,
        };
        if st
            .last_refresh
            .map_or(false, |t| t.elapsed() < REFRESH_MIN_INTERVAL)
        {
            return;
        }
        st.last_refresh = Some(Instant::now());
    }
    let mut hosts: Vec<&str> = vec![
        "github.com",
        "codeload.github.com",
        "raw.githubusercontent.com",
    ];
    if let Some(f) = focus {
        if !hosts.contains(&f) {
            hosts.insert(0, f);
        }
    }
    let mut new_cache = HashMap::new();
    for h in hosts {
        let ips: Vec<String> = crate::network::doh_query(h)
            .into_iter()
            .filter(|ip| is_official_github_ip(ip))
            .collect();
        if !ips.is_empty() {
            new_cache.insert(h.to_string(), ips);
        }
    }
    if let Ok(mut st) = state.lock() {
        let mut all = Vec::new();
        for ips in new_cache.values() {
            for ip in ips {
                if !all.contains(ip) {
                    all.push(ip.clone());
                }
            }
        }
        st.stats.cached_ips = all;
        st.cache.extend(new_cache);
    }
}

/// 只保留 GitHub 官方网段，过滤 DNS 污染返回的假 IP
fn is_official_github_ip(ip: &str) -> bool {
    let parts: Vec<&str> = ip.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    let a = parts[0].parse::<u8>().unwrap_or(0);
    let b = parts[1].parse::<u8>().unwrap_or(0);
    matches!((a, b),
        (140, 82) | (192, 30) | (185, 199) | (20, 205) | (20, 6) | (20, 26) | (20, 27)
    )
}

fn is_github_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    // 后缀必须带前导点，否则 evilgithubusercontent.com 也会被当成 GitHub
    h == "github.com"
        || h.ends_with(".github.com")
        || h.ends_with(".githubusercontent.com")
        || h.ends_with(".githubassets.com")
}

/// 双向转发，返回 (客户端→上游字节数, 上游→客户端字节数)
fn tunnel(client: TcpStream, upstream: TcpStream) -> (u64, u64) {
    let mut c_read = match client.try_clone() {
        Ok(c) => c,
        Err(_) => return (0, 0),
    };
    let mut c_write = match client.try_clone() {
        Ok(c) => c,
        Err(_) => return (0, 0),
    };
    let mut u_read = match upstream.try_clone() {
        Ok(u) => u,
        Err(_) => return (0, 0),
    };
    let mut u_write = match upstream.try_clone() {
        Ok(u) => u,
        Err(_) => return (0, 0),
    };

    let c2u = Arc::new(AtomicU64::new(0));
    let u2c = Arc::new(AtomicU64::new(0));

    let c2u_t = c2u.clone();
    let t1 = thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match c_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if u_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    c2u_t.fetch_add(n as u64, Ordering::Relaxed);
                }
            }
        }
        let _ = u_write.shutdown(Shutdown::Write);
    });

    let u2c_t = u2c.clone();
    let t2 = thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match u_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if c_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    u2c_t.fetch_add(n as u64, Ordering::Relaxed);
                }
            }
        }
        let _ = c_write.shutdown(Shutdown::Write);
    });

    let _ = t1.join();
    let _ = t2.join();
    (c2u.load(Ordering::Relaxed), u2c.load(Ordering::Relaxed))
}

/// 无 SNI 转发（URL 重写模式）的核心实现。
///
/// 客户端用普通 HTTP 把完整目标 URL 放在请求行里发过来：
///   GET http://127.0.0.1:17891/https://github.com/owner/repo HTTP/1.1
///   Host: 127.0.0.1:17891
/// 代理解析出真实目标 `https://github.com/owner/repo`，用 DoH 得到的官方 IP
/// 建立一条 **不发送 SNI** 的 TLS 连接（ServerName 用 IP 字面量），再把
/// Host 头改成真实域名转进去。DPI 看不到域名，握手照常完成。
fn handle_nosni_relay(
    client: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    method: &str,
    target: &str,
    headers: &[String],
    state: &Arc<Mutex<State>>,
) {
    if let Ok(mut st) = state.lock() {
        st.stats.total += 1;
    }

    let (is_https, host, port, path) = match parse_abs_url(target) {
        Some(v) => v,
        None => {
            let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
            return;
        }
    };

    if !is_github_host(&host) {
        // 无 SNI 只对 GitHub 系域名生效，其他域名拒绝，避免被当成开放代理滥用
        let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    }

    // 读取请求体（POST/PUT 的 git push 需要）
    let content_len = headers
        .iter()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    let mut body = vec![0u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body).is_err() {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Body\r\nContent-Length: 0\r\n\r\n");
        return;
    }

    let ips = resolve_ips(&host, state);
    let mut stream: Option<StreamOwned<ClientConnection, TcpStream>> = None;
    let mut used_ip = String::new();
    let deadline = Instant::now() + CONNECT_BUDGET;
    for ip in ips {
        if Instant::now() >= deadline {
            break;
        }
        let addr: SocketAddr = match format!("{}:{}", ip, port).parse() {
            Ok(a) => a,
            Err(_) => continue,
        };
        let tcp = match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => s,
            Err(_) => continue,
        };
        if !is_https {
            // 明文 http 目标：极少用（GitHub 会 301 到 https），仍按 IP 直连处理
            // 这里直接放弃，交给上层报错；GitHub 全站强制 https
            continue;
        }
        // 关键：ServerName 用 IP 字面量 → rustls 不发送 SNI
        let ip_addr: IpAddr = match ip.parse() {
            Ok(a) => a,
            Err(_) => continue,
        };
        let server_name = match ServerName::IpAddress(ip_addr.into()).try_into() {
            Ok(n) => n,
            Err(_) => continue,
        };
        let conn = match ClientConnection::new(nosni_tls_config(), server_name) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let _ = tcp.set_nodelay(true);
        stream = Some(StreamOwned::new(conn, tcp));
        used_ip = ip.clone();
        break;
    }

    let Some(mut upstream) = stream else {
        if let Ok(mut st) = state.lock() {
            st.stats.failed += 1;
        }
        let _ = client.write_all(b"HTTP/1.1 502 No Upstream\r\nContent-Length: 0\r\n\r\n");
        return;
    };

    // 重建请求行：去掉代理注入的绝对 URL 前缀，只留真实路径；Host 换成目标域名。
    // 过滤掉 hop-by-hop 头，避免把代理相关的头透传出去。
    let mut request = format!("{} {} HTTP/1.1\r\nHost: {}\r\n", method, path, host);
    for line in headers {
        if let Some((k, v)) = line.split_once(':') {
            let lower = k.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "host"
                    | "proxy-connection"
                    | "proxy-authorization"
                    | "content-length"
                    | "transfer-encoding"
                    | "accept-encoding"
            ) {
                continue;
            }
            request.push_str(k);
            request.push(':');
            request.push_str(v);
            if !v.ends_with("\r\n") && !v.ends_with('\n') {
                request.push_str("\r\n");
            }
        }
    }
    request.push_str("Connection: close\r\n");
    if content_len > 0 {
        request.push_str(&format!("Content-Length: {}\r\n", content_len));
    }
    request.push_str("\r\n");

    if upstream.write_all(request.as_bytes()).is_err()
        || (!body.is_empty() && upstream.write_all(&body).is_err())
    {
        if let Ok(mut st) = state.lock() {
            st.stats.failed += 1;
        }
        return;
    }

    // 上游 → 客户端。GitHub 的响应是 chunked 且连接 keep-alive，不能靠 TCP 关闭
    // 判断 body 结束（否则 rustls 会一直等 close_notify 直到客户端超时）。
    // 按 HTTP 语义解析：读响应头 → chunked 读到 0 块 / content-length 读定长。
    let mut up_reader = BufReader::new(upstream);
    let _ = relay_http_response(&mut up_reader, client);

    if let Ok(mut st) = state.lock() {
        st.stats.success += 1;
        st.stats.last_ip = used_ip;
    }
}

/// 按 HTTP 语义把上游响应转发给客户端，返回转发的字节数。
/// 关键是精确判断 body 结束点：chunked 读到 0 长度块，否则按 content-length，
/// 二者都没有才读到 EOF。绝不依赖 TCP 关闭（GitHub keep-alive 不会主动关）。
fn relay_http_response<R: Read>(up: &mut BufReader<R>, client: &mut TcpStream) -> usize {
    let mut total = 0usize;

    // 1. 读响应头（含状态行），原样转发
    let mut head = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        match up.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                head.extend_from_slice(line.as_bytes());
                if line == "\r\n" || line == "\n" {
                    break;
                }
            }
        }
    }
    if head.is_empty() || client.write_all(&head).is_err() {
        return 0;
    }
    total += head.len();

    let head_text = String::from_utf8_lossy(&head).to_ascii_lowercase();
    let is_chunked = head_text.contains("transfer-encoding: chunked");
    let content_len: Option<usize> = head_text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        if k.trim() == "content-length" {
            v.trim().parse().ok()
        } else {
            None
        }
    });

    if is_chunked {
        // 2a. chunked：逐块读，转发时保留 chunk 格式（客户端要自行解析）
        let mut buf = vec![0u8; 16384];
        loop {
            // 读 chunk 大小行（可能带扩展，取分号前）
            let mut size_line = String::new();
            match up.read_line(&mut size_line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if client.write_all(size_line.as_bytes()).is_err() {
                break;
            }
            total += size_line.len();
            let size_str = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_str, 16).unwrap_or(0);
            if size == 0 {
                // 读掉尾部（可能的 trailer 头 + 空行），原样转发
                loop {
                    let mut tail = String::new();
                    match up.read_line(&mut tail) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if client.write_all(tail.as_bytes()).is_err() {
                        break;
                    }
                    total += tail.len();
                    if tail == "\r\n" || tail == "\n" {
                        break;
                    }
                }
                break;
            }
            let mut remaining = size;
            while remaining > 0 {
                let want = remaining.min(buf.len());
                match up.read(&mut buf[..want]) {
                    Ok(0) => return total,
                    Ok(n) => {
                        if client.write_all(&buf[..n]).is_err() {
                            return total;
                        }
                        remaining -= n;
                        total += n;
                    }
                    Err(_) => return total,
                }
            }
            // chunk 数据后的 CRLF
            let mut crlf = [0u8; 2];
            let mut got = 0;
            while got < 2 {
                match up.read(&mut crlf[got..]) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(_) => break,
                }
            }
            if got > 0 {
                let _ = client.write_all(&crlf[..got]);
                total += got;
            }
        }
    } else if let Some(n) = content_len {
        // 2b. 定长 body
        let mut buf = vec![0u8; 16384];
        let mut remaining = n;
        while remaining > 0 {
            let want = remaining.min(buf.len());
            match up.read(&mut buf[..want]) {
                Ok(0) => break,
                Ok(k) => {
                    if client.write_all(&buf[..k]).is_err() {
                        break;
                    }
                    remaining -= k;
                    total += k;
                }
                Err(_) => break,
            }
        }
    } else {
        // 2c. 都没有：读到 EOF
        let mut buf = [0u8; 16384];
        loop {
            match up.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if client.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    total += n;
                }
            }
        }
    }
    total
}

/// 解析 URL 重写模式下的绝对目标 URL。
/// 形如 `https://github.com/owner/repo?x=1` → (true, "github.com", 443, "/owner/repo?x=1")
fn parse_abs_url(target: &str) -> Option<(bool, String, u16, String)> {
    let (is_https, rest) = if let Some(r) = target.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = target.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let slash = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..slash];
    let path = if slash < rest.len() {
        rest[slash..].to_string()
    } else {
        "/".to_string()
    };
    if authority.is_empty() {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(if is_https { 443 } else { 80 })),
        None => (authority.to_string(), if is_https { 443 } else { 80 }),
    };
    Some((is_https, host, port, path))
}
