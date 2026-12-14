//! API 路由与业务编排
//! 注：查询类函数由 UI 直接调用底层模块，此处保留以备用
#![allow(dead_code)]
use crate::{git, hosts, network, proxy, ssh};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Mutex;

/// 启用智能代理之前 Git 的原有代理值。
/// 同时持久化到程序目录，重启后仍可恢复；只有确认恢复完成才删除。
static PREV_PROXY: Mutex<Option<PendingSmartProxy>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingSmartProxy {
    port: u16,
    snapshot: git::ProxySnapshot,
}

fn pending_snapshot_path() -> std::path::PathBuf {
    crate::utils::get_state_dir().join("git-smart-proxy.json")
}

fn read_pending_snapshot() -> Result<Option<PendingSmartProxy>, String> {
    if let Ok(guard) = PREV_PROXY.lock() {
        if guard.is_some() {
            return Ok(guard.clone());
        }
    } else {
        return Err("智能代理恢复状态锁已损坏，已停止修改 Git 配置".into());
    }

    let path = pending_snapshot_path();
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("解析智能代理恢复快照失败（{}）：{e}；请先检查该文件", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("读取智能代理恢复快照失败（{}）：{e}", path.display())),
    }
}

fn save_pending_snapshot(pending: &PendingSmartProxy) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(pending)
        .map_err(|e| format!("序列化智能代理恢复快照失败：{e}"))?;
    crate::utils::write_bytes(&pending_snapshot_path(), &bytes)
        .map_err(|e| format!("保存智能代理恢复快照失败，已取消修改：{e}"))
}

fn forget_pending_snapshot() -> Result<(), String> {
    if let Ok(mut guard) = PREV_PROXY.lock() {
        *guard = None;
    }
    match std::fs::remove_file(pending_snapshot_path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删除智能代理恢复快照失败：{e}")),
    }
}

