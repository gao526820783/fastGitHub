//! SSH 443 端口配置模块（绕过 22 端口封锁）
use crate::utils::{get_ssh_config_path, read_text, run_command, write_text};
use serde::Serialize;

const SSH_BLOCK_BEGIN: &str = "# >>> GitHub Accelerator SSH BEGIN >>>";
const SSH_BLOCK_END: &str = "# <<< GitHub Accelerator SSH END <<<";

const SSH_CONFIG: &str = r#"
Host github.com
    HostName ssh.github.com
    Port 443
    User git
    IdentityFile ~/.ssh/id_ed25519
    IdentitiesOnly yes
    ServerAliveInterval 60
    ServerAliveCountMax 5
"#;

#[derive(Debug, Clone, Serialize)]
pub struct SshInfo {
    pub config_path: String,
    pub has_443_config: bool,
    pub key_exists: bool,
    pub key_type: String,
    pub config_preview: String,
}

pub fn get_info() -> SshInfo {
    let path = get_ssh_config_path();
    let content = read_text(&path);
    let has_443 = content.contains("ssh.github.com") && content.contains("Port 443");
    let home = path.parent().unwrap_or(&path);

    let mut key_type = String::new();
    let mut key_exists = false;
    for name in ["id_ed25519", "id_rsa", "id_ecdsa"] {
        if home.join(name).exists() {
            key_exists = true;
            key_type = name.to_string();
            break;
        }
    }

    SshInfo {
        config_path: path.to_string_lossy().to_string(),
        has_443_config: has_443,
        key_exists,
        key_type,
        config_preview: content.lines().take(20).collect::<Vec<_>>().join("\n"),
    }
}

fn strip_ssh_block(content: &str) -> String {
    let mut result = String::new();
    let mut skipping = false;
    for line in content.lines() {
        if line.trim() == SSH_BLOCK_BEGIN {
            skipping = true;
            continue;
        }
        if line.trim() == SSH_BLOCK_END {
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

pub fn setup_443() -> Result<String, String> {
    let path = get_ssh_config_path();
    let original = read_text(&path);
    let mut content = strip_ssh_block(&original);
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push('\n');
    content.push_str(SSH_BLOCK_BEGIN);
    content.push_str(SSH_CONFIG);
    content.push('\n');
    content.push_str(SSH_BLOCK_END);
    content.push('\n');
    write_text(&path, &content)?;
    Ok("SSH 443 配置已写入，GitHub SSH 连接将走 443 端口".into())
}

pub fn remove_443() -> Result<String, String> {
    let path = get_ssh_config_path();
    let original = read_text(&path);
    let cleaned = strip_ssh_block(&original);
    write_text(&path, &cleaned)?;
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
