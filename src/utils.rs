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
            decode_output(&out.stdout).trim().to_string(),
            decode_output(&out.stderr).trim().to_string(),
        ),
        Err(e) => (-1, String::new(), e.to_string()),
    }
}

/// 解码子进程输出。git 输出 UTF-8，但 taskkill / reg / certutil 这些系统命令按系统代码页
/// 输出（中文系统是 GBK）。一律按 UTF-8 解码会把失败原因变成乱码，界面上只剩一排方框，
/// 用户无从判断到底哪里失败。合法 UTF-8 原样返回，否则按系统 ANSI 代码页解码。
#[cfg(windows)]
fn decode_output(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetACP() -> u32;
        fn MultiByteToWideChar(
            code_page: u32,
            flags: u32,
            multi_byte_str: *const u8,
            multi_byte: i32,
            wide_char_str: *mut u16,
            wide_char: i32,
        ) -> i32;
    }

    let fallback = || String::from_utf8_lossy(bytes).to_string();
    if bytes.is_empty() || bytes.len() > i32::MAX as usize {
        return fallback();
    }
    unsafe {
        let code_page = GetACP();
        let len = MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        );
        if len <= 0 {
            return fallback();
        }
        let mut wide = vec![0u16; len as usize];
        let written = MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            len,
        );
        if written <= 0 {
            return fallback();
        }
        String::from_utf16_lossy(&wide[..written as usize])
    }
}

#[cfg(not(windows))]
fn decode_output(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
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
///
/// 目录名与安装目录（`%LOCALAPPDATA%\GitHubAccelerator`）刻意区分：安装目录会被卸载器
/// 删除，状态目录若与之混放，快照、提权脚本和 hosts 副本要么被卸载一起删掉（丢失恢复信息），
/// 要么残留（卸载后仍在改系统配置）。便携版与安装版也因此不再共用同一份快照。
pub fn get_state_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("GitHubAcceleratorState");
    }
    get_user_home().join(".github-accelerator")
}

/// 旧版本把状态文件直接放在 `%LOCALAPPDATA%\GitHubAccelerator`（与安装目录同名）。
/// 升级后必须把还没恢复的快照搬过来，否则用户会失去“关闭并恢复原配置”的依据。
pub fn migrate_state_dir() {
    #[cfg(windows)]
    {
        let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else { return };
        let legacy = PathBuf::from(local_app_data).join("GitHubAccelerator");
        let current = get_state_dir();
        if legacy == current || !legacy.is_dir() {
            return;
        }
        let _ = std::fs::create_dir_all(&current);
        for name in [
            "git-smart-proxy.json",
            "browser-pac.json",
            "git-optimize-backup.json",
            "restore-errors.log",
        ] {
            let from = legacy.join(name);
            let to = current.join(name);
            if from.is_file() && !to.exists() {
                // 搬不动就复制，绝不能因为权限问题丢掉恢复快照
                if std::fs::rename(&from, &to).is_err() {
                    let _ = std::fs::copy(&from, &to);
                }
            }
        }
        let legacy_backup = legacy.join("backups").join("hosts.backup");
        let current_backup = current.join("backups").join("hosts.backup");
        if legacy_backup.is_file() && !current_backup.exists() {
            if let Some(parent) = current_backup.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(&legacy_backup, &current_backup);
        }
    }
}

