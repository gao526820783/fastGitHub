# GitHub 加速助手 MCP 接入说明

> 适用版本：新增 `--mcp` 参数后的 `github-accelerator.exe`。
> 用途：让 WorkBuddy、Cursor、Claude Desktop 等支持 MCP 的智能体直接调用本工具的全部加速能力，遇到 `git push` 失败、GitHub 打不开时不再需要手工翻 nginx 日志。

## 原理

程序支持 `--mcp` 启动参数。加上后**不进入 GUI 事件循环**，改为走 stdio 上的 JSON-RPC 2.0 消息循环：从 stdin 逐行读请求，向 stdout 逐行写响应。工具实现直接复用 `api.rs` 的编排函数，没有额外依赖，也不需要引入 MCP SDK。

程序编译为 `windows_subsystem = "windows"`（不弹控制台），但由 MCP 客户端用管道拉起时 stdin/stdout 照样能继承，不影响通信。

## 配置方法

在客户端的 MCP 配置文件里新增一条 server。WorkBuddy 的配置文件是 `~/.workbuddy/mcp.json`，Claude Desktop 是 `%APPDATA%\Claude\claude_desktop_config.json`，Cursor 是项目或用户级的 `mcp.json`。字段含义一致：

```json
{
  "mcpServers": {
    "github-accelerator": {
      "type": "stdio",
      "command": "D:\\fastGitHub\\github-accelerator.exe",
      "args": ["--mcp"],
      "alwaysLoad": true
    }
  }
}
```

字段说明：

| 字段 | 值 | 说明 |
|------|-----|------|
| `command` | exe 的绝对路径 | Windows 路径里的反斜杠在 JSON 中必须写成 `\\`，换成你自己的安装目录 |
| `args` | `["--mcp"]` | 不加这个参数就是普通 GUI 启动，不会进入 MCP 模式 |
| `alwaysLoad` | `true` | WorkBuddy 特有字段，不加可能不会自动加载 |
| `type` | `"stdio"` | 通信方式 |

如果配置文件里已有其他 server（如 codegraph），**追加条目即可，不要覆盖整个文件**。

## 激活步骤（关键）

写好配置文件**不等于生效**：

1. **完全退出 WorkBuddy 再重开**。只关对话窗口没用——MCP 配置在进程启动时读取。可以通过任务管理器确认没有残留的 `WorkBuddy-app.exe`。
2. 重启后打开**连接器管理页面**，在右上角的自定义连接器入口找到 `github-accelerator`，点 **Trust**（信任）。自定义 MCP server 不会自动激活，这一步必须手动做。
3. 验证：让智能体列出可用工具，或直接调用 `gh_status`。看到 `状态获取成功` 即接入完成。

其他客户端一般只需重启应用，不需要 Trust 这一步。

## 可用工具

共 13 个，全部无入参。返回值统一为 MCP `content[].text`，内容是 `ApiResult` 的 JSON（`ok` / `message` / `data`）；`ok = false` 时同时置 `isError = true`。

| 工具名 | 对应函数 | 用途 |
|--------|----------|------|
| `gh_status` | `status()` | 总览状态：hosts、SSH 443、Git 代理、智能代理、本地代理、版本 |
| `gh_diagnose` | `diagnose()` | 诊断 DNS 污染与 443 链路延迟，会发起多次网络探测（数秒到数十秒） |
| `gh_enable_all` | `enable_all()` | 一键开启：Git 智能代理 → 浏览器加速 → MITM，已开的跳过 |
| `gh_disable_all` | `disable_all()` | 一键关闭并恢复启用前配置：MITM → 浏览器加速 → Git 智能代理 |
| `gh_gitproxy_enable` | `gitproxy_enable()` | 只启用 Git 智能代理，仅改 GitHub HTTPS 远程的专属代理 |
| `gh_gitproxy_disable` | `gitproxy_disable()` | 只关闭 Git 智能代理并恢复原值 |
| `gh_mitm_enable` | `mitm_enable()` | 只启用浏览器 MITM 加速（本地根 CA + hosts + 443 终止 TLS） |
| `gh_mitm_disable` | `mitm_disable()` | 只关闭浏览器 MITM，还原 hosts 并移除根证书 |
| `gh_hosts_apply` | `hosts_apply()` | 写入 GitHub 优选 IP 的 hosts 条目 |
| `gh_hosts_backup` | `hosts_backup()` | 备份当前 hosts 文件 |
| `gh_hosts_restore` | `hosts_restore()` | 从备份恢复 hosts 文件 |
| `gh_git_optimize` | `git_optimize()` | 优化 Git 全局参数（HTTP 版本、缓冲、压缩等） |
| `gh_gen_wrappers` | `gen_wrappers()` | 生成 `gpull.bat` / `gpush.bat` / `git-retry.ps1` 重试脚本 |

## 推荐调用流程

遇到 push / pull 失败或 GitHub 访问异常时：

1. `gh_diagnose` —— 先看是 DNS 污染、443 不通还是 HTTPS 超时。
2. `gh_git_optimize` —— 修 Git 侧参数（低速度限制、HTTP 版本等）。
3. `gh_gitproxy_enable` —— 启用智能代理；只有 Git 走代理且不想动系统设置时用这个。
4. `gh_mitm_enable` —— 浏览器也打不开时再上 MITM（需要管理员权限，会弹 UAC）。
5. 完成后用 `gh_status` 复核状态。

只需 Git 加速时，**不要**调 `gh_enable_all`——它会连浏览器 PAC 和 MITM 一起打开，改动面更大。

## 权限与注意事项

- **hosts 与 MITM 需要管理员权限**：`gh_hosts_apply`、`gh_hosts_restore`、`gh_mitm_enable`、`gh_mitm_disable` 会返回明确的权限错误。MCP server 由客户端拉起时默认未提权，需要把客户端本身以管理员身份运行。
- **不要给 MCP server 加 `--elevate`**：提权走 `Start-Process -Verb RunAs`，不继承stdin/stdout 管道，MCP 会直接断连。
- **智能代理端口**：MCP 模式启动时会同样拉起 17891 端口的本地代理。若 GUI 实例正在运行占用该端口，MCP 进程会跳过启动并复用已有代理，不影响 `gh_gitproxy_enable`。
- **修改类工具会改本机配置**：hosts、Git 全局配置、系统代理、根证书都可能被改动。智能体调用前应先向用户确认，不要自行批量执行。
- **恢复**：`gh_disable_all` 按逆序关闭并恢复；Git 代理的启用前快照保存在 `%LOCALAPPDATA%\GitHubAccelerator\git-smart-proxy.json`，只有确认恢复完成才会删除。

## 协议实现细节（供调试）

- 帧格式：换行分隔的 JSON（`\n`），每条消息一行，写完立即 flush。
- 支持方法：`initialize`（回显客户端 `protocolVersion`）、`ping`、`tools/list`、`tools/call`；兼容 `resources/list`、`prompts/list` 返回空列表，`notifications/*` 不回包。
- 支持 JSON-RPC 批处理（数组请求）；无 `id` 的请求按通知处理，不返回响应。
- 错误码：`-32601` 方法不存在，`-32602` 参数或工具名错误，`-32700` JSON 解析失败。
- `initialize` 返回的 `instructions` 里写入了推荐调用流程和「修改类工具先确认」的提示。

实现代码在 `src/mcp.rs`，入口分支在 `src/main.rs` 的 `main()` 开头（`--mcp` 分支必须先于提权和单实例检查）。
