//! 浏览器加速：通过系统 PAC（自动代理配置脚本）让浏览器访问 GitHub 时走本地智能代理。
//!
//! 原理：PAC 是按域名分流的 JavaScript，浏览器只把 GitHub 系域名发给 127.0.0.1:PROXY_PORT，
//! 其余域名 DIRECT 直连。这样复用 gitproxy 的多 IP 轮换逻辑，又不影响其他网站和程序。
//!
//! 关键点：
//! - 只改 HKCU 的 AutoConfigURL（ REG_SZ ），不动 ProxyEnable/ProxyServer，避免覆盖用户已有的全局代理。
//! - 启用前把原值存成快照；关闭 / 退出时恢复。快照缺失时绝不去猜原值、绝不乱删。
//! - PAC 里写 `PROXY ...; DIRECT`，即使本程序没开、代理连不上，浏览器也能自动回落到直连，不会断网。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::utils::run_command;

const IE_SETTINGS: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";

/// 本工具写入的 PAC 地址：由本地智能代理直接提供，不额外占端口、不落文件。
pub fn pac_url() -> String {
    format!("http://127.0.0.1:{}/proxy.pac", crate::PROXY_PORT)
}

/// 非 GitHub 域名的回落策略：保留用户原有的系统代理（如 Clash），没有则直连。
/// 这样启用本功能不会让用户其他网站的翻墙通道失效。
fn fallback_proxy() -> String {
    #[cfg(windows)]
    {
        let enabled = read_reg_value("ProxyEnable")
            .map_or(false, |v| v.trim().eq_ignore_ascii_case("0x1"));
        if enabled {
            if let Some(server) = read_reg_value("ProxyServer") {
                // 可能是 http=127.0.0.1:7890;https=... 的分协议写法
                let addr = server
                    .split(';')
                    .find_map(|seg| seg.strip_prefix("http="))
                    .unwrap_or(server.trim());
                if !addr.is_empty() {
                    return format!("PROXY {addr}; DIRECT");
                }
            }
        }
    }
    "DIRECT".into()
}

