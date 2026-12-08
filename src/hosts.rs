//! hosts 文件管理模块
use crate::utils::{get_app_dir, get_hosts_path, is_admin, read_text, write_text, GITHUB_DOMAINS};
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;

const MARKER_BEGIN: &str = "# >>> GitHub Accelerator BEGIN >>>";
const MARKER_END: &str = "# <<< GitHub Accelerator END <<<";

#[derive(Debug, Clone, Serialize)]
pub struct HostsInfo {
    pub path: String,
    pub admin: bool,
    pub has_accelerator_entries: bool,
    pub entry_count: usize,
    pub backup_exists: bool,
    pub content_preview: String,
}

fn backup_path() -> PathBuf {
    get_app_dir().join("backups").join("hosts.backup")
}

pub fn get_info() -> HostsInfo {
    let path = get_hosts_path();
    let content = read_text(&path);
    let in_block = content.contains(MARKER_BEGIN);
    let count = content
        .lines()
        .filter(|l| {
            let lower = l.to_ascii_lowercase();
            GITHUB_DOMAINS.iter().any(|d| lower.contains(&d.to_ascii_lowercase()))
                && !l.trim().starts_with('#')
        })
        .count();
    HostsInfo {
        path: path.to_string_lossy().to_string(),
        admin: is_admin(),
        has_accelerator_entries: in_block,
        entry_count: count,
        backup_exists: backup_path().exists(),
        content_preview: content
            .lines()
            .filter(|l| l.contains("github"))
            .take(20)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

pub fn create_backup() -> Result<String, String> {
    let path = get_hosts_path();
    let content = read_text(&path);
    if content.is_empty() {
        return Err("无法读取 hosts 文件，请检查权限".into());
    }
    let backup = backup_path();
    write_text(&backup, &content)?;
    Ok(format!("备份成功: {}", backup.display()))
}

pub fn restore_backup() -> Result<String, String> {
    let backup = backup_path();
    if !backup.exists() {
        return Err("未找到备份文件".into());
    }
    let content = read_text(&backup);
    write_text(&get_hosts_path(), &content)?;
    Ok("已从备份恢复 hosts 文件".into())
}

/// 移除本工具写入的加速块
fn strip_block(content: &str) -> String {
    let mut result = String::new();
    let mut skipping = false;
    for line in content.lines() {
        if line.trim() == MARKER_BEGIN {
            skipping = true;
            continue;
        }
        if line.trim() == MARKER_END {
            skipping = false;
            continue;
        }
        if !skipping {
            result.push_str(line);
            result.push('\n');
        }
    }
    result
}

/// 应用加速 hosts 条目
pub fn apply_entries(entries: &[(String, String)]) -> Result<String, String> {
    let path = get_hosts_path();
    let original = read_text(&path);
    if original.is_empty() {
        return Err("无法读取 hosts 文件".into());
    }

    // 自动备份
    let _ = write_text(&backup_path(), &original);

    let mut content = strip_block(&original);
    if !content.ends_with('\n') {
        content.push('\n');
    }
    content.push('\n');
    content.push_str(MARKER_BEGIN);
    content.push('\n');

    let mut seen = HashSet::new();
    for (domain, ip) in entries {
        if seen.insert(domain.clone()) {
            content.push_str(&format!("{} {}\n", ip, domain));
        }
    }
    content.push_str(MARKER_END);
    content.push('\n');

    write_text(&path, &content)?;
    // 刷新 DNS 缓存
    crate::utils::run_shell("ipconfig /flushdns");
    Ok(format!("已写入 {} 条加速记录，DNS 缓存已刷新", entries.len()))
}

/// 清除加速条目
pub fn clear_entries() -> Result<String, String> {
    let path = get_hosts_path();
    let original = read_text(&path);
    let cleaned = strip_block(&original);
    write_text(&path, &cleaned)?;
    crate::utils::run_shell("ipconfig /flushdns");
    Ok("已清除 GitHub 加速 hosts 条目".into())
}
