//! hosts 文件管理模块
//! 全程按字节处理：hosts 可能是 GBK 编码，按文本解码再写回会把中文注释变成乱码
use crate::utils::{
    bytes_contains, disable_conflicting_lines, get_hosts_path, hosts_line_domains, is_admin,
    read_bytes, restore_disabled_lines, strip_marked_block, write_bytes, GITHUB_DOMAINS,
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

/// 备份放在状态目录而不是 exe 目录：程序装在只读位置时，
/// 写不进备份就等于整个 Hosts 加速不可用。
fn backup_path() -> PathBuf {
    crate::utils::get_state_dir().join("backups").join("hosts.backup")
}

/// 去掉本工具写入的一切痕迹：加速块、MITM 块、被停用的同名行。
/// 备份与恢复都必须经过它，否则“恢复备份”会把 `127.0.0.1 github.com` 一起还原回来。
fn pristine(content: &[u8]) -> Result<Vec<u8>, String> {
    let without_accel = strip_marked_block(content, MARKER_BEGIN, MARKER_END)?;
    let without_mitm =
        strip_marked_block(&without_accel, crate::mitm::MARKER_BEGIN, crate::mitm::MARKER_END)?;
    Ok(restore_disabled_lines(&without_mitm))
}

pub fn get_info() -> HostsInfo {
    let path = get_hosts_path();
    let content = read_bytes(&path);
    // 按主机名精确计数：整行子串匹配会把 notgithub.com、github.com.evil.example 也算进来
    let count = content
        .split(|b| *b == b'\n')
        .filter(|line| {
            hosts_line_domains(line).iter().any(|domain| {
                GITHUB_DOMAINS
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(domain))
            })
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
    write_bytes(&backup, &pristine(&content)?)?;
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
    // 旧备份里可能带着工具块，恢复前同样要剔除
    write_bytes(&get_hosts_path(), &pristine(&content)?)?;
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

    // MITM 块与加速块指向同一批域名，同时存在时谁生效完全不确定（实测 Windows 会全部返回），
    // 写进去也大概率不生效，所以直接拒绝而不是叠第二份记录。
    if bytes_contains(&original, crate::mitm::MARKER_BEGIN) {
        return Err(
            "hosts 中已有浏览器 MITM 记录，两者互斥且会互相覆盖。请先关闭「浏览器 MITM」再应用 Hosts 加速"
                .into(),
        );
    }

    // 先严格校验并移除旧块。标记不完整时直接返回，不能继续写备份或 hosts。
    let stripped = strip_block(&original)?;
    // 备份写不进去就不动 hosts，避免出现改完无法还原的情况
    write_bytes(&backup_path(), &stripped)
        .map_err(|e| format!("备份 hosts 失败，已取消修改：{}", e))?;

    // 同名的用户记录必须停用（原内容保留在注释里，清除时还原）：
    // Windows 对同名多行 hosts 记录会全部返回且顺序不按文件顺序，
    // 不停用就可能“提示已写入 N 条”却完全不生效。
    let domains: Vec<&str> = entries.iter().map(|(domain, _)| domain.as_str()).collect();
    let (cleaned, disabled) = disable_conflicting_lines(&stripped, &domains);

    // 块写在文件顶部：即使解析器按顺序取首个匹配，写的也是我们的记录
    let mut content = Vec::with_capacity(cleaned.len() + 1024);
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
    content.extend_from_slice(&cleaned);

    write_bytes(&path, &content)?;
    // 刷新 DNS 缓存
    crate::utils::run_shell("ipconfig /flushdns");
    let mut msg = format!("已写入 {} 条加速记录，DNS 缓存已刷新", written);
    if !disabled.is_empty() {
        msg.push_str(&format!(
            "；已停用 {} 个域名的同名旧记录（清除加速条目时自动还原）",
            disabled.len()
        ));
    }
    Ok(msg)
}

/// 清除加速条目
pub fn clear_entries() -> Result<String, String> {
    let path = get_hosts_path();
    let original = read_bytes(&path);
    if original.is_empty() {
        return Err("无法读取 hosts 文件，已取消清除".into());
    }
    let cleaned = restore_disabled_lines(&strip_block(&original)?);
    write_bytes(&path, &cleaned)?;
    crate::utils::run_shell("ipconfig /flushdns");
    Ok("已清除 GitHub 加速 hosts 条目".into())
}
