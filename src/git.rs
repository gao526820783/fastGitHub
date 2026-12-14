//! Git 配置优化模块
use crate::utils::{read_bytes, run_command, write_bytes};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize)]
pub struct GitConfigItem {
    pub key: String,
    pub value: String,
    pub recommended: String,
    pub optimized: bool,
}

const OPTIMIZED_CONFIGS: &[(&str, &str, &str)] = &[
    ("http.version", "HTTP/1.1", "HTTP/1.1 在某些网络下更稳定"),
    ("http.lowSpeedLimit", "0", "禁用低速限制"),
    ("http.lowSpeedTime", "999999", "避免低速中断"),
    ("http.keepAlive", "true", "保持长连接"),
];

/// 旧版本推荐过、现在不建议保留的键，应用优化时顺手清掉。
/// gitconfig.retry 根本不是合法的 Git 配置键；core.compression=0 关闭压缩，
/// 慢网下传输量反而变大，与"加速"目标相反。
/// 注意 http.postBuffer 不在此列：GitHub 同样不推荐，但它在某些 HTTP/1.1 + 代理环境下确实有用，
/// 所以只是不再主动推荐，不去清除用户已经设置的值。
const OBSOLETE_CONFIGS: &[&str] = &["gitconfig.retry", "core.compression"];

/// 一次读取全部全局配置，避免每个键都起一个 git 进程
fn git_list() -> HashMap<String, String> {
    let (_, stdout, _) = run_command("git", &["config", "--global", "--list"]);
    stdout
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
        .collect()
}

fn git_set(key: &str, value: &str) -> bool {
    let (code, _, _) = run_command("git", &["config", "--global", key, value]);
    code == 0
}

pub fn get_configs() -> Vec<GitConfigItem> {
    let cfg = git_list();
    OPTIMIZED_CONFIGS
        .iter()
        .map(|(key, value, _desc)| {
            let current = cfg.get(&key.to_ascii_lowercase()).cloned().unwrap_or_default();
            GitConfigItem {
                key: key.to_string(),
                value: current.clone(),
                recommended: value.to_string(),
                optimized: current == *value,
            }
        })
        .collect()
}

/// 被“Git 优化”删除的用户配置原值。
/// 删除之前必须先记下来：用户可能真的设过 core.compression，不能无声无息地抹掉。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ObsoleteBackup {
    values: HashMap<String, String>,
}

fn obsolete_backup_path() -> std::path::PathBuf {
    crate::utils::get_state_dir().join("git-optimize-backup.json")
}

fn load_obsolete_backup() -> ObsoleteBackup {
    serde_json::from_slice(&read_bytes(&obsolete_backup_path())).unwrap_or_default()
}

fn backup_obsolete_configs() -> Result<(), String> {
    let mut backup = load_obsolete_backup();
    let mut changed = false;
    for key in OBSOLETE_CONFIGS {
        // 只记录第一次看到的原值，后续重复优化不能覆盖
        if backup.values.contains_key(*key) {
            continue;
        }
        if let Ok(Some(value)) = read_single_optional(key) {
            backup.values.insert(key.to_string(), value);
            changed = true;
        }
    }
    if changed {
        let bytes = serde_json::to_vec_pretty(&backup)
            .map_err(|e| format!("序列化 Git 配置备份失败：{e}"))?;
        write_bytes(&obsolete_backup_path(), &bytes)
            .map_err(|e| format!("保存 Git 配置备份失败，已取消删除旧配置：{e}"))?;
    }
    Ok(())
}

pub fn has_optimize_backup() -> bool {
    obsolete_backup_path().exists()
}

/// 恢复“Git 优化”时删除的用户配置原值。
pub fn restore_optimization_backup() -> Result<String, String> {
    let path = obsolete_backup_path();
    if !path.exists() {
        return Err("没有可恢复的 Git 配置备份".into());
    }
    let backup: ObsoleteBackup = serde_json::from_slice(&read_bytes(&path))
        .map_err(|e| format!("Git 配置备份损坏（{e}），未做修改"))?;
    let mut restored = Vec::new();
    for (key, value) in &backup.values {
        git_set_checked(key, value)?;
        restored.push(key.clone());
    }
    if let Err(e) = std::fs::remove_file(&path) {
        return Err(format!("配置已恢复，但备份文件未能删除：{e}"));
    }
    Ok(format!("已恢复 {} 项被删除的配置：{}", restored.len(), restored.join("、")))
}

