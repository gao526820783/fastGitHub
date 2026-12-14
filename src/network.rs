//! 网络诊断模块：DNS 查询、TCP 延迟测试、连通性检测
use crate::utils::{run_command, GITHUB_DOMAINS};
use serde::Serialize;
use std::net::{TcpStream, ToSocketAddrs};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct LatencyResult {
    pub ip: String,
    pub port: u16,
    pub latency_ms: Option<u64>,
    pub success: bool,
}

/// TCP 连接延迟测试
pub fn test_tcp_latency(ip: &str, port: u16, timeout_ms: u64) -> LatencyResult {
    let addr = format!("{}:{}", ip, port);
    let start = Instant::now();
    let result = TcpStream::connect_timeout(
        &addr.parse().unwrap_or_else(|_| "127.0.0.1:1".parse().unwrap()),
        Duration::from_millis(timeout_ms),
    );
    match result {
        Ok(_) => LatencyResult {
            ip: ip.to_string(),
            port,
            latency_ms: Some(start.elapsed().as_millis() as u64),
            success: true,
        },
        Err(_) => LatencyResult {
            ip: ip.to_string(),
            port,
            latency_ms: None,
            success: false,
        },
    }
}

/// 系统 DNS 解析
pub fn system_dns_lookup(domain: &str) -> Vec<String> {
    match (domain, 443).to_socket_addrs() {
        Ok(addrs) => {
            let mut seen = Vec::new();
            for addr in addrs {
                let ip = addr.ip().to_string();
                if !seen.contains(&ip) {
                    seen.push(ip);
                }
            }
            seen
        }
        Err(_) => Vec::new(),
    }
}

/// 通过 DNS over HTTPS 查询真实 IP（绕过 DNS 污染）
pub fn doh_query(domain: &str) -> Vec<String> {
    // 国内可访问的 DoH 端点优先，提升成功率与查询速度
    let endpoints = [
        "https://doh.pub/dns-query",
        "https://dns.alidns.com/resolve",
        "https://cloudflare-dns.com/dns-query",
        "https://dns.google/resolve",
    ];
    for endpoint in endpoints {
        let url = format!("{}?name={}&type=A", endpoint, domain);
        let (code, stdout, _) = run_command(
            "curl",
            &[
                "-s", "--max-time", "6",
                "-H", "Accept: application/dns-json",
                &url,
            ],
        );
        if code == 0 && !stdout.is_empty() {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&stdout) {
                let mut ips = Vec::new();
                if let Some(answers) = json.get("Answer").and_then(|a| a.as_array()) {
                    for answer in answers {
                        if answer.get("type").and_then(|t| t.as_i64()) == Some(1) {
                            if let Some(ip) = answer.get("data").and_then(|d| d.as_str()) {
                                if !ips.contains(&ip.to_string()) {
                                    ips.push(ip.to_string());
                                }
                            }
                        }
                    }
                }
                if !ips.is_empty() {
                    return ips;
                }
            }
        }
    }
    Vec::new()
}

#[derive(Debug, Clone, Serialize)]
pub struct DomainStatus {
    pub domain: String,
    pub system_ips: Vec<String>,
    pub doh_ips: Vec<String>,
    pub reachable: bool,
    pub best_latency_ms: Option<u64>,
    pub dns_polluted: bool,
    /// 系统 DNS 是否解析出了结果；false 时不能显示成“正常”
    pub system_dns_ok: bool,
}

/// 检测单个域名状态
pub fn check_domain(domain: &str) -> DomainStatus {
    let system_ips = system_dns_lookup(domain);
    let doh_ips = doh_query(domain);

    // DNS 污染判断：系统返回的 IP 不在 GitHub 官方网段，而 DoH 返回的是官方 IP
    let dns_polluted = !system_ips.is_empty()
        && !doh_ips.is_empty()
        && doh_ips.iter().any(|ip| is_official_github_ip(ip))
        && !system_ips.iter().all(|ip| is_official_github_ip(ip));

    let mut candidates = doh_ips.clone();
    for ip in &system_ips {
        if !candidates.contains(ip) {
            candidates.push(ip.clone());
        }
    }
    let candidates = if candidates.is_empty() {
        get_fallback_ips(domain)
    } else {
        candidates
    };

    let mut best: Option<u64> = None;
    let mut reachable = false;
    for r in test_latencies(&candidates) {
        if r.success {
            reachable = true;
            let ms = r.latency_ms.unwrap_or(u64::MAX);
            if best.map_or(true, |b| ms < b) {
                best = Some(ms);
            }
        }
    }

    let system_dns_ok = !system_ips.is_empty();
    DomainStatus {
        domain: domain.to_string(),
        system_ips,
        doh_ips,
        reachable,
        best_latency_ms: best,
        dns_polluted,
        system_dns_ok,
    }
}

