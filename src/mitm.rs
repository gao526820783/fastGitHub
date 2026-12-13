//! 浏览器 MITM 加速：本地根 CA + hosts 指向 127.0.0.1 + nginx 在 443 终止 TLS。
//!
//! 与 `browser.rs`（系统 PAC）的区别：PAC 只是让浏览器把请求交给本地代理，
//! TLS 仍由浏览器端到端完成，SNI 照样暴露在链路上，遇到基于 SNI 的阻断无效。
//!
//! 本模块参照 SteamTools（FastGithub）的做法：
//!   1. 本地根 CA 装进系统受信任根存储
//!   2. hosts 把 GitHub 域名指向 127.0.0.1，浏览器照常访问 https://github.com
//!   3. nginx 在 443 终止 TLS，按真实 IP + 空 SNI + 真实 Host 头连上游
//!
//! 关键：全程不改写任何 URL。浏览器看到的就是真实的 https://github.com，
//! CSP / Set-Cookie / SSR 内嵌 JSON 数据值全部原样透传，React hydration 不会中断。
//! 靠 sub_filter 改写绝对 URL 的方案会把 JSON 数据值改坏，页面永远停在骨架屏。
use crate::utils::{get_app_dir, get_hosts_path, is_admin, read_bytes, strip_marked_block};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;

// 与 hosts.rs 的加速块标记刻意区分，避免互相误删
const MARKER_BEGIN: &[u8] = b"# >>> GitHub Accelerator MITM BEGIN >>>";
const MARKER_END: &[u8] = b"# <<< GitHub Accelerator MITM END <<<";

const CA_SUBJECT: &str = "GitHub Accelerator Root CA";

/// 证书 SAN 用通配符覆盖 github.com / *.github.com / *.githubusercontent.com /
/// *.githubassets.com，这里只需列出实际会被访问的域名。
const MITM_DOMAINS: &[&str] = &[
    "github.com",
    "www.github.com",
    "api.github.com",
    "codeload.github.com",
    "gist.github.com",
    "collector.github.com",
    "github.githubassets.com",
    "raw.githubusercontent.com",
    "avatars.githubusercontent.com",
    "objects.githubusercontent.com",
    "user-images.githubusercontent.com",
    "camo.githubusercontent.com",
];

#[derive(Debug, Clone, Serialize)]
pub struct MitmStatus {
    pub certs_ready: bool,
    pub ca_installed: bool,
    pub hosts_written: bool,
    pub nginx_running: bool,
    pub admin: bool,
    /// PAC 浏览器加速是否开着；两者同时开会互相干扰
    pub pac_enabled: bool,
}

fn nginx_dir() -> PathBuf {
    get_app_dir().join("nginx")
}

fn cert_dir() -> PathBuf {
    nginx_dir().join("certs")
}

fn ca_crt() -> PathBuf {
    cert_dir().join("ca.crt")
}

fn certs_ready() -> bool {
    let d = cert_dir();
    d.join("ca.crt").exists() && d.join("server.crt").exists() && d.join("server.key").exists()
}

fn ca_installed() -> bool {
    let (_, out, _) = crate::utils::run_command("certutil", &["-user", "-store", "Root"]);
    out.contains(CA_SUBJECT)
}

fn hosts_written() -> bool {
    crate::utils::bytes_contains(&read_bytes(&get_hosts_path()), MARKER_BEGIN)
}

fn nginx_running() -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], 443));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

pub fn status() -> MitmStatus {
    MitmStatus {
        certs_ready: certs_ready(),
        ca_installed: ca_installed(),
        hosts_written: hosts_written(),
        nginx_running: nginx_running(),
        admin: is_admin(),
        pac_enabled: crate::browser::status().enabled,
    }
}