/// PAC 脚本：GitHub 系域名走本地智能代理，其余域名沿用用户原有代理或直连。
/// `PROXY ...; DIRECT` 让代理不可用时浏览器自动回落，不会断网。
pub fn pac_script() -> String {
    format!(
        "function FindProxyForURL(url, host) {{\n\
         \x20   host = host.toLowerCase();\n\
         \x20   if (host == \"github.com\" || host == \"githubusercontent.com\" ||\n\
         \x20       host.endsWith(\".github.com\") ||\n\
         \x20       host.endsWith(\".githubusercontent.com\") ||\n\
         \x20       host.endsWith(\".githubassets.com\")) {{\n\
         \x20       return \"PROXY 127.0.0.1:{}; DIRECT\";\n\
         \x20   }}\n\
         \x20   return \"{}\";\n\
         }}\n",
        crate::PROXY_PORT,
        fallback_proxy()
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PacSnapshot {
    /// 启用前 AutoConfigURL 的值。None 表示原本不存在（恢复时要删除该值）。
    auto_config_url: Option<String>,
}

impl PacSnapshot {
    fn path() -> PathBuf {
        crate::utils::get_state_dir().join("browser-pac.json")
    }
}

/// 浏览器加速状态
#[derive(Debug, Clone, Serialize)]
pub struct BrowserStatus {
    /// 系统 AutoConfigURL 是否指向本工具的 PAC
    pub enabled: bool,
    /// 当前系统 AutoConfigURL（空表示未设置）
    pub auto_config_url: String,
    /// 期望的 PAC 地址
    pub pac_url: String,
    /// 是否存在恢复快照
    pub has_snapshot: bool,
    /// 是否检测到他人设置的 PAC（存在且不是本工具的）
    pub conflicting: bool,
}

pub fn status() -> BrowserStatus {
    let current = read_auto_config_url().unwrap_or_default();
    let pac = pac_url();
    let enabled = current == pac;
    let has_snapshot = PacSnapshot::path().exists();
    BrowserStatus {
        enabled,
        conflicting: !current.is_empty() && !enabled,
        auto_config_url: current,
        pac_url: pac,
        has_snapshot,
    }
}

/// 查询注册表某个字符串值；不存在或读不到返回 None。
fn read_reg_value(name: &str) -> Option<String> {
    #[cfg(windows)]
    {
        let (code, stdout, _) = run_command("reg", &["query", IE_SETTINGS, "/v", name]);
        if code != 0 {
            return None;
        }
        // 形如：    AutoConfigURL    REG_SZ    http://...
        // 值本身可能带空格，取 REG_<TYPE> 之后的全部内容。
        for line in stdout.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 && parts[0].eq_ignore_ascii_case(name) {
                let type_pos = line.find(parts[1]).unwrap_or(0) + parts[1].len();
                return Some(line[type_pos..].trim().to_string());
            }
        }
    }
    #[cfg(not(windows))]
    let _ = name;
    None
}

fn read_auto_config_url() -> Option<String> {
    read_reg_value("AutoConfigURL")
}

/// 写注册表字符串值
fn write_reg_value(name: &str, value: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (code, _, err) = run_command(
            "reg",
            &["add", IE_SETTINGS, "/v", name, "/t", "REG_SZ", "/d", value, "/f"],
        );
        if code != 0 {
            return Err(format!("写入系统代理配置 {name} 失败：{err}"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (name, value);
        Err("浏览器加速仅支持 Windows".into())
    }
}

/// 删除注册表值；值不存在视为成功。
fn delete_reg_value(name: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (code, _, err) = run_command("reg", &["delete", IE_SETTINGS, "/v", name, "/f"]);
        if code != 0 && !err.contains("找不到") {
            return Err(format!("删除系统代理配置 {name} 失败：{err}"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        Err("浏览器加速仅支持 Windows".into())
    }
}

/// 通知 WinINET / 浏览器系统代理设置已变化，无需重启浏览器。
#[cfg(windows)]
fn notify_proxy_changed() {
    use std::ffi::c_void;
    #[link(name = "wininet")]
    extern "system" {
        fn InternetSetOptionW(
            h: *mut c_void,
            option: u32,
            buffer: *mut c_void,
            buffer_len: u32,
        ) -> i32;
    }
    const INTERNET_OPTION_SETTINGS_CHANGED: u32 = 39;
    const INTERNET_OPTION_REFRESH: u32 = 37;
    unsafe {
        InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null_mut(), 0);
        InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_REFRESH, std::ptr::null_mut(), 0);
    }
}

#[cfg(not(windows))]
fn notify_proxy_changed() {}

/// 启用浏览器加速。会在写系统设置前保存原始值快照。
pub fn enable() -> Result<String, String> {
    let stats = crate::gitproxy::get_stats()
        .ok_or_else(|| "智能代理未运行，无法启用浏览器加速".to_string())?;
    if !stats.running {
        return Err("智能代理未运行，无法启用浏览器加速".into());
    }

    let current = status();
    if current.enabled {
        return Ok("浏览器加速已处于启用状态".into());
    }
    // 有快照但当前 PAC 不是我们的：可能用户手动改过或上一次没恢复干净。
    // 此时绝不能覆盖原值——先要求恢复，避免把用户的 PAC 丢失。
    if current.has_snapshot {
        return Err("检测到上次浏览器加速尚未恢复。请先点“关闭浏览器加速”恢复原设置，再重新启用。".into());
    }
    if current.conflicting {
        return Err(format!(
            "系统已配置了其他自动代理脚本（{}）。为避免覆盖你的设置，未做修改；请先在系统代理设置里清除后再启用。",
            current.auto_config_url
        ));
    }

    // 直接读原始值，保留“原本不存在（None）”与“原本是空串”的区别，恢复时才能精确还原。
    let snapshot = PacSnapshot { auto_config_url: read_auto_config_url() };
    // 先写快照成功，再动系统设置。写不进去就放弃，绝不裸改。
    let bytes = serde_json::to_vec_pretty(&snapshot)
        .map_err(|e| format!("序列化浏览器代理快照失败：{e}"))?;
    crate::utils::write_bytes(&PacSnapshot::path(), &bytes)
        .map_err(|e| format!("保存浏览器代理快照失败，已取消修改：{e}"))?;

    if let Err(e) = write_reg_value("AutoConfigURL", &current.pac_url) {
        let _ = std::fs::remove_file(PacSnapshot::path());
        return Err(e);
    }
    notify_proxy_changed();

    Ok(format!(
        "浏览器加速已启用（{}）。仅 GitHub 系域名走本地代理，其他网站直连；Chrome / Edge 等跟随系统代理的浏览器立即生效。",
        current.pac_url
    ))
}

/// 关闭浏览器加速，恢复启用前的 AutoConfigURL。
pub fn disable() -> Result<String, String> {
    let snapshot_path = PacSnapshot::path();
    let bytes = std::fs::read(&snapshot_path)
        .map_err(|_| "未找到浏览器加速快照，未修改系统设置（可能从未启用，或快照已被清理）".to_string())?;
    let snapshot: PacSnapshot = serde_json::from_slice(&bytes)
        .map_err(|e| format!("浏览器加速快照损坏（{e}），为避免误删系统设置，未做修改"))?;

    let restore = match snapshot.auto_config_url {
        Some(url) => write_reg_value("AutoConfigURL", &url),
        None => delete_reg_value("AutoConfigURL"),
    };
    if let Err(e) = restore {
        return Err(format!("{e}；快照已保留，请修复后重试"));
    }
    if let Err(e) = std::fs::remove_file(&snapshot_path) {
        return Err(format!("系统设置已恢复，但快照未能删除：{e}；下次可能重复恢复"));
    }
    notify_proxy_changed();
    Ok("浏览器加速已关闭，系统代理设置已恢复".into())
}

/// 程序退出时调用：只有确认是当前工具设置的 PAC 才恢复，避免动用户后来改的设置。
pub fn restore_on_exit() {
    let s = status();
    if s.enabled || (s.has_snapshot && s.auto_config_url.is_empty()) {
        let _ = disable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pac_contains_proxy_and_direct_fallback() {
        let pac = pac_script();
        assert!(pac.contains("PROXY 127.0.0.1:17891"));
        assert!(pac.contains("DIRECT"));
        for domain in ["github.com", ".githubusercontent.com", ".githubassets.com"] {
            assert!(pac.contains(domain), "PAC 缺少域名 {domain}");
        }
    }

    #[test]
    fn pac_url_is_served_by_proxy_port() {
        let pac = pac_script();
        // PAC 脚本里的代理必须和 PAC 自身的 URL 用同一个端口
        let port = crate::PROXY_PORT;
        assert!(pac.contains(&format!("PROXY 127.0.0.1:{port}")));
        assert_eq!(pac_url(), format!("http://127.0.0.1:{port}/proxy.pac"));
    }
}
