# GitHub 加速助手

一个解决国内访问 GitHub 慢、代码拉取/推送频繁失败的**本地桌面工具**。Rust 编写，原生界面，**单一 exe**——无浏览器、无网页服务、无命令行窗口、无需 Python 或任何运行时。

## 特点

- **轻量**：egui 原生绘制，无 Chromium/WebView 内核，内存占用约 15MB，静止时几乎不占 CPU。老电脑也能流畅运行。
- **纯净**：双击 exe 直接弹出程序窗口，不弹命令行、不弹浏览器、不占端口。
- **一键**：最常用的操作（智能代理开关、一键加速、网络诊断）全部放在首页首屏。

## 界面

程序打开即是原生窗口，左侧导航 + 右侧内容。首页按使用频率排布：

| 首页（总览） | 说明 |
|------|------|
| **Git 智能代理** | ★最常用的开关，一键启用/关闭，实时显示成功连接数与最近 IP |
| **一键加速 / 网络诊断** | 两个高频动作并排，点击即执行 |
| **当前状态** | 管理员权限、hosts 条目、SSH 443、Git 代理一览 |

其余配置（Hosts、Git、SSH、代理扫描）按需进入对应标签页。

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

双击 `github-accelerator.exe`（推荐）或 `启动助手.bat`，直接弹出原生窗口。

- **不弹 UAC**：核心功能（智能代理、诊断、Git 优化）均无需管理员权限。
- 需要 hosts 加速时，右键 exe「以管理员身份运行」即可。
- 用完直接关闭窗口即可停止程序。

> 命令行可选参数：`--elevate`（请求管理员权限）、`--no-elevate`（跳过提权检测）。

### 推荐流程（最简单）

1. 打开程序，在首页点**启用 Git 智能代理**——之后命令行 `git` 和 TortoiseGit 的 GitHub 操作自动走代理，内部多 IP 轮换 + 自动重试。
2. 完事。关闭程序时会自动把 Git 恢复直连（无需手动点关闭）。

> 智能代理随 exe 运行。若希望开机即用，把 exe 快捷方式放进「启动」文件夹。
> TortoiseGit 若单独设过代理，需去 Settings → Network 清空，让它继承 Git 全局配置。

### 进阶流程

1. 首页点**网络诊断**查看哪些域名被 DNS 污染。
2. 首页点**一键加速**自动完成配置。
3. 「SSH 设置」：生成密钥并添加到 GitHub，再配置 SSH 443 并测试连接。
4. 「Git 配置」→ 生成智能重试脚本，以后用 `gpull.bat` / `gpush.bat` 代替 `git pull` / `git push`。

## 项目结构

```
github-accelerator/
├── github-accelerator.exe   # 可直接运行的程序（单文件，原生界面）
├── 启动助手.bat             # Windows 启动脚本
├── Cargo.toml
├── src/
│   ├── main.rs              # 入口（隐藏控制台 + 启动窗口）
│   ├── ui.rs                # egui 原生界面（所有页面）
│   ├── api.rs               # 业务编排（UI 直接调用）
│   ├── network.rs           # DoH / 延迟 / 连通性
│   ├── hosts.rs             # hosts 备份/写入/恢复
│   ├── git.rs               # Git 配置与代理
│   ├── gitproxy.rs          # Git 专用智能代理
│   ├── ssh.rs               # SSH 443 / 密钥
│   ├── proxy.rs             # 代理端口扫描
│   ├── wrappers.rs          # 重试脚本生成
│   └── utils.rs             # 通用工具
├── scripts/                 # 生成的重试脚本（运行时创建）
└── backups/                 # hosts 备份（运行时创建）
```

## 从源码编译

```bash
cd github-accelerator
cargo build --release
# 产物：target/release/github-accelerator.exe
```

依赖 `serde` + `serde_json` + `eframe`（egui），首次编译需联网下载 crate。界面中文使用系统自带的微软雅黑字体，无需额外打包。

## 常见问题

**Q: 界面中文显示方框？**
A: 程序会加载系统自带的微软雅黑（`C:/Windows/Fonts/msyh.ttc`），一般不会有问题。极简系统若无该字体，会回退到黑体。

**Q: 提示"需要管理员权限"？**
A: hosts 文件位于系统目录，必须管理员权限。右键 exe「以管理员身份运行」。

**Q: 关闭程序后 git 提交失败？**
A: 程序在关闭时会自动把 Git 恢复直连。若异常退出导致 Git 仍指向代理，可运行 `git config --global --unset http.proxy` 恢复。

**Q: 修改了 hosts 后想恢复？**
A: 进入「Hosts 加速」点击**恢复备份**或**清除加速条目**。备份保存在 `backups/hosts.backup`。

## 注意

- 本工具仅修改本机 hosts、Git 全局配置和 SSH 配置，所有修改均可一键恢复。
- 网络诊断依赖 `curl`（Windows 10+ 系统自带）；如系统无 curl，DoH 查询会降级使用内置兜底 IP。