/// 证书缺失时用纯 Rust 现场生成（不依赖 openssl / Git for Windows）。
///
/// 旧实现调用外部 openssl 且用相对路径 `-keyout ca.key`，而 run_command 不设工作目录，
/// 证书被写到 exe 所在目录、certs_ready() 却去 nginx\certs\ 找，导致永远报“证书不完整”。
/// 分发到没有 Git 的机器上更是直接找不到 openssl。改用 rcgen 在进程内生成，
/// 既修掉路径 bug，又让安装包无需任何外部依赖。
///
/// 证书按机生成：CA 私钥只在本地留存，绝不随安装包分发，避免所有用户共用同一把根私钥。
fn ensure_certs() -> Result<(), String> {
    if certs_ready() {
        return Ok(());
    }
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer,
        KeyPair, KeyUsagePurpose,
    };
    use time::{Duration, OffsetDateTime};

    let dir = cert_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建证书目录失败：{e}"))?;
    let day = Duration::days(1);
    let yesterday = OffsetDateTime::now_utc().checked_sub(day).unwrap_or(OffsetDateTime::now_utc());

    // 根 CA：CA:true、可签发证书，10 年有效期。
    // 用 CertifiedIssuer 同时拿到自签证书和签发器，供服务器证书签名。
    let mut ca_params = CertificateParams::new(Vec::new())
        .map_err(|e| format!("创建根 CA 参数失败：{e}"))?;
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
    ];
    ca_params.not_before = yesterday;
    ca_params.not_after = OffsetDateTime::now_utc() + Duration::days(3650);
    ca_params.distinguished_name.push(DnType::CountryName, "CN");
    ca_params.distinguished_name.push(DnType::OrganizationName, "GitHub Accelerator");
    ca_params.distinguished_name.push(DnType::CommonName, CA_SUBJECT);
    let ca_key = KeyPair::generate().map_err(|e| format!("生成根 CA 密钥失败：{e}"))?;
    let ca_pem = ca_params
        .self_signed(&ca_key)
        .map_err(|e| format!("签发根 CA 失败：{e}"))?
        .pem();
    let ca_key_pem = ca_key.serialize_pem();
    let issuer = Issuer::new(ca_params, ca_key);

    // 服务器证书：SAN 覆盖全部加速域名，由根 CA 签发，有效期 825 天
    let san: Vec<String> = MITM_DOMAINS.iter().map(|d| d.to_string()).collect();
    let mut server_params = CertificateParams::new(san)
        .map_err(|e| format!("创建服务器证书参数失败：{e}"))?;
    server_params.is_ca = IsCa::NoCa;
    server_params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    server_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    server_params.use_authority_key_identifier_extension = true;
    server_params.not_before = yesterday;
    server_params.not_after = OffsetDateTime::now_utc() + Duration::days(825);
    server_params.distinguished_name.push(DnType::CountryName, "CN");
    server_params.distinguished_name.push(DnType::OrganizationName, "GitHub Accelerator");
    server_params.distinguished_name.push(DnType::CommonName, "github.com");
    let server_key = KeyPair::generate().map_err(|e| format!("生成服务器密钥失败：{e}"))?;
    let server_pem = server_params
        .signed_by(&server_key, &issuer)
        .map_err(|e| format!("签发服务器证书失败：{e}"))?
        .pem();
    let server_key_pem = server_key.serialize_pem();

    // 原子写入：先全部生成在内存，落盘时任一失败就清理半套文件，
    // 避免留下“ca.crt 有、server.crt 没有”的残缺状态。
    let write = |name: &str, content: &str| -> Result<(), String> {
        let path = dir.join(name);
        std::fs::write(&path, content)
            .map_err(|e| format!("写入 {} 失败：{e}", path.display()))
    };
    let result = (|| {
        write("ca.key", &ca_key_pem)?;
        write("ca.crt", &ca_pem)?;
        write("server.key", &server_key_pem)?;
        write("server.crt", &server_pem)?;
        Ok(())
    })();
    if let Err(e) = result {
        for name in ["ca.key", "ca.crt", "server.key", "server.crt"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        return Err(e);
    }
    if !certs_ready() {
        return Err("证书生成后仍不完整，请检查证书目录写入权限".into());
    }
    Ok(())
}

/// 生成目标 hosts 内容：MITM 块写在文件顶部。
/// hosts 是首个匹配生效，必须抢在其它 GitHub 条目（含本工具的加速块）之前。
fn build_hosts_content(original: &[u8]) -> Result<Vec<u8>, String> {
    let pristine = strip_marked_block(original, MARKER_BEGIN, MARKER_END)?;
    let mut out = Vec::with_capacity(pristine.len() + 1024);
    out.extend_from_slice(MARKER_BEGIN);
    out.push(b'\n');
    for d in MITM_DOMAINS {
        out.extend_from_slice(format!("127.0.0.1 {d}\n").as_bytes());
    }
    out.extend_from_slice(MARKER_END);
    out.push(b'\n');
    out.extend_from_slice(&pristine);
    Ok(out)
}

