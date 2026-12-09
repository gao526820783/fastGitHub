//! API 路由与业务编排
//! 注：查询类函数由 UI 直接调用底层模块，此处保留以备用
#![allow(dead_code)]
use crate::{git, hosts, network, proxy, ssh};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize)]
pub struct ApiResult {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl ApiResult {
    pub fn success(message: impl Into<String>) -> Self {
        ApiResult { ok: true, message: message.into(), data: None }
    }
    pub fn success_data(message: impl Into<String>, data: Value) -> Self {
        ApiResult { ok: true, message: message.into(), data: Some(data) }
    }
    pub fn error(message: impl Into<String>) -> Self {
        ApiResult { ok: false, message: message.into(), data: None }
    }
}

fn to_value<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// 总览状态
pub fn status() -> ApiResult {
    let h = hosts::get_info();
    let s = ssh::get_info();
    let (http_proxy, https_proxy) = git::get_proxy();
    let proxies: Vec<_> = proxy::detect_local_proxies()
        .into_iter()
        .filter(|p| p.running)
        .collect();
    let smart_proxy = crate::gitproxy::get_stats();
    let smart_proxy_running = smart_proxy.as_ref().map_or(false, |s| s.running);
    let data = json!({
        "admin": h.admin,
        "hosts_entries": h.entry_count,
        "ssh_443": s.has_443_config,
        "ssh_key": s.key_exists,
        "git_proxy": http_proxy,
        "git_https_proxy": https_proxy,
        "smart_proxy_running": smart_proxy_running,
        "local_proxies": proxies,
        "version": env!("CARGO_PKG_VERSION"),
    });
    ApiResult::success_data("状态获取成功", data)
}

pub fn diagnose() -> ApiResult {
    let results = network::full_diagnostic();
    let (https_ok, https_ms, _) = network::test_https("https://github.com");
    let summary = json!({
        "domains": results,
        "https_reachable": https_ok,
        "https_latency_ms": https_ms,
        "polluted_count": results.iter().filter(|r| r.dns_polluted).count(),
    });
    ApiResult::success_data("诊断完成", summary)
}

pub fn hosts_info() -> ApiResult {
    ApiResult::success_data("ok", to_value(&hosts::get_info()))
}

pub fn hosts_apply() -> ApiResult {
    if !crate::utils::is_admin() {
        return ApiResult::error("需要管理员权限才能修改 hosts 文件，请以管理员身份运行本程序");
    }
    let entries = network::get_best_hosts_entries();
    if entries.is_empty() {
        return ApiResult::error("未能获取到可用的 GitHub IP，请检查网络连接");
    }
    match hosts::apply_entries(&entries) {
        Ok(msg) => ApiResult::success_data(msg, to_value(&entries)),
        Err(e) => ApiResult::error(e),
    }
}

pub fn hosts_backup() -> ApiResult {
    match hosts::create_backup() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn hosts_restore() -> ApiResult {
    match hosts::restore_backup() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn hosts_clear() -> ApiResult {
    match hosts::clear_entries() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn git_info() -> ApiResult {
    ApiResult::success_data("ok", to_value(&git::get_configs()))
}

pub fn git_optimize() -> ApiResult {
    match git::apply_optimizations() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn git_set_proxy(url: &str) -> ApiResult {
    match git::set_proxy(url.trim()) {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn git_clear_proxy() -> ApiResult {
    match git::clear_proxy() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn proxy_detect() -> ApiResult {
    let list = proxy::detect_local_proxies();
    let system = proxy::get_system_proxy();
    ApiResult::success_data("ok", json!({ "proxies": list, "system_proxy": system }))
}

pub fn ssh_info() -> ApiResult {
    ApiResult::success_data("ok", to_value(&ssh::get_info()))
}

pub fn ssh_setup() -> ApiResult {
    match ssh::setup_443() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn ssh_remove() -> ApiResult {
    match ssh::remove_443() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn ssh_keygen(email: &str) -> ApiResult {
    match ssh::generate_key(email) {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

pub fn ssh_test() -> ApiResult {
    let (ok, output) = ssh::test_connection();
    if ok {
        ApiResult::success(output)
    } else {
        ApiResult::error(output)
    }
}

/// Git 智能代理状态
pub fn gitproxy_status() -> ApiResult {
    match crate::gitproxy::get_stats() {
        Some(stats) => ApiResult::success_data("ok", to_value(&stats)),
        None => ApiResult::error("Git 智能代理未运行"),
    }
}

/// 启用 Git 智能代理：把 git 的 http.proxy 指向本地代理
pub fn gitproxy_enable() -> ApiResult {
    let url = format!("http://127.0.0.1:{}", 17891u16);
    match git::set_proxy(&url) {
        Ok(_) => ApiResult::success(format!(
            "Git 智能代理已启用（{}）。现在命令行和 TortoiseGit 的 GitHub 操作会自动走本地代理，\
             内部多 IP 轮换 + 自动重试，无需管理员权限。",
            url
        )),
        Err(e) => ApiResult::error(e),
    }
}

/// 关闭 Git 智能代理
pub fn gitproxy_disable() -> ApiResult {
    match git::clear_proxy() {
        Ok(msg) => ApiResult::success(format!("{}。Git 已恢复直连。", msg)),
        Err(e) => ApiResult::error(e),
    }
}

/// 一键加速：代理 > hosts > Git 配置 > SSH 443
pub fn accelerate() -> ApiResult {
    let mut steps: Vec<Value> = Vec::new();

    // 1. 检测并配置本地代理
    let mut proxy_configured = false;
    if let Some(p) = proxy::recommend_proxy() {
        if git::set_proxy(&p.url).is_ok() {
            steps.push(json!({"step": "本地代理", "ok": true, "detail": p.url}));
            proxy_configured = true;
        }
    }
    if !proxy_configured {
        steps.push(json!({"step": "本地代理", "ok": false, "detail": "未检测到本地代理，跳过"}));
    }

    // 2. Git 网络参数优化
    match git::apply_optimizations() {
        Ok(msg) => steps.push(json!({"step": "Git 参数优化", "ok": true, "detail": msg})),
        Err(e) => steps.push(json!({"step": "Git 参数优化", "ok": false, "detail": e})),
    }

    // 3. hosts 加速（需管理员权限）
    if crate::utils::is_admin() {
        let entries = network::get_best_hosts_entries();
        if !entries.is_empty() {
            match hosts::apply_entries(&entries) {
                Ok(msg) => steps.push(json!({"step": "hosts 加速", "ok": true, "detail": msg})),
                Err(e) => steps.push(json!({"step": "hosts 加速", "ok": false, "detail": e})),
            }
        }
    } else {
        steps.push(json!({"step": "hosts 加速", "ok": false, "detail": "需要管理员权限，跳过"}));
    }

    // 4. SSH 443 配置
    match ssh::setup_443() {
        Ok(msg) => steps.push(json!({"step": "SSH 443", "ok": true, "detail": msg})),
        Err(e) => steps.push(json!({"step": "SSH 443", "ok": false, "detail": e})),
    }

    let success_count = steps.iter().filter(|s| s.get("ok") == Some(&Value::Bool(true))).count();
    ApiResult::success_data(
        format!("一键加速完成，{} 项配置已生效", success_count),
        json!({"steps": steps}),
    )
}

/// 生成智能重试脚本
pub fn gen_wrappers() -> ApiResult {
    match crate::wrappers::generate() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}
