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
}

/// 检测单个域名状态
pub fn check_domain(domain: &str) -> DomainStatus {
    let system_ips = system_dns_lookup(domain);
    let doh_ips = doh_query(domain);

    // DNS 污染判断：系统返回的 IP 不在 GitHub 官方网段，而 DoH 返回的是官方 IP
    // GitHub 官方段：140.82.x / 20.205.x / 192.30.x / 185.199.x（Pages）
    let dns_polluted = !system_ips.is_empty()
        && !doh_ips.is_empty()
        && doh_ips.iter().any(|ip| is_github_ip(ip))
        && !system_ips.iter().all(|ip| is_github_ip(ip));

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

    DomainStatus {
        domain: domain.to_string(),
        system_ips,
        doh_ips,
        reachable,
        best_latency_ms: best,
        dns_polluted,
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
    let domains: Vec<&str> = GITHUB_DOMAINS.iter().take(5).copied().collect();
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
                })
            })
            .collect()
    })
}

/// 获取最优 hosts 条目（每个域名选延迟最低的 IP，域名之间并行）
pub fn get_best_hosts_entries() -> Vec<(String, String)> {
    thread::scope(|s| {
        let handles: Vec<_> = GITHUB_DOMAINS
            .iter()
            .map(|d| s.spawn(move || best_entry(d)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    })
}

fn best_entry(domain: &str) -> Option<(String, String)> {
    let mut ips = doh_query(domain);
    if ips.is_empty() {
        ips = get_fallback_ips(domain);
    }
    let mut best: Option<(String, u64)> = None;
    for r in test_latencies(&ips) {
        if r.success {
            let ms = r.latency_ms.unwrap_or(u64::MAX);
            if best.as_ref().map_or(true, |(_, b)| ms < *b) {
                best = Some((r.ip, ms));
            }
        }
    }
    best.map(|(ip, _)| (domain.to_string(), ip))
}

/// 判断 IP 是否属于 GitHub 官方网段
fn is_github_ip(ip: &str) -> bool {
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

pub(crate) fn get_fallback_ips(domain: &str) -> Vec<String> {
    match domain {
        "github.com" | "www.github.com" => vec![
            "140.82.112.3".into(), "140.82.113.3".into(),
            "140.82.114.3".into(), "140.82.121.3".into(),
        ],
        "codeload.github.com" => vec![
            "140.82.112.9".into(), "140.82.113.9".into(), "140.82.114.9".into(),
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
