//! SSH 443 端口配置模块（绕过 22 端口封锁）
use crate::utils::{
    bytes_contains, get_ssh_config_path, read_bytes, run_command, strip_marked_block, write_bytes,
};
use serde::Serialize;
use std::path::Path;

const SSH_BLOCK_BEGIN: &[u8] = b"# >>> GitHub Accelerator SSH BEGIN >>>";
const SSH_BLOCK_END: &[u8] = b"# <<< GitHub Accelerator SSH END <<<";

const SSH_CONFIG_HEAD: &str = "Host github.com\n    HostName ssh.github.com\n    Port 443\n    User git\n";
const SSH_CONFIG_TAIL: &str = "    ServerAliveInterval 60\n    ServerAliveCountMax 5\n";

#[derive(Debug, Clone, Serialize)]
pub struct SshInfo {
    pub config_path: String,
    pub has_443_config: bool,
    pub key_exists: bool,
    pub key_type: String,
    pub config_preview: String,
}

/// 查找 ~/.ssh 下实际存在的私钥
fn detect_key() -> Option<String> {
    let dir = get_ssh_config_path().parent()?.to_path_buf();
    ["id_ed25519", "id_rsa", "id_ecdsa"]
        .iter()
        .find(|name| dir.join(name).exists())
        .map(|name| name.to_string())
}