pub fn read_bytes(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

/// 原子写入：先写同目录临时文件并落盘，再改名覆盖目标。
/// 直接 `fs::write` 覆盖系统 hosts 时，中途失败或进程被杀会把原文件截断。
///
/// 覆盖已有文件时优先用 `ReplaceFileW`：它保留原文件的 ACL / 属性 / 创建时间。
/// 纯 rename 只会让新文件继承目录 ACL，hosts 与 `~/.ssh/config` 的权限设置会被改掉。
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

    let staged = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = staged {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }

    let result = if path.exists() {
        // 目标被占用等情况下 ReplaceFileW 会失败；退化为原地覆盖，ACL 同样保留，
        // 代价是中途被杀可能留下半截文件（内容已经先在临时文件里落盘）。
        replace_file_preserving_acl(&tmp, path)
            .or_else(|_| overwrite_in_place(path, data))
    } else {
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    let _ = std::fs::remove_file(&tmp);
    Ok(())
}

/// 用替换文件覆盖目标，保留目标的 ACL / 属性（Windows `ReplaceFileW`）。
#[cfg(windows)]
fn replace_file_preserving_acl(replacement: &Path, target: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn ReplaceFileW(
            replaced_file_name: *const u16,
            replacement_file_name: *const u16,
            backup_file_name: *const u16,
            replace_flags: u32,
            exclude: *mut c_void,
            reserved: *mut c_void,
        ) -> i32;
    }

    const REPLACEFILE_IGNORE_MERGE_ERRORS: u32 = 0x0000_0002;
    const REPLACEFILE_IGNORE_ACL_ERRORS: u32 = 0x0000_0004;

    let wide = |p: &Path| -> Vec<u16> {
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    };
    let target_w = wide(target);
    let replacement_w = wide(replacement);
    let ok = unsafe {
        ReplaceFileW(
            target_w.as_ptr(),
            replacement_w.as_ptr(),
            std::ptr::null(),
            REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_file_preserving_acl(replacement: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::rename(replacement, target)
}

/// 原地覆盖：保留文件本身的 ACL 与属性，只换内容。
fn overwrite_in_place(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().write(true).truncate(true).open(path)?;
    f.write_all(data)?;
    f.sync_all()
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

/// 解析一条 hosts 行里的主机名（小写、去掉末尾的点）。注释行与空行返回空。
///
/// Windows 对同名多行 hosts 记录会全部返回且顺序不按文件顺序，所以“把块放最前面就能抢占”
/// 这个前提并不成立：只有把同名旧记录停用掉，写入的记录才会确定生效。
pub fn hosts_line_domains(line: &[u8]) -> Vec<String> {
    let trimmed = trim_ascii_bytes(line);
    if trimmed.is_empty() || trimmed.starts_with(b"#") {
        return Vec::new();
    }
    let mut tokens = trimmed
        .split(|b| b.is_ascii_whitespace())
        .filter(|t| !t.is_empty());
    // 第一个 token 是 IP，其后是主机名，直到行内注释为止
    if tokens.next().is_none() {
        return Vec::new();
    }
    let mut domains = Vec::new();
    for token in tokens {
        if token.starts_with(b"#") {
            break;
        }
        let name = String::from_utf8_lossy(token)
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if !name.is_empty() {
            domains.push(name);
        }
    }
    domains
}

/// 本工具停用冲突行时加的前缀；清除时按前缀原样还原，不丢用户内容。
pub const DISABLED_LINE_PREFIX: &[u8] = b"#GitHubAccelerator-disabled# ";

/// 把与 `domains` 同名的生效 hosts 行注释掉（原内容保留在注释里，可还原）。
/// 返回新内容与被停用的域名清单，供调用方如实提示用户。
pub fn disable_conflicting_lines(content: &[u8], domains: &[&str]) -> (Vec<u8>, Vec<String>) {
    let wanted: Vec<String> = domains.iter().map(|d| d.to_ascii_lowercase()).collect();
    let mut out = Vec::with_capacity(content.len() + 64);
    let mut disabled: Vec<String> = Vec::new();
    for line in content.split_inclusive(|b| *b == b'\n') {
        let (body, ending) = split_line_ending(line);
        if trim_ascii_bytes(body).starts_with(DISABLED_LINE_PREFIX) {
            out.extend_from_slice(line);
            continue;
        }
        let hit: Option<String> = hosts_line_domains(body)
            .into_iter()
            .find(|d| wanted.iter().any(|w| w == d));
        match hit {
            Some(domain) => {
                if !disabled.contains(&domain) {
                    disabled.push(domain);
                }
                out.extend_from_slice(DISABLED_LINE_PREFIX);
                out.extend_from_slice(body);
                out.extend_from_slice(ending);
            }
            None => out.extend_from_slice(line),
        }
    }
    (out, disabled)
}

/// 还原被 `disable_conflicting_lines` 停用的行。
pub fn restore_disabled_lines(content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len());
    for line in content.split_inclusive(|b| *b == b'\n') {
        let (body, ending) = split_line_ending(line);
        let lead = body.len() - body.iter().skip_while(|b| b.is_ascii_whitespace()).count();
        let rest = &body[lead..];
        if rest.starts_with(DISABLED_LINE_PREFIX) {
            out.extend_from_slice(&body[..lead]);
            out.extend_from_slice(&rest[DISABLED_LINE_PREFIX.len()..]);
            out.extend_from_slice(ending);
        } else {
            out.extend_from_slice(line);
        }
    }
    out
}

/// 拆出行尾换行（CRLF / LF / 无），其余部分作为行体。
fn split_line_ending(line: &[u8]) -> (&[u8], &[u8]) {
    if line.ends_with(b"\r\n") {
        (&line[..line.len() - 2], &line[line.len() - 2..])
    } else if line.ends_with(b"\n") {
        (&line[..line.len() - 1], &line[line.len() - 1..])
    } else {
        (line, &[])
    }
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

/// 解析 hosts 文件行，返回是否为 GitHub 相关条目。
/// 按主机名精确匹配：`notgithub.com`、`github.com.evil.example` 都不算。
#[allow(dead_code)]
pub fn is_github_hosts_line(line: &str) -> bool {
    let domains = hosts_line_domains(line.as_bytes());
    domains
        .iter()
        .any(|d| GITHUB_DOMAINS.iter().any(|known| known.eq_ignore_ascii_case(d)))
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

#[cfg(test)]
mod hosts_line_tests {
    use super::{disable_conflicting_lines, hosts_line_domains, restore_disabled_lines};

    #[test]
    fn domains_are_parsed_and_comments_ignored() {
        assert_eq!(hosts_line_domains(b"1.2.3.4 github.com www.github.com\r\n"),
            vec!["github.com".to_string(), "www.github.com".to_string()]);
        assert_eq!(hosts_line_domains(b"  1.2.3.4\tGitHub.COM.  # note"), vec!["github.com".to_string()]);
        assert!(hosts_line_domains(b"# 1.2.3.4 github.com").is_empty());
        assert!(hosts_line_domains(b"   ").is_empty());
        // 子串不算：notgithub.com 不是 github.com
        assert_eq!(hosts_line_domains(b"1.2.3.4 notgithub.com"), vec!["notgithub.com".to_string()]);
    }

    #[test]
    fn conflicting_lines_are_disabled_and_restored_losslessly() {
        let original = b"127.0.0.1 localhost\r\n20.6.7.17 github.com\r\n# user comment\r\n1.1.1.1 api.github.com\r\n";
        let (disabled, hits) = disable_conflicting_lines(original, &["github.com", "api.github.com"]);
        assert_eq!(hits, vec!["github.com".to_string(), "api.github.com".to_string()]);
        assert!(hosts_line_domains(&disabled).iter().all(|d| d != "github.com" && d != "api.github.com"));
        // 停用后生效的同名记录只剩注释；还原必须逐字节回到原样
        assert_eq!(restore_disabled_lines(&disabled), original);
    }

    #[test]
    fn unrelated_lines_are_untouched() {
        let original = b"127.0.0.1 localhost\n1.2.3.4 notgithub.com\n";
        let (disabled, hits) = disable_conflicting_lines(original, &["github.com"]);
        assert!(hits.is_empty());
        assert_eq!(disabled, original);
    }
}