pub fn apply_optimizations() -> Result<String, String> {
    let (code, _, _) = run_command("git", &["--version"]);
    if code != 0 {
        return Err("未检测到 Git，请先安装 Git".into());
    }
    let mut count = 0;
    let mut failed = Vec::new();
    for (key, value, _) in OPTIMIZED_CONFIGS {
        let (code, _, err) = run_command("git", &["config", "--global", key, value]);
        if code == 0 {
            count += 1;
        } else {
            // 旧实现忽略失败，“已应用 0 项”也按成功提示，用户以为优化生效了
            let detail = if err.trim().is_empty() { "Git 命令执行失败".to_string() } else { err.trim().to_string() };
            failed.push(format!("{key}（{detail}）"));
        }
    }
    // 先备份再删除：删除用户配置必须可恢复
    backup_obsolete_configs()?;
    for key in OBSOLETE_CONFIGS {
        let _ = run_command("git", &["config", "--global", "--unset", key]);
    }
    if !failed.is_empty() {
        return Err(format!(
            "以下 Git 配置写入失败（其余 {} 项已应用）：{}",
            count,
            failed.join("、")
        ));
    }
    Ok(format!("已应用 {} 项 Git 网络优化配置", count))
}

pub fn get_proxy() -> (String, String) {
    let cfg = git_list();
    (
        cfg.get("http.proxy").cloned().unwrap_or_default(),
        cfg.get("https.proxy").cloned().unwrap_or_default(),
    )
}

/// 只对 GitHub HTTPS 远程生效，避免全局代理把公司内网、GitLab 等仓库也送入本地端口。
pub const GITHUB_PROXY_KEY: &str = "http.https://github.com.proxy";

/// 旧版本全局代理键在启用前的状态。
///
/// 之前用 `Option<Option<String>>` 表达，但 `Some(None)`（已确认原本不存在）序列化成 `null`
/// 之后读回来会变成 `None`（未知），重启后旧版本遗留的全局代理就永远不会被清理。
/// 这里用显式带状态的枚举，并兼容旧快照里的 `null` / 字符串。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyGlobal {
    /// 未能安全记录（多值 / 读取失败）：恢复时完全不碰
    Unknown,
    /// 已确认原本不存在
    Absent,
    /// 原本的唯一值
    Value(String),
}