pub fn get_info() -> SshInfo {
    let path = get_ssh_config_path();
    let content = read_bytes(&path);
    let has_443 = bytes_contains(&content, SSH_BLOCK_BEGIN)
        || (bytes_contains(&content, b"ssh.github.com") && bytes_contains(&content, b"Port 443"));
    let key = detect_key();

    SshInfo {
        config_path: path.to_string_lossy().to_string(),
        has_443_config: has_443,
        key_exists: key.is_some(),
        key_type: key.unwrap_or_default(),
        config_preview: content
            .split(|b| *b == b'\n')
            .take(20)
            .map(|line| String::from_utf8_lossy(line).to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn strip_ssh_block(content: &[u8]) -> Result<Vec<u8>, String> {
    strip_marked_block(content, SSH_BLOCK_BEGIN, SSH_BLOCK_END)
}

/// 写入前读取 SSH config：只有“文件尚不存在”可以当作空配置。
/// 无权限、共享冲突、路径为目录等错误必须中止，不能用空字节覆盖用户原配置。
fn read_config_for_write(path: &Path) -> Result<Vec<u8>, String> {
    match std::fs::read(path) {
        Ok(content) => Ok(content),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!(
            "读取 SSH 配置失败，已取消写入（{}）：{}",
            path.display(),
            e
        )),
    }
}

pub fn setup_443() -> Result<String, String> {
    let path = get_ssh_config_path();
    let original = read_config_for_write(&path)?;
    // 标记异常时在任何写入之前中止，尤其不能丢掉未闭合 END 之后的用户 Host 配置。
    let original_without_block = strip_ssh_block(&original)?;

    let mut content = Vec::new();
    content.extend_from_slice(SSH_BLOCK_BEGIN);
    content.push(b'\n');
    content.extend_from_slice(SSH_CONFIG_HEAD.as_bytes());
    let key = detect_key();
    if let Some(key) = &key {
        // 只在确实存在私钥时才指定 IdentityFile + IdentitiesOnly，
        // 否则只有 id_rsa 的用户会被迫使用不存在的 id_ed25519 而认证失败
        content.extend_from_slice(
            format!("    IdentityFile ~/.ssh/{}\n    IdentitiesOnly yes\n", key).as_bytes(),
        );
    }
    content.extend_from_slice(SSH_CONFIG_TAIL.as_bytes());
    content.extend_from_slice(SSH_BLOCK_END);
    content.push(b'\n');
    content.push(b'\n');

    // OpenSSH 对每个参数取首次匹配的值：块必须放在文件最前面，
    // 追加到末尾会被用户已有的 `Host github.com` 块抢先，配置写了却不生效。
    // 用户原有的内容原样保留在后面，点"移除配置"即可恢复。
    content.extend_from_slice(&original_without_block);

    write_bytes(&path, &content)?;

    let mut msg = String::from("SSH 443 配置已写入文件顶部，GitHub SSH 连接将走 443 端口");
    if key.is_none() {
        msg.push_str("（未检测到 SSH 私钥，未指定 IdentityFile）");
    }
    Ok(msg)
}

pub fn remove_443() -> Result<String, String> {
    let path = get_ssh_config_path();
    let original = read_config_for_write(&path)?;
    let cleaned = strip_ssh_block(&original)?;
    write_bytes(&path, &cleaned)?;
    Ok("已移除 SSH 443 配置".into())
}

/// 生成 SSH Key（ed25519）
pub fn generate_key(email: &str) -> Result<String, String> {
    if email.trim().is_empty() {
        return Err("请输入邮箱地址".into());
    }
    let home = get_ssh_config_path();
    let dir = home.parent().ok_or("无法确定 SSH 目录")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let key_path = dir.join("id_ed25519");
    if key_path.exists() {
        return Err("SSH Key 已存在，跳过生成".into());
    }
    let key_path_str = key_path.to_string_lossy().to_string();
    let (code, _, err) = run_command(
        "ssh-keygen",
        &["-t", "ed25519", "-C", email, "-f", &key_path_str, "-N", ""],
    );
    if code == 0 {
        Ok(format!("SSH Key 已生成: {}", key_path.display()))
    } else {
        Err(format!("生成失败: {}", err))
    }
}

/// 测试 SSH 连接
pub fn test_connection() -> (bool, String) {
    let (code, stdout, stderr) = run_command(
        "ssh",
        &[
            "-T", "git@github.com",
            "-o", "StrictHostKeyChecking=accept-new",
            "-o", "ConnectTimeout=10",
        ],
    );
    let output = format!("{}{}", stdout, stderr);
    // ssh -T 成功时返回码非 0 但输出包含 "successfully authenticated"
    let ok = output.contains("successfully authenticated") || code == 0;
    (ok, output.lines().take(3).collect::<Vec<_>>().join(" | "))
}

#[cfg(test)]
mod config_read_tests {
    use super::read_config_for_write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "fastgithub-ssh-read-{}-{}",
                std::process::id(),
                id
            ));
            std::fs::create_dir_all(&path).expect("创建测试临时目录失败");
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

    #[test]
    fn missing_config_is_treated_as_empty() {
        let temp = TempDir::new();
        // 父目录也不存在时，fs::read 同样返回 NotFound；后续写入可以创建它。
        let path = temp.path().join(".ssh").join("config");
        let content = read_config_for_write(&path).expect("不存在的配置应允许新建");
        assert!(content.is_empty());
        assert!(!path.exists(), "读取配置不应提前创建文件");
    }

    #[test]
    fn existing_config_bytes_are_preserved() {
        let temp = TempDir::new();
        let path = temp.path().join("config");
        let original = b"Host example\r\n    User test\r\n# \xff\xfe\r\n";
        std::fs::write(&path, original).unwrap();
        let content = read_config_for_write(&path).expect("已有配置应读取成功");
        assert_eq!(content, original);
    }

    #[test]
    fn non_not_found_read_error_is_rejected() {
        let temp = TempDir::new();
        let path = temp.path().join("config");
        // 在 Windows 和 Unix 上，读取目录都不是 NotFound，可稳定模拟真实读取错误。
        std::fs::create_dir(&path).unwrap();
        let err = read_config_for_write(&path).expect_err("读取失败不能被当成空配置");
        assert!(err.contains("读取 SSH 配置失败"), "意外错误: {err}");
        assert!(err.contains("已取消写入"), "错误必须明确阻止写入: {err}");
        assert!(path.is_dir(), "读取失败后不应替换原路径");
    }
}