/// 以管理员身份执行一段脚本，脚本把结果写进 result 文件。
/// 写 hosts 需要管理员；CA 安装和 nginx 启停不需要，所以这里只在必要时提权。
fn run_elevated(script_body: &str) -> Result<String, String> {
    let state = crate::utils::get_state_dir();
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let script = state.join("mitm-elevated.ps1");
    let result = state.join("mitm-elevated.result");
    let _ = std::fs::remove_file(&result);

    let full = format!(
        "$ErrorActionPreference = 'Stop'\r\n{}\r\n",
        script_body.replace("__RESULT__", &result.to_string_lossy())
    );
    std::fs::write(&script, full).map_err(|e| format!("写入提权脚本失败：{e}"))?;

    let ps = format!(
        "Start-Process -FilePath 'powershell' -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File','{}') -Verb RunAs -Wait",
        script.to_string_lossy().replace('\'', "''")
    );
    let (code, _, err) = crate::utils::run_command("powershell", &["-NoProfile", "-Command", &ps]);
    if code != 0 {
        return Err(format!("提权执行失败：{err}"));
    }
    // UAC 被拒绝时脚本根本不会运行，result 文件也就不存在
    let out = std::fs::read_to_string(&result)
        .map_err(|_| "提权未完成（可能拒绝了 UAC 弹窗），hosts 未修改".to_string())?;
    let out = out.trim().to_string();
    if out != "OK" {
        return Err(out);
    }
    Ok(out)
}

fn write_hosts_elevated(content: &[u8]) -> Result<(), String> {
    let state = crate::utils::get_state_dir();
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let src = state.join("hosts.mitm.new");
    std::fs::write(&src, content).map_err(|e| format!("写入临时 hosts 失败：{e}"))?;

    let body = format!(
        r#"$src = '{src}'
$dst = '{dst}'
$tmp = $dst + '.mitmtmp'
try {{
  Copy-Item -LiteralPath $src -Destination $tmp -Force
  Move-Item -LiteralPath $tmp -Destination $dst -Force
  ipconfig /flushdns | Out-Null
  'OK' | Set-Content -LiteralPath '__RESULT__' -Encoding ASCII
}} catch {{
  if (Test-Path -LiteralPath $tmp) {{ Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }}
  $_.Exception.Message | Set-Content -LiteralPath '__RESULT__' -Encoding UTF8
}}"#,
        src = src.to_string_lossy().replace('\'', "''"),
        dst = get_hosts_path().to_string_lossy().replace('\'', "''"),
    );
    run_elevated(&body)?;
    // 以实际落盘内容为准复核，避免提权脚本"成功"但文件没变
    if !hosts_written() {
        return Err("hosts 写入后未检测到 MITM 记录，已取消".into());
    }
    Ok(())
}

fn clear_hosts_elevated() -> Result<(), String> {
    let path = get_hosts_path();
    let original = read_bytes(&path);
    if original.is_empty() {
        return Err("无法读取 hosts 文件".into());
    }
    let cleaned = strip_marked_block(&original, MARKER_BEGIN, MARKER_END)?;
    if cleaned == original {
        return Ok(());
    }
    let state = crate::utils::get_state_dir();
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let src = state.join("hosts.mitm.new");
    std::fs::write(&src, &cleaned).map_err(|e| format!("写入临时 hosts 失败：{e}"))?;

    let body = format!(
        r#"$src = '{src}'
$dst = '{dst}'
$tmp = $dst + '.mitmtmp'
try {{
  Copy-Item -LiteralPath $src -Destination $tmp -Force
  Move-Item -LiteralPath $tmp -Destination $dst -Force
  ipconfig /flushdns | Out-Null
  'OK' | Set-Content -LiteralPath '__RESULT__' -Encoding ASCII
}} catch {{
  if (Test-Path -LiteralPath $tmp) {{ Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }}
  $_.Exception.Message | Set-Content -LiteralPath '__RESULT__' -Encoding UTF8
}}"#,
        src = src.to_string_lossy().replace('\'', "''"),
        dst = path.to_string_lossy().replace('\'', "''"),
    );
    run_elevated(&body)?;
    if hosts_written() {
        return Err("hosts 中仍残留 MITM 记录，请手动检查".into());
    }
    Ok(())
}