/// 并行测试多个 IP 的 443 延迟（串行时最坏要 候选数 × 超时）
fn test_latencies(ips: &[String]) -> Vec<LatencyResult> {
    thread::scope(|s| {
        let handles: Vec<_> = ips
            .iter()
            .take(6)
            .map(|ip| s.spawn(move || test_tcp_latency(ip, 443, 2500)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

/// 综合诊断（域名之间并行：串行时每个域名都要 DoH + 多个 IP 测速，最坏要几分钟）
pub fn full_diagnostic() -> Vec<DomainStatus> {
    let domains: Vec<&str> = GITHUB_DOMAINS.to_vec();
    thread::scope(|s| {
        let handles: Vec<_> = domains
            .iter()
            .map(|d| s.spawn(move || check_domain(*d)))
            .collect();
        handles
            .into_iter()
            .zip(domains.iter())
            .map(|(h, d)| {
                h.join().unwrap_or_else(|_| DomainStatus {
                    domain: d.to_string(),
                    system_ips: Vec::new(),
                    doh_ips: Vec::new(),
                    reachable: false,
                    best_latency_ms: None,
                    dns_polluted: false,
                    system_dns_ok: false,
                })
            })
            .collect()
    })
}

/// 获取最优 hosts 条目（每个域名选延迟最低且通过 HTTPS 校验的 IP，域名之间并行）
pub fn get_best_hosts_entries() -> Vec<(String, String)> {
    thread::scope(|s| {
        let handles: Vec<_> = GITHUB_DOMAINS
            .iter()
            .map(|d| s.spawn(move || best_entry(d)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    })
}

/// 候选 IP 必须同时满足：属于 GitHub 官方网段（过滤 DNS 污染的假 IP）、
/// TCP 可连、且用正确 SNI/Host 真的能完成一次 HTTPS 请求。
/// 只测 TCP 会把“能连上但不在服务该域名”的 IP 写进 hosts（实测出现过）。
fn best_entry(domain: &str) -> Option<(String, String)> {
    let mut ips: Vec<String> = doh_query(domain)
        .into_iter()
        .filter(|ip| is_official_github_ip(ip))
        .collect();
    if ips.is_empty() {
        ips = get_fallback_ips(domain);
    }
    let mut reachable: Vec<LatencyResult> = test_latencies(&ips)
        .into_iter()
        .filter(|r| r.success)
        .collect();
    reachable.sort_by_key(|r| r.latency_ms.unwrap_or(u64::MAX));
    for candidate in reachable.iter().take(3) {
        if verify_https(domain, &candidate.ip) {
            return Some((domain.to_string(), candidate.ip.clone()));
        }
    }
    None
}

/// 带正确 SNI / Host 头向指定 IP 发一次 HTTPS 请求。
/// 只要 TLS 握手成功并拿到任意 HTTP 状态码就算通过（raw/codeload 根路径本来就可能 4xx）。
pub fn verify_https(domain: &str, ip: &str) -> bool {
    let (code, stdout, _) = run_command(
        "curl",
        &[
            "-s", "-o", "NUL",
            "-w", "%{http_code}",
            "--max-time", "8",
            "--connect-timeout", "5",
            "--resolve", &format!("{domain}:443:{ip}"),
            &format!("https://{domain}/"),
        ],
    );
    code == 0 && stdout.trim().parse::<u16>().map_or(false, |c| (100..=599).contains(&c))
}

/// GitHub 官方网段（api.github.com/meta 公布的 git / web / api / pages 集合）。
/// 旧实现只认 7 个 /16 前缀，会把 DoH 今天返回的有效 IP（例如 20.247.166.x）全部过滤掉。
const GITHUB_CIDRS: &[(&str, u8)] = &[
    ("192.30.252.0", 22),
    ("185.199.108.0", 22),
    ("140.82.112.0", 20),
    ("143.55.64.0", 20),
    ("20.201.28.0", 24),
    ("20.205.243.0", 24),
    ("20.27.177.0", 24),
    ("20.200.245.0", 24),
    ("20.248.137.0", 24),
    ("20.207.73.0", 24),
    ("20.247.166.0", 24),
    ("20.26.11.0", 24),
    ("20.6.7.0", 24),
];

/// 判断 IP 是否属于 GitHub 官方网段（按 CIDR 精确匹配）
pub fn is_official_github_ip(ip: &str) -> bool {
    let value = match ip.trim().parse::<std::net::Ipv4Addr>() {
        Ok(v) => u32::from(v),
        Err(_) => return false,
    };
    GITHUB_CIDRS.iter().any(|(net, bits)| {
        let base = match net.parse::<std::net::Ipv4Addr>() {
            Ok(v) => u32::from(v),
            Err(_) => return false,
        };
        let mask = if *bits == 0 { 0 } else { u32::MAX << (32 - bits) };
        value & mask == base & mask
    })
}

/// 是否是可路由的公网地址；DNS 污染常返回环回、私有或保留地址。
pub fn is_public_ip(ip: &str) -> bool {
    match ip.trim().parse::<std::net::Ipv4Addr>() {
        Ok(v) => {
            !(v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || v.is_broadcast()
                || v.is_documentation()
                || v.is_unspecified()
                || v.octets()[0] == 0
                || v.octets()[0] >= 224)
        }
        Err(_) => false,
    }
}

/// 兜底 IP：只在 DoH 全部失败时使用，因此必须落在官方网段内。
/// 顺序按实测可用性排（140.82.112.3 实测连接超时，排在后面）。
pub(crate) fn get_fallback_ips(domain: &str) -> Vec<String> {
    match domain {
        "github.com" | "www.github.com" => vec![
            "20.205.243.166".into(), "20.27.177.113".into(),
            "140.82.113.3".into(), "140.82.114.3".into(),
        ],
        "codeload.github.com" => vec![
            "20.205.243.165".into(), "140.82.112.9".into(), "140.82.113.9".into(),
        ],
        "gist.github.com" => vec![
            "140.82.112.5".into(), "140.82.113.5".into(), "140.82.114.5".into(),
        ],
        _ => vec![
            "185.199.108.133".into(), "185.199.109.133".into(),
            "185.199.110.133".into(), "185.199.111.133".into(),
        ],
    }
}

#[cfg(test)]
mod ip_filter_tests {
    use super::{is_official_github_ip, is_public_ip};

    #[test]
    fn official_ranges_match_by_cidr() {
        for ip in [
            "140.82.112.3", "140.82.121.4", "192.30.252.1", "185.199.111.133",
            "20.205.243.166", "20.247.166.65", "143.55.64.1", "20.27.177.113",
        ] {
            assert!(is_official_github_ip(ip), "{ip} 应属于官方网段");
        }
        for ip in [
            "57.155.223.240", "10.0.0.1", "127.0.0.1", "8.8.8.8", "1.2.3.4", "not-an-ip",
        ] {
            assert!(!is_official_github_ip(ip), "{ip} 不应属于官方网段");
        }
    }

    #[test]
    fn public_ip_rejects_reserved_ranges() {
        assert!(is_public_ip("20.205.243.166"));
        for ip in ["127.0.0.1", "10.1.2.3", "192.168.1.1", "169.254.1.1", "224.0.0.1", "0.0.0.0"] {
            assert!(!is_public_ip(ip), "{ip} 不应视为公网地址");
        }
    }
}


/// HTTPS 连通性测试（通过 curl）
pub fn test_https(url: &str) -> (bool, u64, String) {
    let start = Instant::now();
    let (code, stdout, stderr) = run_command(
        "curl",
        &["-s", "-o", "NUL", "-w", "%{http_code}", "--max-time", "10", url],
    );
    let ms = start.elapsed().as_millis() as u64;
    let http_code = stdout.trim().to_string();
    let ok = code == 0 && (http_code.starts_with('2') || http_code.starts_with('3'));
    (ok, ms, if ok { http_code } else { stderr })
}