impl Serialize for LegacyGlobal {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        match self {
            LegacyGlobal::Unknown => map.serialize_entry("state", "unknown")?,
            LegacyGlobal::Absent => map.serialize_entry("state", "absent")?,
            LegacyGlobal::Value(value) => {
                map.serialize_entry("state", "value")?;
                map.serialize_entry("value", value)?;
            }
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for LegacyGlobal {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value {
            // 旧快照里的 null：无法区分“原本不存在”与“未知”，按安全侧处理（不碰）
            serde_json::Value::Null => LegacyGlobal::Unknown,
            serde_json::Value::String(s) => LegacyGlobal::Value(s),
            serde_json::Value::Object(map) => match map.get("state").and_then(|s| s.as_str()) {
                Some("absent") => LegacyGlobal::Absent,
                Some("value") => LegacyGlobal::Value(
                    map.get("value").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                ),
                _ => LegacyGlobal::Unknown,
            },
            _ => LegacyGlobal::Unknown,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySnapshot {
    /// None 表示键原本不存在；Some 保留启用前的唯一值。
    pub github: Option<String>,
    /// 旧版本曾把智能代理写入全局代理。
    pub legacy_global_http: LegacyGlobal,
    pub legacy_global_https: LegacyGlobal,
}

fn git_config_error(action: &str, key: &str, stderr: &str) -> String {
    let detail = if stderr.trim().is_empty() {
        "Git 命令执行失败".to_string()
    } else {
        stderr.trim().to_string()
    };
    format!("{action}失败（{key}）：{detail}")
}

fn git_get_all(key: &str) -> Result<Vec<String>, String> {
    let (code, stdout, stderr) = run_command(
        "git",
        &["config", "--global", "--get-all", key],
    );
    if code == 0 {
        Ok(stdout.lines().map(str::to_string).collect())
    } else if code == 1 && stderr.trim().is_empty() {
        // git config --get-all：键不存在时返回 1，这是正常的查询结果。
        Ok(Vec::new())
    } else {
        Err(git_config_error("读取 Git 代理配置", key, &stderr))
    }
}

fn git_unset_one(key: &str) -> Result<(), String> {
    let (code, _, stderr) = run_command(
        "git",
        &["config", "--global", "--unset", key],
    );
    // 使用 --unset 而非 --unset-all：若读取后并发出现多个值，让 Git 拒绝删除，
    // 不能把用户新增的其他代理值一并清掉。不存在的键返回 5，也按错误处理。
    if code == 0 {
        Ok(())
    } else {
        Err(git_config_error("清除 Git 代理配置", key, &stderr))
    }
}

fn git_set_checked(key: &str, value: &str) -> Result<(), String> {
    let (code, _, stderr) = run_command("git", &["config", "--global", key, value]);
    if code == 0 {
        Ok(())
    } else {
        Err(git_config_error("写入 Git 代理配置", key, &stderr))
    }
}

fn read_single_optional(key: &str) -> Result<Option<String>, String> {
    let values = git_get_all(key)?;
    match values.as_slice() {
        [] => Ok(None),
        [value] => Ok(Some(value.clone())),
        _ => Err(format!(
            "检测到多个全局 {key} 值。为避免覆盖用户配置，已停止修改；\
             请先在 Git 配置中合并或清理重复值"
        )),
    }
}

/// 读取 GitHub 专属代理；若存在多个值则报错，不能用普通 set 覆盖。
pub fn get_github_proxy() -> Result<Option<String>, String> {
    read_single_optional(GITHUB_PROXY_KEY)
}

/// 仅供恢复流程检查旧版本全局键；多值或读取失败必须由调用方提示，不能忽略。
pub fn read_single_optional_for_recovery(key: &str) -> Result<Option<String>, String> {
    read_single_optional(key)
}

/// 保存启用前状态。旧版本曾把本地地址写入全局键；这种"死地址"不能当作原值保留，
/// 否则关闭时会恢复到一个已停止的端口。识别为本工具地址时记录为"原本不存在"。
pub fn snapshot_smart_proxy(port: u16) -> Result<ProxySnapshot, String> {
    fn normalize(value: Result<Option<String>, String>, port: u16) -> LegacyGlobal {
        match value {
            // 多值或读取失败：无法安全判断，恢复时完全不碰。
            Err(_) => LegacyGlobal::Unknown,
            // 原本不存在。
            Ok(None) => LegacyGlobal::Absent,
            // 本工具旧版本遗留的本地地址：等同于原本没有用户代理。
            Ok(Some(v)) if is_local_smart_proxy(&v, port) => LegacyGlobal::Absent,
            Ok(Some(v)) => LegacyGlobal::Value(v),
        }
    }

    Ok(ProxySnapshot {
        github: get_github_proxy()?,
        legacy_global_http: normalize(read_single_optional("http.proxy"), port),
        legacy_global_https: normalize(read_single_optional("https.proxy"), port),
    })
}

pub fn is_local_smart_proxy(value: &str, port: u16) -> bool {
    let normalized = value.trim().trim_end_matches('/');
    normalized.eq_ignore_ascii_case(&format!("http://127.0.0.1:{port}"))
        || normalized.eq_ignore_ascii_case(&format!("http://localhost:{port}"))
}

fn set_github_proxy(url: &str) -> Result<(), String> {
    // 先读取可同时发现多值、配置损坏和 Git 不可用，避免写入一半才失败。
    let previous = get_github_proxy()?;
    if previous.as_deref() == Some(url) {
        return Ok(());
    }
    git_set_checked(GITHUB_PROXY_KEY, url)
}

pub fn enable_smart_proxy(url: &str) -> Result<(), String> {
    set_github_proxy(url)
}

/// 仅当当前值仍是本工具设置的本地地址时才替换，避免覆盖用户在启用后的外部修改。
pub fn restore_smart_proxy(snapshot: &ProxySnapshot, port: u16) -> Result<Vec<String>, String> {
    let mut messages = Vec::new();

    match get_github_proxy() {
        Ok(Some(current)) if is_local_smart_proxy(&current, port) => {
            restore_optional(GITHUB_PROXY_KEY, snapshot.github.as_deref())?;
            messages.push("GitHub 专属代理已恢复".to_string());
        }
        Ok(None) => {}
        Ok(Some(_)) => messages.push(format!(
            "保留当前 {GITHUB_PROXY_KEY}（已被外部修改，不是本工具的本地代理）"
        )),
        Err(e) => return Err(e),
    }

    // 清理旧版本写入的全局值。只有快照完整、当前仍是本工具本地地址时才动。
    restore_legacy_global("http.proxy", &snapshot.legacy_global_http, port, &mut messages)?;
    restore_legacy_global("https.proxy", &snapshot.legacy_global_https, port, &mut messages)?;

    Ok(messages)
}

fn restore_optional(key: &str, original: Option<&str>) -> Result<(), String> {
    match original {
        Some(value) => git_set_checked(key, value),
        None => git_unset_one(key),
    }
}

fn restore_legacy_global(
    key: &str,
    original: &LegacyGlobal,
    port: u16,
    messages: &mut Vec<String>,
) -> Result<(), String> {
    let original = match original {
        // 启用前未能安全记录全局值，本次恢复不得触碰它。
        LegacyGlobal::Unknown => return Ok(()),
        LegacyGlobal::Absent => None,
        LegacyGlobal::Value(value) => Some(value.as_str()),
    };
    let current = read_single_optional(key)?;
    if current.as_deref().is_some_and(|v| is_local_smart_proxy(v, port)) {
        // 若启用前已有同一个本地 URL，也照快照写回；不能因为值相同就误删。
        restore_optional(key, original)?;
        messages.push(format!("旧版本遗留的全局 {key} 已恢复"));
    }
    Ok(())
}

/// Git/curl 支持的代理协议
const PROXY_SCHEMES: &[&str] = &["http", "https", "socks4", "socks4a", "socks5", "socks5h"];

/// 校验并规范化手动输入的代理地址；非法输入必须在写入 Git 配置前拒绝。
///
/// 允许形如 `http://user:pass@host:port`、`socks5://127.0.0.1:1080`、
/// `http://[::1]:8080` 的地址。拒绝缺少协议、未知协议、路径/查询、空白与控制字符、
/// 非法端口，避免把错误字符串写进全局代理导致所有 Git 操作失败。
fn normalize_proxy_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("代理地址不能为空".into());
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("代理地址不能包含空格、换行等空白或控制字符".into());
    }

    let (scheme, rest) = url
        .split_once("://")
        .ok_or("代理地址必须以协议开头，例如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080")?;
    let scheme = scheme.to_ascii_lowercase();
    if !PROXY_SCHEMES.contains(&scheme.as_str()) {
        return Err(format!(
            "不支持的代理协议：{}（可用：http、https、socks4、socks4a、socks5、socks5h）",
            scheme
        ));
    }

    let authority = rest.trim_end_matches('/');
    if authority.is_empty() {
        return Err("代理地址缺少主机名".into());
    }
    if authority.contains('/') || authority.contains('?') || authority.contains('#') {
        return Err("代理地址不应包含路径、查询参数或片段".into());
    }

    // 用户名/密码可选；按最后一个 @ 分割，允许密码中包含 @ 之外的常见字符。
    let hostport = match authority.rsplit_once('@') {
        Some((userinfo, hp)) => {
            if userinfo.is_empty() {
                return Err("代理地址的账号部分为空".into());
            }
            hp
        }
        None => authority,
    };
    if hostport.is_empty() {
        return Err("代理地址缺少主机名".into());
    }

    let (host, port) = if let Some(stripped) = hostport.strip_prefix('[') {
        // IPv6 必须写成 [addr] 或 [addr]:port
        let (addr, after) = stripped
            .split_once(']')
            .ok_or("IPv6 代理地址缺少右方括号")?;
        if addr.is_empty() {
            return Err("代理地址缺少主机名".into());
        }
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p),
            None if after.is_empty() => None,
            None => return Err("IPv6 地址后的端口格式不正确".into()),
        };
        (format!("[{addr}]"), port)
    } else {
        match hostport.rsplit_once(':') {
            // 仅当冒号后全是数字时才视为端口，避免把主机名里的冒号误判（正常 DNS 名不含冒号）。
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => {
                (h.to_string(), Some(p))
            }
            Some((_, _)) => return Err("代理端口格式不正确，必须是 1-65535 的数字".into()),
            None => (hostport.to_string(), None),
        }
    };

