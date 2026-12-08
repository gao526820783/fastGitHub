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

pub fn read_text(path: &Path) -> String {
    std::fs::read(path)
        .map(|bytes| {
            // 尝试 UTF-8，失败则 GBK 近似处理（latin1）
            String::from_utf8(bytes.clone()).unwrap_or_else(|_| {
                bytes.iter().map(|&b| b as char).collect()
            })
        })
        .unwrap_or_default()
}

pub fn write_text(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, content).map_err(|e| e.to_string())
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