fn start_nginx() -> Result<(), String> {
    let exe = nginx_dir().join("nginx.exe");
    if !exe.exists() {
        return Err(format!("找不到 {}", exe.display()));
    }
    if nginx_running() {
        return Ok(());
    }
    // 先验配置，避免起不来还把 hosts 指过去
    let (code, _, err) = crate::utils::run_command(
        &exe.to_string_lossy(),
        &["-p", &nginx_dir().to_string_lossy(), "-c", "conf/mitm.conf", "-t"],
    );
    if code != 0 {
        return Err(format!("nginx 配置有误：{err}"));
    }
    use std::os::windows::process::CommandExt;
    std::process::Command::new(&exe)
        .args(["-p", &nginx_dir().to_string_lossy(), "-c", "conf/mitm.conf"])
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|e| format!("启动 nginx 失败：{e}"))?;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(250));
        if nginx_running() {
            return Ok(());
        }
    }
    Err("nginx 未在预期时间内监听 443".into())
}

fn stop_nginx() {
    let exe = nginx_dir().join("nginx.exe");
    if !exe.exists() {
        return;
    }
    let _ = crate::utils::run_command(
        &exe.to_string_lossy(),
        &["-p", &nginx_dir().to_string_lossy(), "-c", "conf/mitm.conf", "-s", "quit"],
    );
    for _ in 0..12 {
        if !nginx_running() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // 优雅退出没生效就强杀，避免 443 一直被占
    let _ = crate::utils::run_command("taskkill", &["/F", "/IM", "nginx.exe"]);
}

/// 启用 MITM 浏览器加速。任一步失败都要回滚已完成的步骤，
/// 否则会留下"hosts 指向 127.0.0.1 但 nginx 没起"的断网状态。
pub fn enable() -> Result<String, String> {
    ensure_certs()?;

    // PAC 与 MITM 同时开会互相干扰，先关掉 PAC
    let mut notes = Vec::new();
    if crate::browser::status().enabled {
        match crate::browser::disable() {
            Ok(_) => notes.push("已自动关闭 PAC 浏览器加速"),
            Err(e) => return Err(format!("无法关闭 PAC 浏览器加速，请先手动关闭：{e}")),
        }
    }

    // CA 装到当前用户存储，不需要管理员
    let (code, _, err) = crate::utils::run_command(
        "certutil",
        &["-user", "-addstore", "Root", &ca_crt().to_string_lossy()],
    );
    if code != 0 {
        return Err(format!("安装根证书失败：{err}"));
    }

    let original = read_bytes(&get_hosts_path());
    if original.is_empty() {
        return Err("无法读取 hosts 文件".into());
    }
    let content = build_hosts_content(&original)?;

    let mut hosts_done = false;
    let result = (|| {
        write_hosts_elevated(&content)?;
        hosts_done = true;
        start_nginx()
    })();

    if let Err(e) = result {
        if hosts_done {
            let _ = clear_hosts_elevated();
        }
        return Err(e);
    }

    if let Some(msg) = notes.first() {
        return Ok(format!("MITM 浏览器加速已启用（{msg}）。浏览器直接访问 https://github.com 即可。"));
    }
    Ok("MITM 浏览器加速已启用。浏览器直接访问 https://github.com 即可，无需特殊 URL。".into())
}

/// 关闭 MITM 浏览器加速，还原 hosts 并移除根证书。
pub fn disable() -> Result<String, String> {
    // 先停 nginx 再撤 hosts：顺序反了会有一段时间 443 无人应答
    stop_nginx();

    let mut notes = Vec::new();
    if let Err(e) = clear_hosts_elevated() {
        notes.push(format!("hosts 还原失败：{e}"));
    }

    let (_, _, _) = crate::utils::run_command("certutil", &["-user", "-delstore", "Root", CA_SUBJECT]);

    if !notes.is_empty() {
        return Err(notes.join("；"));
    }
    Ok("MITM 浏览器加速已关闭，hosts 已还原，根证书已移除".into())
}
