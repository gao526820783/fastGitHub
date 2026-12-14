# GitHub 加速助手

一个解决国内访问 GitHub 慢、代码拉取/推送频繁失败的**本地桌面工具**。Rust 编写，原生界面，**单一 exe**——无浏览器、无网页服务、无命令行窗口、无需 Python 或任何运行时。

## 特点

- **轻量**：egui 原生绘制，无 Chromium/WebView 内核，内存占用约 15MB，静止时几乎不占 CPU。老电脑也能流畅运行。
- **纯净**：双击 exe 直接弹出程序窗口，不弹命令行、不弹浏览器；本地代理只监听 `127.0.0.1:17891`，局域网内其他主机连不上。
- **一键**：最常用的操作（一键开启 / 一键关闭、网络诊断）全部放在首页首屏。

## 界面

程序打开是一个无边框迷你浮窗，只放核心开关；点右上角展开后，顶部标签切换到诊断、Hosts、Git、SSH 页面。首页按使用频率排布：

| 首页（总览） | 说明 |
|------|------|
| **Git 智能代理** | ★最常用的开关，一键启用/关闭，下方显示端口、成功/失败/重试次数 |
| **一键开启 / 一键关闭 / 网络诊断** | 三个高频动作并排，点击即执行 |
| **浏览器加速 / 浏览器 MITM** | 两个浏览器相关开关，按需启用 |
| **残留提示** | 启动自检发现上次没清理干净的配置时出现，可一键清理 |

其余配置（Hosts、Git、SSH、代理扫描）按需进入对应标签页。

## 功能

| 模块 | 说明 |
|------|------|
| **网络诊断** | 通过 DoH 查询真实 IP，检测 DNS 污染、TCP 443 延迟、HTTPS 连通性 |
| **Hosts 加速** | 自动选取各 GitHub 域名延迟最低的 IP 写入 hosts，修改前自动备份，可一键恢复/清除 |
| **Git 配置优化** | 优化低速度限制、HTTP 版本等参数，解决大仓库推送中断 |
| **Git 智能代理** | ★核心功能：仅对 `https://github.com/` 的 Git 远程生效，内部多 IP 轮换 + 自动重试。无需管理员权限、不改 hosts、不影响其他仓库。含**无 SNI 模式**，可突破基于 SNI 的阻断（见下方专节） |
| **浏览器加速** | 通过系统 PAC 让浏览器访问 GitHub 系域名时也走同一个本地智能代理；其他网站保持你原有的代理或直连。支持 Chrome / Edge 等跟随系统代理的浏览器 |
| **Git 全局代理** | 一键设置/清除对所有 HTTP(S) Git 远程生效的代理（支持 Clash、v2ray 等；地址需带协议，如 `http://127.0.0.1:7890`、`socks5://127.0.0.1:1080`） |
| **SSH 443** | 将 GitHub SSH 连接切换至 443 端口，绕过 22 端口封锁；支持生成密钥与连接测试 |
| **代理检测** | 自动扫描本机常见代理端口并识别系统代理 |
| **智能重试脚本** | 生成带自动重试 5 次的 `gpull.bat` / `gpush.bat` / `git-retry.ps1` |
| **一键开启 / 一键关闭** | 一键开启依次启用 Git 智能代理 → 浏览器加速 → 浏览器 MITM；一键关闭按相反顺序还原。已开启的项会跳过 |

## 使用方法

### 启动

双击 `github-accelerator.exe`（推荐）或 `启动助手.bat`，直接弹出原生窗口。

- **不弹 UAC**：核心功能（智能代理、诊断、Git 优化）均无需管理员权限。
- 需要 hosts 加速时，右键 exe「以管理员身份运行」即可。
- 用完直接关闭窗口即可停止程序。

> 命令行可选参数：`--elevate`（请求管理员权限）、`--no-elevate`（跳过提权检测）。

### 推荐流程（最简单）

