//! Git 配置优化模块
use crate::utils::run_command;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct GitConfigItem {
    pub key: String,
    pub value: String,
    pub recommended: String,
    pub optimized: bool,
}

const OPTIMIZED_CONFIGS: &[(&str, &str, &str)] = &[
    ("http.postBuffer", "524288000", "增大 POST 缓冲区，解决大仓库推送失败"),
    ("http.version", "HTTP/1.1", "HTTP/1.1 在某些网络下更稳定"),
    ("http.lowSpeedLimit", "0", "禁用低速限制"),
    ("http.lowSpeedTime", "999999", "避免低速中断"),
    ("core.compression", "0", "减少压缩开销"),
    ("http.keepAlive", "true", "保持长连接"),
    ("gitconfig.retry", "5", "网络重试次数（需配合脚本）"),
];

fn git_get(key: &str) -> String {
    let (_, stdout, _) = run_command("git", &["config", "--global", "--get", key]);
    stdout
}

fn git_set(key: &str, value: &str) -> bool {
    let (code, _, _) = run_command("git", &["config", "--global", key, value]);
    code == 0
}

pub fn get_configs() -> Vec<GitConfigItem> {
    OPTIMIZED_CONFIGS
        .iter()
        .map(|(key, value, _desc)| {
            let current = git_get(key);
            GitConfigItem {
                key: key.to_string(),
                value: current.clone(),
                recommended: value.to_string(),
                optimized: current == *value,
            }
        })
        .collect()
}

pub fn apply_optimizations() -> Result<String, String> {
    let (code, _, _) = run_command("git", &["--version"]);
    if code != 0 {
        return Err("未检测到 Git，请先安装 Git".into());
    }
    let mut count = 0;
    for (key, value, _) in OPTIMIZED_CONFIGS {
        if git_set(key, value) {
            count += 1;
        }
    }
    Ok(format!("已应用 {} 项 Git 网络优化配置", count))
}

pub fn get_proxy() -> (String, String) {
    (git_get("http.proxy"), git_get("https.proxy"))
}

pub fn set_proxy(url: &str) -> Result<String, String> {
    if url.is_empty() {
        return clear_proxy();
    }
    let http = git_set("http.proxy", url);
    let https = git_set("https.proxy", url);
    if http && https {
        Ok(format!("Git 代理已设置为: {}", url))
    } else {
        Err("设置代理失败，请检查 Git 配置".into())
    }
}

pub fn clear_proxy() -> Result<String, String> {
    let _ = run_command("git", &["config", "--global", "--unset", "http.proxy"]);
    let _ = run_command("git", &["config", "--global", "--unset", "https.proxy"]);
    Ok("已清除 Git 代理配置".into())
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
