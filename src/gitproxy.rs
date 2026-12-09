//! 本地 Git 专用智能代理
//! 只处理 git 发出的 CONNECT 请求；对 GitHub 域名内部做多 IP 轮换 + 重试，
//! 绕过 DNS 污染与间歇性连接失败。TLS 端到端，代理不解密、不需要证书。
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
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
    cache_time: Instant,
}

static PROXY_STATE: OnceLock<Arc<Mutex<State>>> = OnceLock::new();

/// 启动代理服务器（非阻塞，在后台线程运行）
pub fn start(port: u16) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("代理端口 {} 启动失败: {}", port, e))?;
    let state = Arc::new(Mutex::new(State {
        stats: ProxyStats {
            running: true,
            port,
            ..Default::default()
        },
        cache: HashMap::new(),
        cache_time: Instant::now(),
    }));
    let _ = PROXY_STATE.set(state.clone());

    let warm = state.clone();
    thread::spawn(move || refresh_cache(&warm, None));

    thread::spawn(move || {
        for stream in listener.incoming() {
            if let Ok(client) = stream {
                let s = state.clone();
                thread::spawn(move || handle_client(client, s));
            }
        }
    });
    Ok(())
}

pub fn get_stats() -> Option<ProxyStats> {
    PROXY_STATE
        .get()
        .map(|s| s.lock().map(|st| st.stats.clone()).unwrap_or_default())
}

fn handle_client(mut client: TcpStream, state: Arc<Mutex<State>>) {
    let mut reader = BufReader::new(match client.try_clone() {
        Ok(c) => c,
        Err(_) => return,
    });
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() || first.is_empty() {
        return;
    }
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                if line == "\r\n" || line == "\n" {
                    break;
                }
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

    if method != "CONNECT" {
        let _ = client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
        return;
    }

    let (host, port) = match target.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(443)),
        None => (target.to_string(), 443),
    };

    if let Ok(mut st) = state.lock() {
        st.stats.total += 1;
    }

    let upstream = if is_github_host(&host) {
        connect_with_retry(&host, port, &state)
    } else {
        // 非 GitHub 域名：走系统 DNS 直连，避免影响其他仓库
        direct_connect(&host, port).map(|s| (s, host.clone()))
    };

    match upstream {
        Some((upstream, ip)) => {
            if let Ok(mut st) = state.lock() {
                st.stats.last_ip = ip;
            }
            if client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .is_err()
            {
                return;
            }
            tunnel(client, upstream);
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
    let mut retries = 0u64;
    for _round in 0..4 {
        for ip in &ips {
            let addr: SocketAddr = match format!("{}:{}", ip, port).parse() {
                Ok(a) => a,
                Err(_) => continue,
            };
            match TcpStream::connect_timeout(&addr, Duration::from_millis(2500)) {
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
        thread::sleep(Duration::from_millis(200));
    }
    if let Ok(mut st) = state.lock() {
        st.stats.retries += retries;
    }
    None
}

fn resolve_ips(host: &str, state: &Arc<Mutex<State>>) -> Vec<String> {
    let mut ips: Vec<String> = Vec::new();
    let fallback: Vec<&str> = if host == "github.com" || host == "www.github.com" {
        vec![
            "140.82.112.3", "140.82.113.3", "140.82.114.3", "140.82.121.3",
            "20.205.243.166", "20.6.7.17",
        ]
    } else if host.ends_with("githubusercontent.com") || host.ends_with("githubassets.com") {
        vec![
            "185.199.108.133", "185.199.109.133", "185.199.110.133", "185.199.111.133",
        ]
    } else {
        vec!["140.82.112.3", "20.205.243.166"]
    };
    for ip in fallback {
        ips.push(ip.to_string());
    }
    if let Ok(st) = state.lock() {
        if let Some(cached) = st.cache.get(host) {
            for ip in cached {
                if !ips.contains(ip) {
                    ips.push(ip.clone());
                }
            }
        }
    }
    ips
}

fn refresh_cache(state: &Arc<Mutex<State>>, focus: Option<&str>) {
    let mut hosts: Vec<&str> = vec![
        "github.com",
        "codeload.github.com",
        "raw.githubusercontent.com",
    ];
    if let Some(f) = focus {
        hosts.insert(0, f);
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
        st.cache_time = Instant::now();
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
    h == "github.com"
        || h.ends_with(".github.com")
        || h.ends_with("githubusercontent.com")
        || h.ends_with("githubassets.com")
}

fn tunnel(client: TcpStream, upstream: TcpStream) {
    let mut c_read = match client.try_clone() {
        Ok(c) => c,
        Err(_) => return,
    };
    let mut c_write = match client.try_clone() {
        Ok(c) => c,
        Err(_) => return,
    };
    let mut u_read = match upstream.try_clone() {
        Ok(u) => u,
        Err(_) => return,
    };
    let mut u_write = match upstream.try_clone() {
        Ok(u) => u,
        Err(_) => return,
    };

    let t1 = thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match c_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if u_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = u_write.shutdown(Shutdown::Write);
    });

    let t2 = thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match u_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if c_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = c_write.shutdown(Shutdown::Write);
    });

    let _ = t1.join();
    let _ = t2.join();
}