fn remember_pending_snapshot(pending: PendingSmartProxy) -> Result<(), String> {
    let mut guard = PREV_PROXY
        .lock()
        .map_err(|_| "智能代理恢复状态锁已损坏，已停止修改 Git 配置".to_string())?;
    if guard.is_none() {
        *guard = Some(pending);
    }
    Ok(())
}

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
        return ApiResult::error("未能获取到可用且通过 HTTPS 校验的 GitHub IP，请检查网络连接");
    }
    match hosts::apply_entries(&entries) {
        Ok(msg) => {
            // 写入后必须用真实 URL 复验一次：hosts 是否生效以实际访问为准，失败自动回滚，
            // 不能只凭“写入成功”就提示已加速
            let (ok, _, detail) = network::test_https("https://github.com");
            if !ok {
                let _ = hosts::clear_entries();
                return ApiResult::error(format!(
                    "写入后复验失败（{}），已自动回滚 hosts 修改",
                    if detail.trim().is_empty() { "无法访问 https://github.com".to_string() } else { detail }
                ));
            }
            ApiResult::success_data(msg, to_value(&entries))
        }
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

/// 恢复“Git 优化”时删除的用户配置原值
pub fn git_restore_optimizations() -> ApiResult {
    match git::restore_optimization_backup() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

/// 手动设置全局代理；智能代理的 GitHub 专属恢复快照仍需保留。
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

/// 浏览器加速状态
pub fn browser_status() -> ApiResult {
    ApiResult::success_data("ok", to_value(&crate::browser::status()))
}

/// 启用浏览器加速（系统 PAC 分流）
pub fn browser_enable() -> ApiResult {
    match crate::browser::enable() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

/// 关闭浏览器加速并恢复原系统设置
pub fn browser_disable() -> ApiResult {
    match crate::browser::disable() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

/// 浏览器 MITM 加速状态
pub fn mitm_status() -> ApiResult {
    ApiResult::success_data("ok", to_value(&crate::mitm::status()))
}

/// 启用浏览器 MITM 加速（本地根 CA + hosts + 443 终止 TLS，零 URL 改写）
pub fn mitm_enable() -> ApiResult {
    match crate::mitm::enable() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

/// 关闭浏览器 MITM 加速并还原 hosts、移除根证书
pub fn mitm_disable() -> ApiResult {
    match crate::mitm::disable() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

/// Git 智能代理状态
pub fn gitproxy_status() -> ApiResult {
    match crate::gitproxy::get_stats() {
        Some(stats) => ApiResult::success_data("ok", to_value(&stats)),
        None => ApiResult::error("Git 智能代理未运行"),
    }
}

/// 启用 Git 智能代理：只设置 GitHub HTTPS 远程的 URL 专属代理。
pub fn gitproxy_enable() -> ApiResult {
    // 代理未真正监听时（端口被占用/被安全软件拦截/已停止）绝不能把 git 指向一个死端口。
    // 只看状态位不够：状态位只说明启动时成功过，启用前必须真实探测一次端口。
    let stats = match crate::gitproxy::get_stats() {
        Some(s) if s.running && crate::gitproxy::is_serving() => s,
        _ => {
            return ApiResult::error(
                "Git 智能代理未在监听（本地端口被占用、被安全软件拦截或已停止），未修改 Git 代理配置。\
                 请关闭占用该端口的程序后重启本工具。",
            )
        }
    };
    let url = format!("http://127.0.0.1:{}", stats.port);

    // 已启用时重复点击不能覆盖原始快照；有未恢复记录时也不能重新快照。
    let pending = match read_pending_snapshot() {
        Ok(value) => value,
        Err(e) => return ApiResult::error(e),
    };
    if let Some(pending) = pending {
        let current = match git::get_github_proxy() {
            Ok(value) => value,
            Err(e) => return ApiResult::error(e),
        };
        let already_on = pending.port == stats.port
            && current.as_deref() == Some(url.as_str());
        if already_on {
            return ApiResult::success("Git 智能代理已处于启用状态");
        }
        return ApiResult::error(
            "检测到上次智能代理尚未恢复。为避免覆盖原始代理值，请先点击“关闭代理并恢复原配置”；\
             若恢复失败，请按提示检查 Git 配置和恢复快照",
        );
    }
    let current = match git::get_github_proxy() {
        Ok(value) => value,
        Err(e) => return ApiResult::error(e),
    };
    if current.as_deref() == Some(url.as_str()) {
        return ApiResult::error(
            "GitHub 专属代理已指向本地地址，但未找到恢复快照。为避免把未知原值覆盖，未重复启用；\
             请先手动检查 http.https://github.com.proxy",
        );
    }

    let snapshot = match git::snapshot_smart_proxy(stats.port) {
        Ok(s) => s,
        Err(e) => return ApiResult::error(e),
    };
    let pending = PendingSmartProxy { port: stats.port, snapshot };
    if let Err(e) = save_pending_snapshot(&pending) {
        return ApiResult::error(e);
    }
    if let Err(e) = remember_pending_snapshot(pending) {
        return ApiResult::error(e);
    }

    match git::enable_smart_proxy(&url) {
        Ok(_) => ApiResult::success(format!(
            "Git 智能代理已启用（{}），仅对 https://github.com/ 的 Git 远程生效；\
             其他 Git 仓库和原有全局代理不会被修改。",
            url
        )),
        Err(e) => {
            // Git 没写成时可以安全删除刚保存的快照；若删除失败则保留供诊断。
            let _ = forget_pending_snapshot();
            ApiResult::error(e)
        }
    }
}

/// 关闭 Git 智能代理：恢复启用前的 GitHub 专属值，并清理旧版本遗留的全局本地代理。
pub fn gitproxy_disable() -> ApiResult {
    let pending = match read_pending_snapshot() {
        Ok(Some(p)) => p,
        Ok(None) => {
            let port = crate::PROXY_PORT;
            let current = match git::get_github_proxy() {
                Ok(value) => value,
                Err(e) => return ApiResult::error(e),
            };
            if current.as_deref().is_some_and(|v| git::is_local_smart_proxy(v, port)) {
                return ApiResult::error(
                    "检测到 GitHub 代理仍指向本地端口，但没有找到启用前快照。\
                     为避免误删用户配置，未自动清除；请手动检查 http.https://github.com.proxy",
                );
            }
            // 旧版本使用全局 http.proxy。没有快照时同样不能猜测原值并删除。
            for key in ["http.proxy", "https.proxy"] {
                match git::read_single_optional_for_recovery(key) {
                    Ok(Some(value)) if git::is_local_smart_proxy(&value, port) => {
                        return ApiResult::error(format!(
                            "检测到旧版本遗留的全局 {key} 仍指向本地端口，但没有启用前快照。\
                             为避免误删原代理，未自动清除；请手动检查该配置"
                        ));
                    }
                    Ok(_) => {}
                    Err(_) => {
                        // 多值/配置损坏时不猜测、不修改；GitHub 专属键已经安全处理。
                        // 这里不能因无关的旧全局键阻止整个关闭操作。
                    }
                }
            }
            return ApiResult::success("没有需要恢复的 Git 智能代理配置");
        }
        Err(e) => return ApiResult::error(e),
    };

    match git::restore_smart_proxy(&pending.snapshot, pending.port) {
        Ok(messages) => {
            if let Err(e) = forget_pending_snapshot() {
                return ApiResult::error(format!(
                    "Git 代理已恢复，但恢复快照未能删除：{e}；下次关闭时可能重复恢复"
                ));
            }
            let mut detail = messages.join("；");
            if detail.is_empty() {
                detail = "Git 智能代理配置已关闭".into();
            }
            ApiResult::success(detail)
        }
        Err(e) => ApiResult::error(format!("{e}；恢复快照已保留，请修复后重试")),
    }
}

/// 启动时若发现上次未清理的快照，不自动改用户配置，只提供状态供退出/手动恢复。
pub fn has_pending_gitproxy_restore() -> bool {
    read_pending_snapshot().ok().flatten().is_some()
}

/// 一键开启：依次打开 Git 智能代理、浏览器加速、浏览器 MITM。
/// 已经开着的项直接跳过，不重复启用——MITM 重复启用会再弹一次 UAC 并重写 hosts，很容易失败。
/// PAC 与 MITM 互斥（启用 MITM 会自动关掉 PAC），顺序固定为 代理 → PAC → MITM，最终浏览器走 MITM。
pub fn enable_all() -> ApiResult {
    let mut steps: Vec<Value> = Vec::new();

    // 后面每一步都会把系统设置指向本地代理，代理没在监听就一步都不能动
    if !crate::gitproxy::is_serving() {
        return ApiResult::error(
            "Git 智能代理未在监听（本地端口被占用或被安全软件拦截），未修改任何配置。\
             请关闭占用该端口的程序后重启本工具。",
        );
    }

    // 先读当前状态：已经开着的项不重复启用
    let git_on = match git::get_github_proxy() {
        Ok(Some(v)) => git::is_local_smart_proxy(&v, crate::PROXY_PORT),
        _ => false,
    };
    let mitm_state = crate::mitm::status();
    let mitm_on = mitm_state.hosts_written && mitm_state.nginx_running;

    let (proxy_ok, proxy_step) = if git_on {
        (true, json!({"step": "Git 智能代理", "ok": true, "detail": "已开启"}))
    } else {
        let r = gitproxy_enable();
        (r.ok, json!({"step": "Git 智能代理", "ok": r.ok, "detail": if r.ok { "已开启".to_string() } else { r.message }}))
    };
    steps.push(proxy_step);

    // 后面两项都依赖本地代理，代理没开起来就不要动系统设置
    let browser_step = if !proxy_ok {
        json!({"step": "浏览器加速", "ok": false, "detail": "Git 智能代理未开启，已跳过"})
    } else if crate::browser::status().enabled {
        json!({"step": "浏览器加速", "ok": true, "detail": "已开启"})
    } else if mitm_on {
        // MITM 已经接管浏览器，这时再开 PAC 只会立刻被关掉
        json!({"step": "浏览器加速", "ok": true, "detail": "未开启（浏览器已走 MITM）"})
    } else {
        let r = browser_enable();
        json!({"step": "浏览器加速", "ok": r.ok, "detail": if r.ok { "已开启".to_string() } else { r.message }})
    };
    steps.push(browser_step);

    let pac_was_on = crate::browser::status().enabled;
    let (mitm_ok, mitm_detail) = if !proxy_ok {
        (false, "Git 智能代理未开启，已跳过".to_string())
    } else if mitm_on {
        (true, "已开启".to_string())
    } else {
        let r = mitm_enable();
        if !r.ok {
            (false, r.message)
        } else if pac_was_on && !crate::browser::status().enabled {
            // MITM 成功后会关掉 PAC，这里如实说明，界面上「浏览器加速」显示未开启才不会显得矛盾
            (true, "已开启（已自动关闭 PAC 浏览器加速）".to_string())
        } else {
            (true, "已开启".to_string())
        }
    };
    steps.push(json!({"step": "浏览器 MITM", "ok": mitm_ok, "detail": mitm_detail}));

    // 只报第一个失败项：后面的失败多半是它连带出来的
    let first_failed = steps.iter().find(|s| s.get("ok") != Some(&Value::Bool(true)));
    if let Some(failed) = first_failed {
        let mut r = ApiResult::error(format!(
            "{}：{}",
            failed.get("step").and_then(Value::as_str).unwrap_or(""),
            failed.get("detail").and_then(Value::as_str).unwrap_or("")
        ));
        r.data = Some(json!({"steps": steps}));
        return r;
    }
    ApiResult::success_data("开启成功", json!({"steps": steps}))
}

/// 一键关闭的单个步骤：只对当前开着的项动手，没开的直接跳过，避免把“没开”报成失败。
fn disable_step(name: &str, on: bool, f: impl FnOnce() -> ApiResult) -> Value {
    if !on {
        return json!({"step": name, "ok": true, "detail": "未开启"});
    }
    let r = f();
    json!({
        "step": name,
        "ok": r.ok,
        "detail": if r.ok { "已关闭".to_string() } else { r.message },
    })
}

/// 一键关闭：按开启的逆序依次关掉浏览器 MITM、浏览器加速、Git 智能代理。
pub fn disable_all() -> ApiResult {
    let mitm = crate::mitm::status();
    let browser = crate::browser::status();
    let git_on = match git::get_github_proxy() {
        Ok(Some(v)) => git::is_local_smart_proxy(&v, crate::PROXY_PORT),
        _ => false,
    } || has_pending_gitproxy_restore();

    let steps = vec![
        disable_step("浏览器 MITM", mitm.hosts_written || mitm.nginx_running, mitm_disable),
        disable_step("浏览器加速", browser.enabled, browser_disable),
        disable_step("Git 智能代理", git_on, gitproxy_disable),
    ];

    // 只报第一个失败项
    let first_failed = steps.iter().find(|s| s.get("ok") != Some(&Value::Bool(true)));
    if let Some(failed) = first_failed {
        let mut r = ApiResult::error(format!(
            "{}：{}",
            failed.get("step").and_then(Value::as_str).unwrap_or(""),
            failed.get("detail").and_then(Value::as_str).unwrap_or("")
        ));
        r.data = Some(json!({"steps": steps}));
        return r;
    }
    ApiResult::success_data("关闭成功", json!({"steps": steps}))
}

/// 生成智能重试脚本
pub fn gen_wrappers() -> ApiResult {
    match crate::wrappers::generate() {
        Ok(msg) => ApiResult::success(msg),
        Err(e) => ApiResult::error(e),
    }
}

fn restore_errors_path() -> std::path::PathBuf {
    crate::utils::get_state_dir().join("restore-errors.log")
}

fn write_restore_errors(errors: &[String]) {
    let path = restore_errors_path();
    if errors.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    let _ = crate::utils::write_bytes(&path, errors.join("\n").as_bytes());
}

fn read_restore_errors() -> Option<String> {
    let text = std::fs::read_to_string(restore_errors_path()).ok()?;
    let text = text.trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

/// 启动自检：找出上次退出没清理干净、现在指向已停止服务或本工具端口的残留。
/// 进程被强杀、UAC 被拒、恢复失败都会留下这类状态，不主动提示用户就只会一直“连不上”。
pub fn residual_report() -> Vec<String> {
    let mut items = Vec::new();
    let serving = crate::gitproxy::is_serving();

    let mitm = crate::mitm::status();
    if mitm.hosts_written && !mitm.nginx_running {
        items.push("hosts 里仍有浏览器 MITM 记录，但 nginx 没有在运行（GitHub 会指向本机 443 无人应答）".to_string());
    }

    let browser = crate::browser::status();
    if browser.enabled && !serving {
        items.push("系统 PAC 仍指向本工具的代理地址，但本地代理没有在运行".to_string());
    } else if browser.needs_cleanup {
        items.push("上次浏览器加速没有恢复干净（恢复快照仍在）".to_string());
    }

    // 恢复快照在“已启用”期间本来就该存在（启用时保存、关闭时才删除），只有 Git 已经不再
    // 指向本工具端口时，它才是上次没恢复干净的残留；否则每次启用智能代理都会误报一条残留。
    match git::get_github_proxy() {
        Ok(Some(value)) if git::is_local_smart_proxy(&value, crate::PROXY_PORT) => {
            if !serving {
                items.push("Git 的 GitHub 专属代理仍指向本工具端口，但本地代理没有在运行".to_string());
            }
        }
        _ => {
            if has_pending_gitproxy_restore() {
                items.push("存在尚未恢复的 Git 智能代理快照".to_string());
            }
        }
    }
    if let Some(err) = read_restore_errors() {
        items.push(format!("上次退出时的恢复没有完成：{err}"));
    }
    items
}

/// 一键清理启动自检发现的残留。只动本工具自己写入的配置，不猜原值。
pub fn cleanup_residuals() -> ApiResult {
    let mitm = crate::mitm::status();
    let browser = crate::browser::status();
    let git_on = match git::get_github_proxy() {
        Ok(Some(v)) => git::is_local_smart_proxy(&v, crate::PROXY_PORT),
        _ => false,
    } || has_pending_gitproxy_restore();

    let steps = vec![
        disable_step("浏览器 MITM", mitm.hosts_written || mitm.nginx_running, mitm_disable),
        disable_step("浏览器加速", browser.enabled || browser.has_snapshot, browser_disable),
        disable_step("Git 智能代理", git_on, gitproxy_disable),
    ];

    let first_failed = steps.iter().find(|s| s.get("ok") != Some(&Value::Bool(true)));
    if let Some(failed) = first_failed {
        let mut r = ApiResult::error(format!(
            "{}：{}",
            failed.get("step").and_then(Value::as_str).unwrap_or(""),
            failed.get("detail").and_then(Value::as_str).unwrap_or("")
        ));
        r.data = Some(json!({"steps": steps}));
        return r;
    }
    write_restore_errors(&[]);
    ApiResult::success_data("残留配置已清理", json!({"steps": steps}))
}

/// 程序退出时的统一恢复：Git 代理、系统 PAC、浏览器 MITM。
/// 失败必须留下来（写入状态目录），下次启动时由 `residual_report` 提示，
/// 否则 PAC / hosts 会一直指向已经消失的本地服务。
pub fn restore_on_exit() {
    let mut errors = Vec::new();

    let github_on = git::get_github_proxy()
        .ok()
        .flatten()
        .is_some_and(|v| git::is_local_smart_proxy(&v, crate::PROXY_PORT));
    if github_on || has_pending_gitproxy_restore() {
        let r = gitproxy_disable();
        if !r.ok {
            errors.push(format!("Git 代理恢复失败：{}", r.message));
        }
    }

    if let Err(e) = crate::browser::restore_on_exit() {
        errors.push(format!("系统 PAC 恢复失败：{e}"));
    }

    // MITM 必须一起还原：nginx 随进程退出消失，hosts 里的 127.0.0.1 会让 GitHub 彻底不可达
    let mitm = crate::mitm::status();
    if mitm.hosts_written || mitm.nginx_running {
        if let Err(e) = crate::mitm::disable() {
            errors.push(format!("浏览器 MITM 还原失败：{e}"));
        }
    }

    write_restore_errors(&errors);
}

/// 卸载清理：在删除程序文件之前把系统配置完整还原。
///
/// 比 `disable_all` 多覆盖 hosts 加速块与 SSH 443 块（卸载后没人再维护它们）。
/// 任何一步失败都返回失败：卸载器据此保留 nginx 运行文件，
/// 避免出现“hosts 指向 127.0.0.1 而工具已被删除”的断网状态。
pub fn cleanup_for_uninstall() -> ApiResult {
    let mitm = crate::mitm::status();
    let browser = crate::browser::status();
    let git_on = match git::get_github_proxy() {
        Ok(Some(v)) => git::is_local_smart_proxy(&v, crate::PROXY_PORT),
        _ => false,
    } || has_pending_gitproxy_restore();

    let steps = vec![
        disable_step("浏览器 MITM", mitm.hosts_written || mitm.nginx_running, mitm_disable),
        disable_step("浏览器加速", browser.enabled || browser.has_snapshot, browser_disable),
        disable_step("Git 智能代理", git_on, gitproxy_disable),
        disable_step(
            "hosts 加速条目",
            hosts::get_info().has_accelerator_entries,
            hosts_clear,
        ),
        disable_step("SSH 443 配置", ssh::get_info().has_443_config, ssh_remove),
    ];

    let first_failed = steps.iter().find(|s| s.get("ok") != Some(&Value::Bool(true)));
    if let Some(failed) = first_failed {
        let mut r = ApiResult::error(format!(
            "{}：{}",
            failed.get("step").and_then(Value::as_str).unwrap_or(""),
            failed.get("detail").and_then(Value::as_str).unwrap_or("")
        ));
        r.data = Some(json!({"steps": steps}));
        return r;
    }
    write_restore_errors(&[]);
    ApiResult::success_data("卸载前清理完成", json!({"steps": steps}))
}