    if host.is_empty() {
        return Err("代理地址缺少主机名".into());
    }
    if !host.starts_with('[') && host.contains(':') {
        return Err("IPv6 代理地址需要用方括号，例如 http://[::1]:8080".into());
    }
    if host.chars().any(|c| c.is_whitespace() || "/?#@".contains(c)) {
        return Err("代理地址的主机名包含非法字符".into());
    }

    if let Some(port) = port {
        let number: u32 = port
            .parse()
            .map_err(|_| format!("代理端口无效：{port}"))?;
        if number == 0 || number > 65535 {
            return Err(format!("代理端口超出范围（1-65535）：{port}"));
        }
    }

    Ok(format!("{scheme}://{authority}"))
}

pub fn set_proxy(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return clear_proxy();
    }
    // 校验通过后使用规范化结果写入，保证 Git 里保存的是合法地址。
    let url = normalize_proxy_url(url)?;
    // 保留“手动代理”原有语义：对全部 HTTP(S) 远程生效。
    let old_http = read_single_optional("http.proxy")?;
    // 先确认 https.proxy 可安全读取（尤其要拒绝多值），再开始写入。
    let _old_https = read_single_optional("https.proxy")?;
    git_set_checked("http.proxy", &url)?;
    if let Err(e) = git_set_checked("https.proxy", &url) {
        let rollback = restore_optional("http.proxy", old_http.as_deref());
        let detail = match rollback {
            Ok(()) => "已恢复 http.proxy 原值".to_string(),
            Err(re) => format!("且 http.proxy 回滚失败：{re}"),
        };
        return Err(format!("{e}；{detail}"));
    }
    Ok(format!("Git 全局代理已设置为: {}（对所有远程生效）", url))
}

