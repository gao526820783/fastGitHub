//! hosts 文件管理模块
//! 全程按字节处理：hosts 可能是 GBK 编码，按文本解码再写回会把中文注释变成乱码
use crate::utils::{
    bytes_contains, get_app_dir, get_hosts_path, is_admin, read_bytes, strip_marked_block,
    trim_ascii_bytes, write_bytes, GITHUB_DOMAINS,
};
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;

const MARKER_BEGIN: &[u8] = b"# >>> GitHub Accelerator BEGIN >>>";
const MARKER_END: &[u8] = b"# <<< GitHub Accelerator END <<<";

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
    let content = read_bytes(&path);
    let count = content
        .split(|b| *b == b'\n')
        .filter(|line| {
            !trim_ascii_bytes(line).starts_with(b"#")
                && GITHUB_DOMAINS
                    .iter()
                    .any(|d| bytes_contains(&line.to_ascii_lowercase(), d.as_bytes()))
        })
        .count();
    HostsInfo {
        path: path.to_string_lossy().to_string(),
        admin: is_admin(),
        has_accelerator_entries: bytes_contains(&content, MARKER_BEGIN),
        entry_count: count,
        backup_exists: backup_path().exists(),
        content_preview: content
            .split(|b| *b == b'\n')
            .filter(|line| bytes_contains(line, b"github"))
            .take(20)
            .map(|line| String::from_utf8_lossy(line).to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

pub fn create_backup() -> Result<String, String> {
    let path = get_hosts_path();
    let content = read_bytes(&path);
    if content.is_empty() {
        return Err("无法读取 hosts 文件，请检查权限".into());
    }
    let backup = backup_path();
    write_bytes(&backup, &content)?;
    Ok(format!("备份成功: {}", backup.display()))
}

pub fn restore_backup() -> Result<String, String> {
    let backup = backup_path();
    if !backup.exists() {
        return Err("未找到备份文件".into());
    }
    let content = read_bytes(&backup);
    if content.is_empty() {
        return Err("无法读取备份文件，已取消恢复".into());
    }
    write_bytes(&get_hosts_path(), &content)?;
    Ok("已从备份恢复 hosts 文件".into())
}

/// 移除本工具写入的加速块；标记异常时拒绝继续，避免误删用户配置
fn strip_block(content: &[u8]) -> Result<Vec<u8>, String> {
    strip_marked_block(content, MARKER_BEGIN, MARKER_END)
}

/// 应用加速 hosts 条目
pub fn apply_entries(entries: &[(String, String)]) -> Result<String, String> {
    let path = get_hosts_path();
    let original = read_bytes(&path);
    if original.is_empty() {
        return Err("无法读取 hosts 文件".into());
    }

    // 先严格校验并移除旧块。标记不完整时直接返回，不能继续写备份或 hosts。
    // 自动备份也不能带本工具的加速块，否则"恢复备份"就还原不回原始状态。
    let pristine = strip_block(&original)?;
    // 备份写不进去就不动 hosts，避免出现改完无法还原的情况
    write_bytes(&backup_path(), &pristine)
        .map_err(|e| format!("备份 hosts 失败，已取消修改：{}", e))?;

    let mut content = pristine;
    if !content.ends_with(b"\n") {
        content.push(b'\n');
    }
    content.push(b'\n');
    content.extend_from_slice(MARKER_BEGIN);
    content.push(b'\n');

    let mut seen = HashSet::new();
    let mut written = 0usize;
    for (domain, ip) in entries {
        if seen.insert(domain.clone()) {
            content.extend_from_slice(format!("{} {}\n", ip, domain).as_bytes());
            written += 1;
        }
    }
    content.extend_from_slice(MARKER_END);
    content.push(b'\n');

    write_bytes(&path, &content)?;
    // 刷新 DNS 缓存
    crate::utils::run_shell("ipconfig /flushdns");
    Ok(format!("已写入 {} 条加速记录，DNS 缓存已刷新", written))
}

/// 清除加速条目
pub fn clear_entries() -> Result<String, String> {
    let path = get_hosts_path();
    let original = read_bytes(&path);
    if original.is_empty() {
        return Err("无法读取 hosts 文件，已取消清除".into());
    }
    let cleaned = strip_block(&original)?;
    write_bytes(&path, &cleaned)?;
    crate::utils::run_shell("ipconfig /flushdns");
    Ok("已清除 GitHub 加速 hosts 条目".into())
}
