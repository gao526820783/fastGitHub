//! MCP stdio 服务：JSON-RPC 2.0 over stdin/stdout。
//! 每条消息单独一行（换行分隔 JSON），不引入 MCP SDK，也不碰 GUI 事件循环。
//! 所有工具直接复用 api.rs 的编排函数，ApiResult 序列化后放进 content[].text。

use crate::api::{self, ApiResult};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

const SERVER_NAME: &str = "github-accelerator";
const FALLBACK_PROTOCOL: &str = "2024-11-05";

/// 工具表：(名称, 描述, 处理函数)。全部无入参。
type ToolHandler = fn() -> ApiResult;
const TOOLS: &[(&str, &str, ToolHandler)] = &[
    ("gh_status", "查询 GitHub 加速助手总览状态：hosts、SSH 443、Git 代理、智能代理、本地代理与版本。", api::status),
    ("gh_diagnose", "诊断 GitHub DNS 污染与 443 链路延迟。会发起多次网络探测，耗时数秒到数十秒。", api::diagnose),
    ("gh_enable_all", "一键开启全部加速：Git 智能代理 → 浏览器加速 → 浏览器 MITM。已开启的项目会跳过。", api::enable_all),
    ("gh_disable_all", "一键关闭全部加速：MITM → 浏览器加速 → Git 智能代理，并恢复启用前的配置。", api::disable_all),
    ("gh_gitproxy_enable", "仅启用 Git 智能代理，只修改 GitHub HTTPS 远程的专属代理，不影响其他仓库。需智能代理已启动。", api::gitproxy_enable),
    ("gh_gitproxy_disable", "仅关闭 Git 智能代理，并恢复启用前保存的 GitHub 代理值。", api::gitproxy_disable),
    ("gh_mitm_enable", "仅启用浏览器 MITM 加速（本地根 CA + hosts + 443 终止 TLS）。需要管理员权限，可能弹出 UAC。", api::mitm_enable),
    ("gh_mitm_disable", "仅关闭浏览器 MITM 加速，还原 hosts 并移除本地根证书。需要管理员权限。", api::mitm_disable),
    ("gh_hosts_apply", "写入 GitHub 优选 IP 的 hosts 条目。需要以管理员身份启动本 MCP server，否则返回权限错误。", api::hosts_apply),
    ("gh_hosts_backup", "备份当前 hosts 文件。", api::hosts_backup),
    ("gh_hosts_restore", "从备份恢复 hosts 文件。需要管理员权限。", api::hosts_restore),
    ("gh_git_optimize", "优化 Git 全局参数（HTTP 版本、缓冲、压缩等），用于改善 GitHub 推送/拉取稳定性。", api::git_optimize),
    ("gh_git_restore_optimizations", "恢复“Git 优化”时删除的用户配置原值（core.compression / gitconfig.retry）。", api::git_restore_optimizations),
    ("gh_cleanup_residual", "清理上次退出没还原干净的配置（指向已停止本地服务的 PAC / Git 代理 / hosts MITM 记录）。", api::cleanup_residuals),
    ("gh_gen_wrappers", "生成 Git 智能重试脚本（push/pull 失败时自动重试）。", api::gen_wrappers),
];

/// 进入 stdio 消息循环，直到 stdin 关闭。
pub fn serve() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }

        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(e) => {
                write_response(&mut out, &error_response(Value::Null, -32700, format!("Parse error: {e}")));
                continue;
            }
        };

        // JSON-RPC 允许批处理；MCP 客户端通常不发，但顺手支持，成本几乎为零。
        if request.is_array() {
            let replies: Vec<Value> = request
                .as_array()
                .unwrap()
                .iter()
                .filter_map(dispatch)
                .collect();
            if !replies.is_empty() {
                write_response(&mut out, &Value::Array(replies));
            }
        } else if let Some(reply) = dispatch(&request) {
            write_response(&mut out, &reply);
        }
    }
}

fn write_response<W: Write>(out: &mut W, value: &Value) {
    if serde_json::to_writer(&mut *out, value).is_ok() {
        // MCP stdio 用换行分隔帧；每次写完必须 flush，否则客户端会一直等。
        let _ = out.write_all(b"\n");
    }
    let _ = out.flush();
}

enum Outcome {
    Result(Value),
    Error(i64, String),
    /// notifications 没有 id，不返回响应。
    Notification,
}

fn dispatch(request: &Value) -> Option<Value> {
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let params = request.get("params");

    let outcome = match method {
        "initialize" => Outcome::Result(initialize(params)),
        "ping" => Outcome::Result(json!({})),
        "tools/list" => Outcome::Result(json!({ "tools": tool_list() })),
        "tools/call" => match params {
            Some(params) => call_tool(params),
            None => Outcome::Error(-32602, "tools/call 缺少 params".into()),
        },
        // 只列工具，不给客户端报「方法不存在」，避免部分客户端反复重试。
        "resources/list" => Outcome::Result(json!({ "resources": [] })),
        "prompts/list" => Outcome::Result(json!({ "prompts": [] })),
        m if m.starts_with("notifications/") => Outcome::Notification,
        _ => Outcome::Error(-32601, format!("Method not found: {method}")),
    };

    // 无 id 的请求按 JSON-RPC 规范视为通知，不回包。
    let id = request.get("id").cloned()?;
    Some(match outcome {
        Outcome::Result(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Outcome::Error(code, message) => error_response(id, code, message),
        Outcome::Notification => return None,
    })
}

fn error_response(id: Value, code: i64, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

fn initialize(params: Option<&Value>) -> Value {
    // 回显客户端声明的协议版本，兼容不同 WorkBuddy / Cursor / Claude Desktop 版本。
    let version = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(Value::as_str)
        .unwrap_or(FALLBACK_PROTOCOL);
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": { "listChanged": false }
        },
        "serverInfo": {
            "name": SERVER_NAME,
            "version": env!("CARGO_PKG_VERSION"),
        },
        "instructions": "GitHub 加速助手运维工具集。遇到 push/pull 失败或 GitHub 打不开时，先用 gh_diagnose 定位，再按需调用 gh_git_optimize / gh_gitproxy_enable / gh_mitm_enable。修改类工具会改动本机 hosts、Git 配置或系统代理，调用前先向用户确认。",
    })
}

fn tool_list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, description, _)| json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false,
            },
        }))
        .collect()
}

fn call_tool(params: &Value) -> Outcome {
    let name = match params.get("name").and_then(Value::as_str) {
        Some(name) => name,
        None => return Outcome::Error(-32602, "tools/call 缺少 tool 名称".into()),
    };
    let handler = match TOOLS.iter().find(|(tool_name, _, _)| *tool_name == name) {
        Some((_, _, handler)) => *handler,
        None => return Outcome::Error(-32602, format!("Unknown tool: {name}")),
    };

    let result = handler();
    let text = serde_json::to_string_pretty(&result)
        .unwrap_or_else(|_| result.message.clone());
    Outcome::Result(json!({
        "content": [{ "type": "text", "text": text }],
        "isError": !result.ok,
    }))
}