pub fn clear_proxy() -> Result<String, String> {
    // 手动“清除代理”是用户明确要求清除全局值；先读取以区分不存在和真实失败。
    for key in ["http.proxy", "https.proxy"] {
        if read_single_optional(key)?.is_some() {
            git_unset_one(key)?;
        }
    }
    Ok("已清除 Git 全局代理配置".into())
}

#[cfg(test)]
mod proxy_scope_tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard, OnceLock};

    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "fastgithub-proxy-scope-{}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct TestEnv {
        _lock: MutexGuard<'static, ()>,
        _dir: TempDir,
        old_global: Option<std::ffi::OsString>,
        old_system: Option<std::ffi::OsString>,
        old_home: Option<std::ffi::OsString>,
    }

    impl TestEnv {
        fn new() -> Self {
            static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
            let lock = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
            let dir = TempDir::new();
            let old_global = std::env::var_os("GIT_CONFIG_GLOBAL");
            let old_system = std::env::var_os("GIT_CONFIG_NOSYSTEM");
            let old_home = std::env::var_os("HOME");
            std::env::set_var("GIT_CONFIG_GLOBAL", dir.path().join(".gitconfig"));
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
            // 防止 HOME 影响 XDG 配置；GIT_CONFIG_GLOBAL 已明确指定，不会写真实用户配置。
            std::env::set_var("HOME", dir.path());
            Self { _lock: lock, _dir: dir, old_global, old_system, old_home }
        }

        fn git(&self, args: &[&str]) -> String {
            let (code, stdout, stderr) = run_command("git", args);
            assert_eq!(code, 0, "git {args:?} 失败: {stderr}");
            stdout
        }

        fn set_all(&self, key: &str, values: &[&str]) {
            for value in values {
                self.git(&["config", "--global", "--add", key, value]);
            }
        }

        fn urlmatch(&self, url: &str) -> String {
            // get-urlmatch 无匹配时返回 1，这是预期结果，不能用 git() 断言成功。
            let (_, stdout, _) = run_command(
                "git",
                &["config", "--get-urlmatch", "http.proxy", url],
            );
            stdout
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            restore_env("GIT_CONFIG_GLOBAL", self.old_global.take());
            restore_env("GIT_CONFIG_NOSYSTEM", self.old_system.take());
            restore_env("HOME", self.old_home.take());
        }
    }

    fn restore_env(key: &str, value: Option<std::ffi::OsString>) {
        match value {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }

    fn snapshot(github: Option<&str>) -> ProxySnapshot {
        ProxySnapshot {
            github: github.map(str::to_string),
            legacy_global_http: LegacyGlobal::Absent,
            legacy_global_https: LegacyGlobal::Absent,
        }
    }

    #[test]
    fn github_scope_does_not_affect_other_urls() {
        let env = TestEnv::new();
        enable_smart_proxy("http://127.0.0.1:17891").unwrap();

        assert_eq!(
            env.urlmatch("https://github.com/org/repo.git"),
            "http://127.0.0.1:17891"
        );
        assert_eq!(env.urlmatch("https://gitlab.com/org/repo.git"), "");
        assert_eq!(env.urlmatch("https://github.com.evil.example/org/repo.git"), "");
        assert_eq!(env.urlmatch("http://github.com/org/repo.git"), "");
    }

    #[test]
    fn restore_restores_original_github_value_and_leaves_global_untouched() {
        let env = TestEnv::new();
        env.set_all(GITHUB_PROXY_KEY, &["http://original.invalid:7890"]);
        env.set_all("http.proxy", &["http://global.invalid:8080"]);
        let original = snapshot(Some("http://original.invalid:7890"));

        enable_smart_proxy("http://127.0.0.1:17891").unwrap();
        restore_smart_proxy(&original, 17891).unwrap();

        assert_eq!(get_github_proxy().unwrap().as_deref(), Some("http://original.invalid:7890"));
        assert_eq!(read_single_optional("http.proxy").unwrap().as_deref(), Some("http://global.invalid:8080"));
    }

    #[test]
    fn restore_removes_key_when_it_was_originally_absent() {
        let _env = TestEnv::new();
        enable_smart_proxy("http://127.0.0.1:17891").unwrap();
        restore_smart_proxy(&snapshot(None), 17891).unwrap();
        assert_eq!(get_github_proxy().unwrap(), None);
    }

    #[test]
    fn multiple_github_values_are_not_overwritten() {
        let env = TestEnv::new();
        env.set_all(GITHUB_PROXY_KEY, &["http://one.invalid:1", "http://two.invalid:2"]);
        let err = enable_smart_proxy("http://127.0.0.1:17891").unwrap_err();
        assert!(err.contains("多个"), "意外错误: {err}");
        let values = git_get_all(GITHUB_PROXY_KEY).unwrap();
        assert_eq!(values, ["http://one.invalid:1", "http://two.invalid:2"]);
    }

    #[test]
    fn externally_changed_github_value_is_preserved() {
        let _env = TestEnv::new();
        enable_smart_proxy("http://127.0.0.1:17891").unwrap();
        git_set_checked(GITHUB_PROXY_KEY, "http://user-changed.invalid:9").unwrap();

        restore_smart_proxy(&snapshot(None), 17891).unwrap();
        assert_eq!(
            get_github_proxy().unwrap().as_deref(),
            Some("http://user-changed.invalid:9")
        );
    }

    #[test]
    fn legacy_global_local_proxy_is_restored_from_snapshot() {
        let env = TestEnv::new();
        env.set_all("http.proxy", &["http://127.0.0.1:17891"]);
        env.set_all("https.proxy", &["http://127.0.0.1:17891"]);
        let mut original = snapshot(None);
        original.legacy_global_http = LegacyGlobal::Value("http://original-global.invalid:8080".into());
        original.legacy_global_https = LegacyGlobal::Absent;

        restore_smart_proxy(&original, 17891).unwrap();

        assert_eq!(
            read_single_optional("http.proxy").unwrap().as_deref(),
            Some("http://original-global.invalid:8080")
        );
        assert_eq!(read_single_optional("https.proxy").unwrap(), None);
    }

    #[test]
    fn stale_local_legacy_global_is_treated_as_absent() {
        let env = TestEnv::new();
        env.set_all("http.proxy", &["http://127.0.0.1:17891"]);
        env.set_all("https.proxy", &["http://127.0.0.1:17891"]);

        let snap = snapshot_smart_proxy(17891).unwrap();
        assert_eq!(snap.legacy_global_http, LegacyGlobal::Absent);
        assert_eq!(snap.legacy_global_https, LegacyGlobal::Absent);

        // 关闭时必须清除死地址，而不是把它当成原值恢复。
        restore_smart_proxy(&snap, 17891).unwrap();
        assert_eq!(read_single_optional("http.proxy").unwrap(), None);
        assert_eq!(read_single_optional("https.proxy").unwrap(), None);
    }

    #[test]
    fn invalid_proxy_url_is_rejected_without_touching_config() {
        let env = TestEnv::new();
        env.set_all("http.proxy", &["http://keep.invalid:1"]);
        env.set_all("https.proxy", &["http://keep.invalid:1"]);

        let err = set_proxy("127.0.0.1:7890").unwrap_err();
        assert!(err.contains("协议"), "意外错误: {err}");
        assert_eq!(
            read_single_optional("http.proxy").unwrap().as_deref(),
            Some("http://keep.invalid:1")
        );
        assert_eq!(
            read_single_optional("https.proxy").unwrap().as_deref(),
            Some("http://keep.invalid:1")
        );
    }

    #[test]
    fn unknown_legacy_global_snapshot_is_never_touched() {
        let env = TestEnv::new();
        env.set_all("http.proxy", &["http://127.0.0.1:17891", "http://second.invalid:2"]);
        let mut original = snapshot(None);
        original.legacy_global_http = LegacyGlobal::Unknown;

        // 当前全局值是多值，读取会失败；恢复也必须直接跳过而不是报错或删除。
        restore_smart_proxy(&original, 17891).unwrap();
        assert_eq!(
            git_get_all("http.proxy").unwrap(),
            ["http://127.0.0.1:17891", "http://second.invalid:2"]
        );
    }
}

