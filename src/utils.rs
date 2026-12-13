//! 通用工具函数
use std::path::{Path, PathBuf};
use std::process::Command;

/// 检测管理员权限 (Windows)
#[cfg(windows)]
pub fn is_admin() -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    // 通过尝试打开需要管理员权限的文件简单判断
    let windir = std::env::var_os("WINDIR").unwrap_or_default();
    let hosts = PathBuf::from(windir)
        .join("System32")
        .join("drivers")
        .join("etc")
        .join("hosts");
    // 尝试以写方式打开，普通用户会失败
    match std::fs::OpenOptions::new().write(true).open(&hosts) {
        Ok(_) => true,
        Err(_) => {
            // 备用：检测 whoami /groups 中的管理员组
            let _ = OsStr::new("").encode_wide().count(); // keep import used
            run_command("net", &["session"]).0 == 0
        }
    }
}

#[cfg(not(windows))]
pub fn is_admin() -> bool {
    run_command("id", &["-u"]).1.trim() == "0"
}

/// 执行命令，返回 (exit_code, stdout, stderr)
pub fn run_command(program: &str, args: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    match cmd.output() {
        Ok(out) => (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ),
        Err(e) => (-1, String::new(), e.to_string()),
    }
}

/// 执行 shell 命令 (通过 cmd /c 或 sh -c)
pub fn run_shell(command: &str) -> (i32, String, String) {
    #[cfg(windows)]
    return run_command("cmd", &["/c", command]);
    #[cfg(not(windows))]
    return run_command("sh", &["-c", command]);
}

pub fn get_hosts_path() -> PathBuf {
    #[cfg(windows)]
    {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        windir.join("System32").join("drivers").join("etc").join("hosts")
    }
    #[cfg(not(windows))]
    PathBuf::from("/etc/hosts")
}

pub fn get_user_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn get_ssh_config_path() -> PathBuf {
    get_user_home().join(".ssh").join("config")
}

pub fn get_app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 用户可写的状态目录。恢复快照不能放在可能只读的 Program Files 中，
/// 否则会出现“无法保存原值 → 不敢启用”或重启后丢失恢复信息。
pub fn get_state_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("GitHubAccelerator");
    }
    get_user_home().join(".github-accelerator")
}