1. 打开程序，在首页点**启用 Git 智能代理**——之后命令行 `git` 和 TortoiseGit 的 `https://github.com/` 远程会走本地代理，其他仓库和原有全局代理不受影响。
2. 想让浏览器也加速，再点**启用浏览器加速**。程序会在系统里设置一个 PAC 脚本（按域名分流），浏览器访问 GitHub、githubusercontent、githubassets 时自动走本地代理，其他网站照旧。Chrome / Edge 通常无需重启浏览器即生效。
3. 完事。关闭程序时会自动恢复启用前的 GitHub 专属代理值和系统 PAC 设置；若原本没有这些值，则移除本工具写入的配置。
4. 若系统原本设置了其他自动代理脚本（PAC），浏览器加速会拒绝启用以免覆盖，需先在系统代理设置里清除后再点启用。

> 智能代理随 exe 运行。若希望开机即用，把 exe 快捷方式放进「启动」文件夹。
> TortoiseGit 若单独设过代理，需去 Settings → Network 检查；其独立代理可能覆盖 Git 配置。

### 进阶流程

1. 首页点**网络诊断**查看哪些域名被 DNS 污染、哪些域名解析失败。
2. 「Hosts 加速」→ 应用加速 IP：写入前会停用同名旧记录，写入后用真实 URL 复验，失败自动回滚。
3. 「SSH 设置」：生成密钥并添加到 GitHub，再配置 SSH 443 并测试连接。
4. 「Git 配置」→ 生成智能重试脚本，以后用 `gpull.bat` / `gpush.bat` 代替 `git pull` / `git push`。

### 无 SNI 模式（突破 SNI 阻断）

普通代理虽然会换 IP，但 Git 发出的 TLS 握手里带着明文的 `github.com`（SNI），基于 SNI 的阻断仍能认出来并掐断。本工具在 17891 端口同时支持一条**无 SNI 通道**：客户端用普通 HTTP 把完整 URL 交给代理，代理侧用 DoH 得到的官方 IP 建一条不带 SNI 的 TLS 连接，再把真实域名放进加密后的 `Host` 头。DPI 既看不到 SNI 也看不到 Host，握手照常完成。

已实测：网页、raw 文件、API、`git clone`、`git push` 全部可通。

用法（在需要访问的仓库里执行一次，或写进全局 git config）：

```bash
# 让 https://github.com/ 的请求改写成本地代理的 URL 重写格式
git config --global url."http://127.0.0.1:17891/https://github.com/".insteadOf "https://github.com/"

# 之后正常 clone / pull / push 即可，remote 地址不用改
git clone https://github.com/owner/repo.git
```

**push 需要额外带认证头**：`insteadOf` 把 URL 改成了 `http://`,Git 凭据助手只认 `https://github.com`,不会自动提供 token（会报 `Invalid username or token`）。用 `http.extraHeader` 显式带上 Basic 认证：

```bash
# 把 USERNAME:PAT 转成 Base64（PAT 在 GitHub 设置 → Developer settings 生成）
echo -n "YOUR_USERNAME:YOUR_PAT" | base64
# 得到一串字符，填进下面
git -c http.extraHeader="Authorization: Basic <上面那串>" push
```

或者给仓库/全局持久配置，之后 push 不用每次带：
```bash
git config --global http.http://127.0.0.1:17891/https://github.com/.extraHeader "Authorization: Basic <base64>"
```

限制与注意：

- 只对 GitHub 系域名（`github.com`、`*.githubusercontent.com` 等）生效，其他域名返回 403，不会被当成开放代理滥用。
- 本地代理只接受 GitHub 系域名的 443 端口 CONNECT，其他目标一律拒绝。
- 需要程序保持运行（代理随 exe 生命周期）。关闭程序后记得移除 `insteadOf` 配置，否则 Git 会指向死端口：
  ```bash
  git config --global --unset url."http://127.0.0.1:17891/https://github.com/".insteadOf
  ```