#[cfg(test)]
mod snapshot_roundtrip_tests {
    use super::{LegacyGlobal, ProxySnapshot};

    #[test]
    fn legacy_global_states_survive_json_roundtrip() {
        for state in [
            LegacyGlobal::Unknown,
            LegacyGlobal::Absent,
            LegacyGlobal::Value("http://original.invalid:8080".into()),
        ] {
            let snapshot = ProxySnapshot {
                github: None,
                legacy_global_http: state.clone(),
                legacy_global_https: state.clone(),
            };
            let bytes = serde_json::to_vec(&snapshot).unwrap();
            let back: ProxySnapshot = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(back.legacy_global_http, state);
            assert_eq!(back.legacy_global_https, state);
        }
    }

    #[test]
    fn legacy_snapshots_are_still_readable() {
        // 旧快照里 Some(None) 已经塌陷成 null：必须能读，且按“未知”安全处理
        let old = br#"{"github":null,"legacy_global_http":null,"legacy_global_https":"http://x.invalid:1"}"#;
        let snapshot: ProxySnapshot = serde_json::from_slice(old).unwrap();
        assert_eq!(snapshot.legacy_global_http, LegacyGlobal::Unknown);
        assert_eq!(
            snapshot.legacy_global_https,
            LegacyGlobal::Value("http://x.invalid:1".into())
        );
    }
}

