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

/// 常见本机代理端口：(端口, 协议, 名称)
/// 协议必须与端口类型一致：SOCKS 端口用 socks5://，否则 git 会用 HTTP 方式去连 SOCKS 服务而失败
const COMMON_PORTS: &[(u16, &str, &str)] = &[
    (7890, "http", "Clash / Clash Verge (HTTP)"),
    (7891, "socks5", "Clash (SOCKS)"),
    (7897, "http", "Clash Verge (Mixed)"),
    (10809, "http", "v2rayN (HTTP)"),
    (10808, "socks5", "v2rayN (SOCKS)"),
    (1080, "socks5", "SOCKS5 默认端口"),
    (8080, "http", "HTTP 代理常用端口"),
    (8888, "http", "代理常用端口"),
    (2080, "http", "代理常用端口"),
    (20171, "http", "Clash for Windows"),
];

/// 扫描本机常见代理端口
pub fn detect_local_proxies() -> Vec<ProxyServer> {
    COMMON_PORTS
        .iter()
        .map(|(port, scheme, name)| {
            let r = test_tcp_latency("127.0.0.1", *port, 300);
            ProxyServer {
                port: *port,
                name: name.to_string(),
                url: format!("{}://127.0.0.1:{}", scheme, port),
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
            ],
        );
        if code != 0 {
            return String::new();
        }
        // ProxyEnable 为 0 时 ProxyServer 里可能还留着旧地址，不能当成已开启
        let enabled = stdout
            .lines()
            .any(|l| l.contains("ProxyEnable") && l.split_whitespace().last() == Some("0x1"));
        if !enabled {
            return String::new();
        }
        if let Some(addr) = stdout
            .lines()
            .find(|l| l.contains("ProxyServer"))
            .and_then(|l| l.split_whitespace().last())
        {
            // 可能是 http=127.0.0.1:7890;https=... 的分协议写法
            let addr = addr
                .split(';')
                .find_map(|seg| seg.strip_prefix("http="))
                .unwrap_or(addr);
            return format!("http://{}", addr);
        }
    }
    String::new()
}