- 无 SNI 模式跳过证书校验（连的是 DoH 验证过的官方 IP，且用 IP 作 ServerName 本就无主机名可校验）。TLS 加密本身仍然有效。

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
│   ├── network.rs           # DoH / 延迟 / 连通性 / 官方网段
│   ├── hosts.rs             # hosts 备份/写入/恢复
│   ├── git.rs               # Git 配置与代理
│   ├── gitproxy.rs          # Git / 浏览器共用的本地智能代理（含 PAC 端点）
│   ├── browser.rs           # 浏览器加速：PAC 生成、系统设置与恢复
│   ├── mitm.rs              # 浏览器 MITM：根证书 + hosts + nginx
│   ├── ssh.rs               # SSH 443 / 密钥
│   ├── proxy.rs             # 代理端口扫描
│   ├── wrappers.rs          # 重试脚本生成
│   └── utils.rs             # 通用工具
└── nginx/                   # MITM 用的 nginx 运行时与证书
```

运行时生成的文件（恢复快照、hosts 备份、重试脚本、提权脚本）统一放在状态目录
`%LOCALAPPDATA%\GitHubAcceleratorState`，与安装目录分开，卸载时按清理结果决定是否删除。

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
A: 正常关闭时会恢复启用前的代理值。若异常退出导致 GitHub 专属配置仍指向 `127.0.0.1:17891`，重新打开程序并点击“关闭代理并恢复原配置”即可；也可检查 `git config --global --get-all http.https://github.com.proxy`，确认只有本工具写入的值后再用 `git config --global --unset http.https://github.com.proxy` 移除。不要在存在多个值时直接删除全部配置。

**Q: 修改了 hosts 后想恢复？**
A: 进入「Hosts 加速」点击**恢复备份**或**清除加速条目**。备份保存在 `%LOCALAPPDATA%\GitHubAcceleratorState\backups\hosts.backup`，备份内容不含本工具写入的任何记录（加速块、MITM 块、被停用的同名行）。

**Q: 浏览器加速会影响我访问其他网站吗？**
A: 不会。PAC 只对 GitHub 系域名返回本地代理，其他域名沿用你原有的系统代理（如 Clash）或直连。若你有旧系统代理设置，本工具不会改动它，PAC 里对非 GitHub 域名会继续使用它。

**Q: 浏览器加速需要管理员权限吗？**
A: 不需要。只修改当前用户的 Internet Settings（HKCU）。若你的浏览器被组策略强制指定了代理，PAC 不会生效，需联系管理员。

**Q: 关闭程序后浏览器上不了网？**
A: 正常情况下退出会自动恢复原 PAC 设置。若异常退出导致系统仍指向 `127.0.0.1:17891`，重新打开程序点一次「关闭浏览器加速」，或到 Windows 设置 → 网络和 Internet → 代理 → 自动代理设置里清除脚本地址。PAC 本身写了 `DIRECT` 回落，多数浏览器在代理连不上时会自动直连。

## 注意

- 本工具会修改本机 hosts、Git 全局配置（含 GitHub URL 专属代理）和 SSH 配置；代理恢复快照保存在 `%LOCALAPPDATA%\GitHubAcceleratorState`。Git 参数优化会删除 `core.compression` / `gitconfig.retry`，删除前会备份原值，可在「Git 网络参数」里一键恢复。
- 关闭程序时会自动还原 Git 代理、系统 PAC 与浏览器 MITM；异常退出留下的残留会在下次启动时提示，可一键清理。
- 「浏览器 MITM」会在本机生成并安装一张本地根证书（私钥只留在本机，不随安装包分发），nginx 只监听 `127.0.0.1:443`。MITM 的上游连接不校验证书（按 IP 直连且不发 SNI，没有主机名可校验），安全性依赖上游 IP 列表可信。
- 网络诊断依赖 `curl`（Windows 10+ 系统自带）；如系统无 curl，DoH 查询会降级使用内置兜底 IP。
