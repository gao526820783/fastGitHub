//! 本地代理检测模块
use crate::network::test_tcp_latency;
use crate::utils::run_command;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ProxyServer {
    pub port: u16,
    pub name: String,
    pub url: String,
    pub running: bool,
    pub latency_ms: Option<u64>,
}

const COMMON_PORTS: &[(u16, &str)] = &[
    (7890, "Clash / Clash Verge (HTTP)"),
    (7891, "Clash (SOCKS)"),
    (7897, "Clash Verge (Mixed)"),
    (10809, "v2rayN (HTTP)"),
    (10808, "v2rayN (SOCKS)"),
    (1080, "SOCKS5 默认端口"),
    (8080, "HTTP 代理常用端口"),
    (8888, "代理常用端口"),
    (2080, "代理常用端口"),
    (20171, "Clash for Windows"),
];

/// 扫描本机常见代理端口
pub fn detect_local_proxies() -> Vec<ProxyServer> {
    COMMON_PORTS
        .iter()
        .map(|(port, name)| {
            let r = test_tcp_latency("127.0.0.1", *port, 300);
            ProxyServer {
                port: *port,
                name: name.to_string(),
                url: format!("http://127.0.0.1:{}", port),
                running: r.success,
                latency_ms: r.latency_ms,
            }
        })
        .collect()
}

/// 检测系统代理设置（Windows 注册表）
pub fn get_system_proxy() -> String {
    #[cfg(windows)]
    {
        let (code, stdout, _) = run_command(
            "reg",
            &[
                "query",
                "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
                "/v",
                "ProxyServer",
            ],
        );
        if code == 0 {
            // 输出格式: ProxyServer    REG_SZ   127.0.0.1:7890
            if let Some(line) = stdout.lines().find(|l| l.contains("ProxyServer")) {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if let Some(addr) = parts.last() {
                    return format!("http://{}", addr);
                }
            }
        }
    }
    String::new()
}

/// 检测并应用最优代理
pub fn recommend_proxy() -> Option<ProxyServer> {
    detect_local_proxies()
        .into_iter()
        .filter(|p| p.running)
        .min_by_key(|p| p.latency_ms.unwrap_or(u64::MAX))
}