#[cfg(test)]
mod proxy_url_validation_tests {
    use super::normalize_proxy_url;

    #[test]
    fn accepts_supported_proxy_urls() {
        for (input, expected) in [
            ("http://127.0.0.1:7890", "http://127.0.0.1:7890"),
            (" socks5://127.0.0.1:1080 ", "socks5://127.0.0.1:1080"),
            ("HTTP://proxy.example.com:8080", "http://proxy.example.com:8080"),
            ("https://proxy.example.com", "https://proxy.example.com"),
            ("http://user:pass@host:8080", "http://user:pass@host:8080"),
            ("http://[::1]:8080", "http://[::1]:8080"),
            ("http://127.0.0.1:7890/", "http://127.0.0.1:7890"),
            ("socks5h://127.0.0.1:1080", "socks5h://127.0.0.1:1080"),
        ] {
            assert_eq!(
                normalize_proxy_url(input).unwrap(),
                expected,
                "输入: {input}"
            );
        }
    }

    #[test]
    fn rejects_invalid_proxy_urls() {
        for input in [
            "127.0.0.1:7890",
            "ftp://127.0.0.1:21",
            "http://",
            "http://:8080",
            "http://host:0",
            "http://host:65536",
            "http://host:abc",
            "http://host:",
            "http://host/path",
            "http://host?x=1",
            "http://ho st:80",
            "http://host:80\ninjected",
            "http://[::1",
            "http://::1:8080",
        ] {
            assert!(
                normalize_proxy_url(input).is_err(),
                "应拒绝非法地址: {input:?}"
            );
        }
    }
}

/// 配置 GitHub 镜像替换（可选，用于 raw/codeload 加速）
#[allow(dead_code)]
pub fn set_mirror(enabled: bool) -> Result<String, String> {
    let mirror = "https://ghproxy.net/https://github.com/";
    let key = "url.https://ghproxy.net/https://github.com/.insteadOf";
    if enabled {
        git_set("url.https://ghproxy.net/https://github.com/.insteadOf", "https://github.com/");
        Ok(format!("已启用镜像替换: {}", mirror))
    } else {
        let _ = run_command("git", &["config", "--global", "--unset", key]);
        Ok("已关闭镜像替换".into())
    }
}
