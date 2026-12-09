//! 轻量 HTTP 服务器（纯 stdlib）
use crate::api::{self, ApiResult};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

const INDEX_HTML: &str = include_str!("../web/index.html");
const STYLE_CSS: &str = include_str!("../web/style.css");
const APP_JS: &str = include_str!("../web/app.js");

pub fn start(port: u16) -> Result<(), String> {
    let addr = format!("127.0.0.1:{}", port);
    let listener = TcpListener::bind(&addr).map_err(|e| {
        format!("端口 {} 已被占用，无法启动: {}", port, e)
    })?;
    eprintln!("[GitHub 加速助手] 服务已启动: http://{}", addr);

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                std::thread::spawn(move || {
                    if let Err(e) = handle_client(stream) {
                        eprintln!("[请求处理出错] {}", e);
                    }
                });
            }
            Err(e) => eprintln!("[连接错误] {}", e),
        }
    }
    Ok(())
}

fn handle_client(mut stream: TcpStream) -> std::io::Result<()> {
    let mut buffer = [0u8; 8192];
    let n = stream.read(&mut buffer)?;
    if n == 0 {
        return Ok(());
    }
    let request = String::from_utf8_lossy(&buffer[..n]).to_string();

    let mut lines = request.lines();
    let first_line = lines.next().unwrap_or("");
    let parts: Vec<&str> = first_line.split_whitespace().collect();
    if parts.len() < 2 {
        return send_response(&mut stream, 400, "text/plain; charset=utf-8", "Bad Request");
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or(parts[1]);

    // 读取 POST body (Content-Length)
    let mut body = String::new();
    for line in lines {
        if line.to_ascii_lowercase().starts_with("content-length:") {
            if let Ok(len) = line[15..].trim().parse::<usize>() {
                let remaining = n.saturating_sub(
                    request.find("\r\n\r\n").map(|p| p + 4).unwrap_or(n - 1),
                );
                if len > remaining {
                    let mut extra = vec![0u8; len - remaining];
                    stream.read_exact(&mut extra).ok();
                    body.push_str(&String::from_utf8_lossy(&extra));
                }
            }
            break;
        }
    }
    // 从原始 buffer 中提取已在首包内的 body
    if let Some(pos) = request.find("\r\n\r\n") {
        let header_body = &request[pos + 4..];
        if !header_body.trim().is_empty() {
            body = header_body.to_string();
        }
    }

    let (status, content_type, response_body) = route(method, path, &body);
    send_response(&mut stream, status, content_type, &response_body)
}

fn route(method: &str, path: &str, body: &str) -> (u16, &'static str, String) {
    const JSON: &str = "application/json; charset=utf-8";

    // 静态资源
    match (method, path) {
        ("GET", "/" | "/index.html") => {
            return (200, "text/html; charset=utf-8", INDEX_HTML.to_string());
        }
        ("GET", "/style.css") => {
            return (200, "text/css; charset=utf-8", STYLE_CSS.to_string());
        }
        ("GET", "/app.js") => {
            return (200, "application/javascript; charset=utf-8", APP_JS.to_string());
        }
        _ => {}
    }

    // API 路由
    let result: ApiResult = match (method, path) {
        ("GET", "/api/status") => api::status(),
        ("POST", "/api/diagnose") => api::diagnose(),
        ("GET", "/api/hosts") => api::hosts_info(),
        ("POST", "/api/hosts/apply") => api::hosts_apply(),
        ("POST", "/api/hosts/backup") => api::hosts_backup(),
        ("POST", "/api/hosts/restore") => api::hosts_restore(),
        ("POST", "/api/hosts/clear") => api::hosts_clear(),
        ("GET", "/api/git") => api::git_info(),
        ("POST", "/api/git/optimize") => api::git_optimize(),
        ("POST", "/api/git/proxy") => {
            let url = parse_json_string(body, "url");
            api::git_set_proxy(&url)
        }
        ("POST", "/api/git/proxy/clear") => api::git_clear_proxy(),
        ("GET", "/api/proxy") => api::proxy_detect(),
        ("GET", "/api/ssh") => api::ssh_info(),
        ("POST", "/api/ssh/setup") => api::ssh_setup(),
        ("POST", "/api/ssh/remove") => api::ssh_remove(),
        ("POST", "/api/ssh/keygen") => {
            let email = parse_json_string(body, "email");
            api::ssh_keygen(&email)
        }
        ("POST", "/api/ssh/test") => api::ssh_test(),
        ("GET", "/api/gitproxy/status") => api::gitproxy_status(),
        ("POST", "/api/gitproxy/enable") => api::gitproxy_enable(),
        ("POST", "/api/gitproxy/disable") => api::gitproxy_disable(),
        ("POST", "/api/accelerate") => api::accelerate(),
        ("POST", "/api/wrappers") => api::gen_wrappers(),
        _ => ApiResult::error(format!("未知接口: {} {}", method, path)),
    };

    let status = if result.ok { 200 } else { 400 };
    let value = serde_json::to_value(&result).unwrap_or(json!({"ok": false}));
    (status, JSON, value.to_string())
}

fn parse_json_string(body: &str, key: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get(key).and_then(|s| s.as_str()).map(|s| s.to_string()))
        .unwrap_or_default()
}

fn send_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let reason = if status == 200 { "OK" } else if status == 400 { "Bad Request" } else { "Internal Server Error" };
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        status, reason, content_type, body.as_bytes().len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}
