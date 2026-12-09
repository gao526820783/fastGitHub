# GitHub 加速助手

一个本地桌面工具（Rust 编写的单一 exe），用于解决国内访问 GitHub 慢、代码拉取/推送频繁失败的问题。启动后自动打开浏览器控制面板，无需安装、无需 Python、无需额外运行时。

## 功能

| 模块 | 说明 |
|------|------|
| **网络诊断** | 通过 DoH 查询真实 IP，检测 DNS 污染、TCP 443 延迟、HTTPS 连通性 |
| **Hosts 加速** | 自动选取各 GitHub 域名延迟最低的 IP 写入 hosts，修改前自动备份，可一键恢复/清除 |
| **Git 配置优化** | 优化 postBuffer、低速度限制、HTTP 版本等参数，解决大仓库推送中断 |
| **Git 智能代理** | ★核心功能：本地代理只服务 GitHub 的 git 操作，内部多 IP 轮换 + 自动重试，根治"时通时断"。无需管理员权限、不改 hosts、不影响浏览器 |
| **Git 代理** | 一键设置/清除 Git 代理（支持 Clash、v2ray 等本地代理） |
| **SSH 443** | 将 GitHub SSH 连接切换至 443 端口，绕过 22 端口封锁；支持生成密钥与连接测试 |
| **代理检测** | 自动扫描本机常见代理端口并识别系统代理 |
| **智能重试脚本** | 生成带自动重试 5 次的 `gpull.bat` / `gpush.bat` / `git-retry.ps1` |
| **一键加速** | 自动执行：代理检测 → Git 优化 → Hosts 加速 → SSH 443 配置 |

## 使用方法

### 启动

直接双击运行 `启动助手.bat`（推荐），或运行 `github-accelerator.exe`。

- 程序会自动请求管理员权限（hosts 加速需要，UAC 弹窗点"是"即可）。
- 启动后自动打开浏览器访问 `http://127.0.0.1:17890`。
- 用完直接关闭控制台窗口即可停止服务。

> 如果不想弹 UAC，可用命令行运行：`github-accelerator.exe --no-elevate`（hosts 加速功能将不可用，其余功能正常）。
> 自定义端口：`github-accelerator.exe --port 18000`。

### 推荐流程（最简单）

1. 进入「智能代理」点击**启用 Git 智能代理**——一次设置，之后命令行 `git` 和 TortoiseGit 的 GitHub 操作都会自动走代理，内部多 IP 轮换 + 自动重试。
2. 完事。如果 TortoiseGit 之前单独设过代理，去 TortoiseGit → Settings → Network 清空，让它继承 Git 全局配置。

> **重要**：智能代理是随 exe 运行的。用代理期间需保持本程序开着；关闭程序前点「关闭（恢复直连）」，否则 Git 会指向一个不存在的代理。也可以把 exe 放进启动项常驻。

### 进阶流程

1. 进入「网络诊断」点击**开始诊断**，查看哪些域名被 DNS 污染。
2. 回到「总览」点击**一键加速**，等待完成。
3. 进入「SSH 设置」：
   - 如未生成密钥，输入邮箱点击**生成密钥**，再把 `~/.ssh/id_ed25519.pub` 添加到 GitHub 账户。
   - 点击**配置 SSH 443**，再点击**测试连接**验证。
4. 进入「Git 配置」→「智能重试脚本」点击**生成脚本**，以后用 `gpull.bat` / `gpush.bat` 代替 `git pull` / `git push`。

## 项目结构

```
github-accelerator/
├── github-accelerator.exe   # 可直接运行的程序（单文件，含 Web 界面）
├── 启动助手.bat             # Windows 启动脚本
├── Cargo.toml               # Rust 项目配置
├── src/                     # Rust 源码
│   ├── main.rs              # 入口 + UAC 提权
│   ├── server.rs            # 轻量 HTTP 服务器
│   ├── api.rs               # API 路由与业务编排
│   ├── network.rs           # DoH / 延迟 / 连通性
│   ├── hosts.rs             # hosts 备份/写入/恢复
│   ├── git.rs               # Git 配置与代理
│   ├── ssh.rs               # SSH 443 / 密钥
│   ├── proxy.rs             # 代理端口扫描
│   ├── wrappers.rs          # 重试脚本生成
│   └── utils.rs             # 通用工具
├── web/                     # 控制面板前端（编译进 exe）
├── scripts/                 # 生成的重试脚本（运行时创建）
└── backups/                 # hosts 备份（运行时创建）
```

## 从源码编译

```bash
cd github-accelerator
cargo build --release
# 产物：target/release/github-accelerator.exe
```

依赖仅 `serde` + `serde_json`，首次编译需联网下载 crate。

## 常见问题

**Q: 提示"需要管理员权限"？**
A: hosts 文件位于系统目录，必须管理员权限。程序启动时会尝试自动提权；若拒绝 UAC，可右键 exe「以管理员身份运行」。

**Q: 诊断显示某域名不可达？**
A: 该域名至 GitHub 的 443 连接可能不稳定。可配置本地代理后在「Git 配置」中启用。

**Q: 修改了 hosts 后想恢复？**
A: 进入「Hosts 加速」点击**恢复备份**或**清除加速条目**。备份保存在 `backups/hosts.backup`。

**Q: SSH 测试连接失败？**
A: 确认已生成密钥并将公钥添加到 GitHub，且 `.ssh/config` 中的 `IdentityFile` 路径正确。

## 注意

- 本工具仅修改本机 hosts、Git 全局配置和 SSH 配置，所有修改均可一键恢复。
- 网络诊断依赖 `curl`（Windows 10+ 系统自带）；如系统无 curl，DoH 查询会降级使用内置兜底 IP。