pub fn read_bytes(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

/// 原子写入：先写同目录临时文件并落盘，再改名覆盖目标。
/// 直接 `fs::write` 覆盖系统 hosts 时，中途失败或进程被杀会把原文件截断。
pub fn write_bytes(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // 改名会连带去掉只读属性，所以目标只读时直接报错，不悄悄绕过用户的保护
    if std::fs::metadata(path).map_or(false, |m| m.permissions().readonly()) {
        return Err(format!("{} 是只读文件，请先取消只读属性", path.display()));
    }
    let name = path
        .file_name()
        .ok_or("无效的文件路径")?
        .to_string_lossy()
        .to_string();
    let tmp = path.with_file_name(format!("{}.tmp{}", name, std::process::id()));

    let result = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();

    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

/// 字节串查找子串
pub fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// 去掉首尾 ASCII 空白（含 \r），用于和标记行比较
pub fn trim_ascii_bytes(mut line: &[u8]) -> &[u8] {
    while let Some((first, rest)) = line.split_first() {
        if !first.is_ascii_whitespace() {
            break;
        }
        line = rest;
    }
    while let Some((last, rest)) = line.split_last() {
        if !last.is_ascii_whitespace() {
            break;
        }
        line = rest;
    }
    line
}

/// 移除 begin/end 标记之间的内容（标记行本身也去掉），其余字节原样保留。
///
/// 标记块必须完整、成对且不能嵌套。任何异常都返回错误，调用方必须因此放弃写文件：
/// 特别是只有 BEGIN、丢失 END 时，绝不能把其后的用户内容当成工具块删除。
pub fn strip_marked_block(
    content: &[u8],
    begin: &[u8],
    end: &[u8],
) -> Result<Vec<u8>, String> {
    let marker_error = |detail: &str| {
        format!(
            "检测到异常的工具标记块（{}）。为避免误删后续用户配置，已取消写入；\
             请手动检查 BEGIN/END 标记是否完整、成对且顺序正确",
            detail
        )
    };

    let mut result = Vec::with_capacity(content.len());
    let mut skipping = false;

    // split_inclusive 保留行尾，未参与删除的行可以逐字节写回，包括 CRLF 和末行无换行。
    for line in content.split_inclusive(|b| *b == b'\n') {
        let trimmed = trim_ascii_bytes(line);
        if trimmed == begin {
            if skipping {
                return Err(marker_error("BEGIN 嵌套"));
            }
            skipping = true;
            continue;
        }
        if trimmed == end {
            if !skipping {
                return Err(marker_error("存在没有对应 BEGIN 的 END"));
            }
            skipping = false;
            continue;
        }
        if !skipping {
            result.extend_from_slice(line);
        }
    }

    if skipping {
        return Err(marker_error("BEGIN 后缺少 END"));
    }
    Ok(result)
}

#[cfg(test)]
mod marked_block_tests {
    use super::strip_marked_block;

    const BEGIN: &[u8] = b"# >>> TEST BEGIN >>>";
    const END: &[u8] = b"# <<< TEST END <<<";

    fn strip(content: &[u8]) -> Result<Vec<u8>, String> {
        strip_marked_block(content, BEGIN, END)
    }

    #[test]
    fn missing_end_is_rejected() {
        let content = b"127.0.0.1 localhost\n# >>> TEST BEGIN >>>\n10.0.0.1 github.com\nuser line after lost END\n";
        let err = strip(content).expect_err("未闭合标记块必须报错");
        assert!(err.contains("缺少 END"), "意外错误: {err}");
    }

    #[test]
    fn orphan_end_is_rejected() {
        let content = b"keep before\n# <<< TEST END <<<\nkeep after\n";
        assert!(strip(content).is_err());
    }

    #[test]
    fn end_before_begin_is_rejected() {
        let content = b"# <<< TEST END <<<\n# >>> TEST BEGIN >>>\n";
        assert!(strip(content).is_err());
    }

    #[test]
    fn nested_begin_is_rejected() {
        let content = b"# >>> TEST BEGIN >>>\n# >>> TEST BEGIN >>>\n# <<< TEST END <<<\n";
        assert!(strip(content).is_err());
    }

    #[test]
    fn valid_block_removes_only_marked_lines() {
        let content = b"before\r\n# >>> TEST BEGIN >>>\r\n10.0.0.1 github.com\r\n# <<< TEST END <<<\r\nafter\r\n";
        assert_eq!(strip(content).unwrap(), b"before\r\nafter\r\n");
    }

    #[test]
    fn multiple_valid_blocks_are_removed() {
        let content = b"a\n# >>> TEST BEGIN >>>\nx\n# <<< TEST END <<<\nb\n# >>> TEST BEGIN >>>\ny\n# <<< TEST END <<<\nc";
        assert_eq!(strip(content).unwrap(), b"a\nb\nc");
    }

    #[test]
    fn no_markers_preserves_all_bytes() {
        let content = b"\x41\x42\xff\xfe\r\nuser hosts line without final newline";
        assert_eq!(strip(content).unwrap(), content);
    }

    #[test]
    fn end_on_last_line_without_newline_is_recognized() {
        let content = b"before\n# >>> TEST BEGIN >>>\nx\n# <<< TEST END <<<";
        assert_eq!(strip(content).unwrap(), b"before\n");
    }

    #[test]
    fn empty_content_is_unchanged() {
        assert_eq!(strip(b"").unwrap(), b"");
    }
}

/// 解析 hosts 文件行，返回是否为 GitHub 相关条目
#[allow(dead_code)]
pub fn is_github_hosts_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    GITHUB_DOMAINS.iter().any(|d| lower.contains(&d.to_ascii_lowercase()))
}

pub const GITHUB_DOMAINS: &[&str] = &[
    "github.com",
    "www.github.com",
    "codeload.github.com",
    "raw.githubusercontent.com",
    "gist.github.com",
    "github.githubassets.com",
    "avatars.githubusercontent.com",
    "objects.githubusercontent.com",
];
