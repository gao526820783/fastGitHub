# GitHub 加速助手缺陷审查报告

- **审查日期**：2026-12-12
- **审查对象**：`d:\fastGitHub` 当前工作区源码及根目录可执行文件
- **审查方式**：全部源码静态审查、`cargo test` / `cargo check`、隔离 Git 配置实验、标记块解析实验、二进制哈希比对
- **源码快照说明**：审查期间 `src/main.rs`、`src/ui.rs` 持续被外部编辑，直至约 **2026-12-12 03:42**。下文结论以该时间附近的磁盘内容为基线；后续若继续修改，应按函数名重新定位。最终复核时 `cargo check --all-targets` 与 `cargo test --all-targets` 均已通过。
- **测试边界**：未对真实系统 `hosts`、`~/.ssh/config`、用户真实全局 Git 配置做破坏性测试；未对所有真实 GitHub 网络故障逐一复现。标注“代码路径确认”的项目表示触发链明确，但不声称已在用户当前网络中实际发生。

## 一、总体结论

在完成高优先级配置安全修复前，**不建议直接作为稳定版发布**。主要原因不是界面样式，而是配置安全和代理结果真实性：

1. hosts/SSH 标记块缺少结束标记时，会把之后的用户配置全部当作工具块删除。
2. Git 清除与恢复忽略命令失败，可能在代理仍存在时提示“已清除/已恢复”，并丢失后续恢复所需的原值。
3. 智能代理的原配置只保存在单进程内存中，重启、多实例和部分“一键加速”路径会破坏恢复链。
4. “检测到代理”和“找到最优 IP”都只验证 TCP 端口，不能证明协议、TLS 或 HTTPS 可用。
5. 项目没有任何自动化测试，现有 `cargo test` 结果为 **0 个测试**，无法防止上述回归。
6. 根目录 exe 的构建时间早于最新源码，直接运行旧 exe 不能验证或代表当前代码。

### 严重度定义

| 级别 | 含义 |
|---|---|
| **P0** | 阻断构建，或可能造成不可逆的用户配置损失，应立即处理 |
| **P1** | 核心功能失效、配置无法恢复、错误提示与真实状态不符，优先修复 |
| **P2** | 特定条件下功能异常、资源泄漏、状态竞争或明显使用缺陷 |
| **P3** | 文档、覆盖率、可维护性和低优先级体验问题 |

## 二、问题总表

| 编号 | 严重度 | 状态 | 问题 |
|---|---|---|---|
| BUG-01 | P1 | 已确认 | 根目录可执行文件与最新源码不一致 |
| BUG-02 | P0 | 实验复现 | 缺失结束标记会删除其后的全部 hosts/SSH 用户内容 |
| BUG-03 | P1 | 实验复现 | Git 清除、恢复忽略失败，且可能只完成一半写入 |
| BUG-04 | P1 | 代码路径确认 | 智能代理恢复值易丢失，退出时可能清除而非恢复原代理 |
| BUG-05 | P1 | 代码路径确认 | 多实例可互相覆盖 Git 代理并破坏恢复链 |
| BUG-06 | P1 | 代码路径确认 | 端口可连接就被当成可用代理，一键加速可能写入错误代理 |
| BUG-07 | P1 | 实验复现 | 仓库本地代理和 URL 专属代理会覆盖全局设置，工具却显示已接管 |
| BUG-08 | P1 | 代码路径确认 | 手动代理地址无校验，`http.proxy` 与 `https.proxy` 非原子写入 |
| BUG-09 | P1 | 代码路径确认 | “最优 IP”只测 TCP，可能把无法完成 TLS/HTTPS 的 IP 写入 hosts |
| BUG-10 | P1 | 代码路径确认 | 已返回 `200` 的请求无法透明换 IP，且 TCP 成功被计为代理成功 |
| BUG-11 | P1 | 代码路径确认 | SSH 仅按固定文件名选私钥并启用 `IdentitiesOnly`，可能强制使用错误密钥 |
| BUG-12 | P1 | 代码路径确认 | “立即备份”会备份带加速块的 hosts，污染唯一恢复备份 |
| BUG-13 | P2 | 代码路径确认 | DoH 缓存没有 TTL，域名缓存和失败统计可能长期陈旧 |
| BUG-14 | P2 | 代码路径确认 | 隧道没有空闲超时，半开连接可能长期占用线程 |
| BUG-15 | P2 | 代码路径确认 | 异步状态刷新存在旧响应覆盖新状态的竞争 |
| BUG-16 | P2 | 代码路径确认 | DNS 查询失败被显示为“正常”，诊断结论存在误判 |
| BUG-17 | P2 | 实验/代码确认 | PowerShell 重试函数失败后可能向调用方返回成功状态 |
| BUG-18 | P2 | 代码路径确认 | 备份和脚本固定写入 exe 目录，程序目录不可写时功能失败 |
| BUG-19 | P2 | 代码路径确认 | 本地 CONNECT 服务没有目标范围限制，可被用作通用 TCP 转发 |
| BUG-20 | P2 | 代码路径确认 | 后台配置任务进行中可直接关窗，缺少等待或取消保护 |
| BUG-21 | P3 | 已确认 | 根目录 exe 落后于源码，文档与实际行为有多处矛盾 |
| BUG-22 | P3 | 已确认 | hosts 状态统计使用子串匹配，会把非目标域名计入；加速域名覆盖不完整 |
| BUG-23 | P2 | 已确认 | 缺少自动化测试、CI 和 Clippy 检查，回归风险高 |

## 三、详细问题与修复建议

### BUG-01：根目录可执行文件与最新源码不一致

**严重度：P1（发布一致性）**  
**证据位置**：[github-accelerator.exe](file:///d:/fastGitHub/github-accelerator.exe)、[src/main.rs](file:///d:/fastGitHub/src/main.rs)、[src/ui.rs](file:///d:/fastGitHub/src/ui.rs)

根目录 [github-accelerator.exe](file:///d:/fastGitHub/github-accelerator.exe) 与 `target/release` 中 exe 的 SHA-256 相同，但两者时间均为 **2026-12-12 02:50**；`main.rs` 最后修改约为 03:37，`ui.rs` 约为 03:42。旧二进制不包含后续窗口适配、确认弹窗及其他界面修改。

审查中期，外部编辑曾使 `cargo check` 出现 7 个临时编译错误；截至最终复核，这些错误已修复，`cargo check --all-targets` 和 `cargo test --all-targets` 均通过。该中间状态不作为当前源码缺陷计入。

**影响**：直接双击根目录 exe 的用户运行的是旧逻辑；测试旧 exe 的结果也不能用于验收最新源码。若发布时只看文件是否存在，可能把未同步的二进制当成最新版本。

**建议**：

1. 发布前重新执行 `cargo build --release`，再将新产物复制到根目录并核对哈希。
2. 由打包脚本或 CI 完成构建、测试和产物同步，避免手工复制。
3. 在“关于/总览”中显示版本号之外的构建标识或提交号，便于识别新旧产物。

---

### BUG-02：缺失结束标记会删除其后的全部用户配置

**严重度：P0（配置损坏）**  
**证据位置**：[src/utils.rs:149-174](file:///d:/fastGitHub/src/utils.rs#L149-L174)  
**调用位置**：[src/hosts.rs:80-105](file:///d:/fastGitHub/src/hosts.rs#L80-L105)、[src/ssh.rs:52-80](file:///d:/fastGitHub/src/ssh.rs#L52-L80)

`strip_marked_block` 一旦遇到 BEGIN，就把 `skipping` 设为 `true`。只有遇到 END 才恢复为 `false`；如果 END 被用户删除、被同步工具截断、旧版本写入不完整或文件被外部修改，函数直到文件结尾都保持跳过状态。

已用独立输入运行原函数验证。输入结构为：

```text
127.0.0.1 localhost
# >>> GitHub Accelerator BEGIN >>>
140.82.112.3 github.com
# 用户在丢失 END 后添加的配置
10.0.0.1 internal.example
```

输出只剩：

```text
127.0.0.1 localhost
```

用户注释和 `internal.example` 均被删除。SSH 配置同理：如果 END 丢失，文件后部原有的其他 `Host` 块、密钥和代理配置都会被删除。

**影响**：一次“清除加速条目”“重新应用”或“配置 SSH 443”就可能永久丢失用户其他配置；原子重命名只能避免写入中断，不能避免这种逻辑误删。

**建议**：

1. 只有在 BEGIN 与 END **成对且顺序正确**时才删除对应区间。
2. 发现孤立 BEGIN、孤立 END、嵌套 BEGIN 或多个异常块时，默认不修改原文件并报错，让用户手动处理。
3. 修改前为 hosts 和 SSH 配置分别保留带时间戳的备份，并在界面显示备份路径。
4. 增加以下单元测试：无 END、无 BEGIN、END 在 BEGIN 前、多个块、CRLF、UTF-8/GBK 字节、用户内容位于异常块之后。

---

### BUG-03：Git 清除与恢复忽略失败，可能假成功并丢失原值

**严重度：P1**  
**证据位置**：[src/git.rs:28-40](file:///d:/fastGitHub/src/git.rs#L28-L40)、[src/git.rs:97-119](file:///d:/fastGitHub/src/git.rs#L97-L119)

`clear_proxy` 对两个 `git config --unset` 的返回码全部忽略，最后无条件返回 `Ok("已清除 Git 代理配置")`。`restore_proxy` 在原值为空时同样忽略 `unset` 失败；原值非空时也忽略 `git_set` 结果，却把 `restored` 设为 `true`。

已将 `GIT_CONFIG_GLOBAL` 指向临时文件并实测：

1. 写入两个 `http.proxy` 值；
2. 再执行普通 `git config --global http.proxy ...`，退出码为 5，提示不能覆盖多值；
3. 执行普通 `git config --global --unset http.proxy`，退出码为 5；
4. 执行 `--unset` 删除不存在的键，在该环境下也返回 5。

因此，多值、配置文件只读、Git 不可用、配置语法损坏等情况下，界面仍可能显示“已清除”或“已恢复”。

**影响**：

- 用户以为代理已关闭，实际 Git 仍指向已退出的本地端口；
- 退出时以为已恢复原代理，实际原配置未恢复；
- `PREV_PROXY` 在执行前就被 `take()`，失败后原值也从内存丢失，后续重试无法恢复。

**建议**：

1. 检查每个 Git 命令的退出码和 stderr，失败时返回 `Err`，不要消耗恢复快照。
2. 读取和恢复时保留多值结构，或明确检测多值并要求用户选择处理方式；不能直接覆盖用户全部值。
3. 对“键不存在”和“删除失败”分别处理，不能把所有非零退出都当成同一种情况。
4. 启用代理前校验当前配置是否可写；两个键的写入应尽可能先备份完整配置，并提供失败回滚。

---

### BUG-04：智能代理恢复快照会被提前丢弃或被其他操作覆盖

**严重度：P1**  
**证据位置**：[src/api.rs:9-17](file:///d:/fastGitHub/src/api.rs#L9-L17)、[src/api.rs:130-145](file:///d:/fastGitHub/src/api.rs#L130-L145)、[src/api.rs:195-238](file:///d:/fastGitHub/src/api.rs#L195-L238)、[src/api.rs:240-252](file:///d:/fastGitHub/src/api.rs#L240-L252)、[src/ui.rs:549-553](file:///d:/fastGitHub/src/ui.rs#L549-L553)

恢复原值只依赖进程内的 `PREV_PROXY: Mutex<Option<(String, String)>>`，并存在以下问题：

- `gitproxy_disable` 先 `take()` 原值，再执行恢复；恢复失败后没有把快照放回去。
- 用户手动设置或清除代理时，`git_set_proxy` / `git_clear_proxy` 在实际写入前就调用 `drop_prev_proxy()`。若写入失败，而当前仍是本工具的本地代理，退出时会因快照为空执行 `clear_proxy`，把用户原代理清掉。
- 智能代理开启期间执行“一键加速”，可能调用 `git_set_proxy` 写入检测到的外部代理，同时丢弃原代理快照。之后退出时若检测不到本地代理 URL，还不会执行恢复。
- 退出时仅在当前 `http.proxy` 包含 `127.0.0.1:17891` 时调用恢复；外部修改、多值或 URL 形式变化都可能跳过清理。

**影响**：一次失败的手动设置、一次一键加速或一次恢复失败，都可能让用户永久失去原来的 Clash/v2ray 代理地址，或留下失效的 Git 代理。

**建议**：

1. 将“本实例启用前的配置快照”持久化到应用状态文件，并记录配置范围、原值和启用实例 ID。
2. 只有确认恢复成功后才清除快照；失败必须保留并允许重试。
3. 手动修改和一键加速遇到智能代理已启用时，应明确选择“临时替换并在退出后恢复到谁”，不能直接丢弃快照。
4. 退出清理不应只做子串判断；应根据持久化状态和实际配置值综合判断。

---

### BUG-05：没有单实例控制，多个程序实例会互相破坏恢复链

**严重度：P1**  
**证据位置**：[src/main.rs:92-127](file:///d:/fastGitHub/src/main.rs#L92-L127)、[src/gitproxy.rs:71-98](file:///d:/fastGitHub/src/gitproxy.rs#L71-L98)、[src/api.rs:195-238](file:///d:/fastGitHub/src/api.rs#L195-L238)

程序没有命名互斥量、锁文件或已有窗口唤醒机制。第一个实例占用 `17891` 后，第二个实例的代理启动失败，但仍会打开 GUI。

若用户在第二个实例中点击启用：

1. `gitproxy_enable` 可能因启动错误被 UI 阻止；但退出逻辑仍可能根据 Git 中已有的本地代理调用 `gitproxy_disable`。
2. 第二个实例的 `PREV_PROXY` 为空，于是走 `clear_proxy`，而不是恢复第一个实例保存的原代理。
3. 两个实例同时执行 hosts、SSH 或 Git 配置写入时，还可能互相覆盖。

**影响**：后关闭的实例可能清掉先启动实例的代理配置；并发修改系统文件也会产生不可预期结果。

**建议**：使用 Windows 命名 Mutex 或其他可靠单实例机制；已存在实例时将其窗口置前并退出新进程。至少也要让所有实例共享带锁的持久化恢复状态，并禁止第二个实例执行系统配置操作。

---

### BUG-06：仅能建立 TCP 连接就被识别为“可用代理”

**严重度：P1**  
**证据位置**：[src/proxy.rs:30-44](file:///d:/fastGitHub/src/proxy.rs#L30-L44)、[src/proxy.rs:84-90](file:///d:/fastGitHub/src/proxy.rs#L84-L90)、[src/api.rs:244-252](file:///d:/fastGitHub/src/api.rs#L244-L252)

端口扫描只调用 `test_tcp_latency`。任意程序监听 `7890`、`10809`、`8080` 等端口，都会被标记为 `running`。`recommend_proxy` 再从这些端口中选 TCP 延迟最低者，“一键加速”直接把 Git 全局代理设置为该地址。

它没有验证：

- 是否真的是 HTTP/SOCKS5 代理；
- 协议是否与硬编码的 `http` / `socks5` 一致；
- 是否允许 CONNECT；
- 是否能通过该代理访问 GitHub；
- 是否需要认证。

**影响**：可能把 Git 指向 Web 服务、数据库、调试端口、其他应用或错误协议的端口。界面却把该步骤记为成功，导致所有 Git 网络操作失败。

**建议**：

1. 对 HTTP 代理执行最小 CONNECT 探测，对 SOCKS5 执行协议握手，并通过它请求 `https://github.com` 或至少验证目标 TLS。
2. 将“端口开放”和“代理可用”分成两个状态；自动配置只允许使用已验证的代理。
3. 一键加速在覆盖现有代理前显示候选地址和验证结果，失败时保持原配置不变。

---

### BUG-07：仓库本地或 URL 专属代理会覆盖全局设置，UI 无法识别

**严重度：P1**  
**证据位置**：[src/git.rs:28-35](file:///d:/fastGitHub/src/git.rs#L28-L35)、[src/git.rs:76-89](file:///d:/fastGitHub/src/git.rs#L76-L89)、[src/ui.rs:263-265](file:///d:/fastGitHub/src/ui.rs#L263-L265)

工具只读写 `--global`，并只用全局 `http.proxy` 判断智能代理是否开启。已用临时仓库验证：

```text
全局 http.proxy = http://global.invalid:1
仓库 local http.proxy = http://local.invalid:2
仓库内实际生效值 = http://local.invalid:2
```

因此，即使全局已指向 `127.0.0.1:17891`，设置了仓库本地代理、`http.https://github.com.proxy`、`remote.<name>.proxy` 或环境变量的仓库仍可能绕过本工具。反过来，UI 可能仅凭全局值显示“运行中”。

**影响**：用户在最需要加速的仓库中发现功能无效；退出时修改全局值也无法恢复仓库自己的配置。直接批量改所有仓库又会扩大修改范围，必须先明确产品边界。

**建议**：

1. 状态检测使用 `git config --get-urlmatch` 或在目标仓库上下文中查询生效值，并标明“全局/当前仓库/URL 专属”。
2. 启用前扫描常见覆盖来源，明确提示哪些仓库不会生效。
3. 不要在用户不知情时批量改写所有仓库；可提供“仅当前仓库”或“生成临时命令环境”的方案。
4. 报告中区分“代理进程正在监听”“Git 全局已配置”“目标仓库实际会走代理”三种状态。

---

### BUG-08：代理 URL 无校验，两个全局键可能只写成功一个

**严重度：P1**  
**证据位置**：[src/api.rs:130-137](file:///d:/fastGitHub/src/api.rs#L130-L137)、[src/git.rs:84-95](file:///d:/fastGitHub/src/git.rs#L84-L95)

手动输入仅做 `trim()`，没有校验 URL scheme、主机、端口或空白字符，也没有先尝试连接。`set_proxy` 顺序执行两次 `git config`，若第一次成功、第二次失败，会返回错误但不回滚第一次写入。

另外，Git 官方配置索引列出了 `http.proxy`，但未将 `https.proxy` 列为独立的 HTTPS 代理配置项。当前代码把二者当成等价开关，会增加多值、备份和恢复复杂度；是否保留 `https.proxy` 应依据目标 Git 版本的实际行为明确验证，而不能假定它控制所有 HTTPS 流量。

**影响**：非法 URL 也可能留下部分配置；失败后用户无法判断当前处于什么状态；额外键还可能干扰后续恢复。

**建议**：使用严格 URL 解析，仅接受 Git 支持的代理协议和合法端口；先验证再写入；写入前读取旧值，任一步失败时回滚。按 Git 官方语义和实测结果只维护必要的配置键。

---

### BUG-09：“最优 IP”只验证 TCP 443，不验证 TLS/HTTPS

**严重度：P1**  
**证据位置**：[src/network.rs:155-165](file:///d:/fastGitHub/src/network.rs#L155-L165)、[src/network.rs:192-217](file:///d:/fastGitHub/src/network.rs#L192-L217)、[src/network.rs:252-262](file:///d:/fastGitHub/src/network.rs#L252-L262)、[src/api.rs:84-95](file:///d:/fastGitHub/src/api.rs#L84-L95)

`best_entry` 对候选 IP 只做 `TcpStream::connect_timeout`，然后选择连接耗时最低者。它没有验证：

- 对端是否持有目标域名的有效证书；
- TLS 是否能完成；
- HTTP 响应是否来自 GitHub；
- 该 IP 是否正确服务于具体子域名。

`get_best_hosts_entries` 也没有使用智能代理中的 GitHub 官方网段过滤。于是 DoH 返回异常地址、CDN 调度到不合适节点、中间设备只接受 TCP 或某 IP 上其他服务监听 443 时，都可能被评为“最优”并写入 hosts。

**影响**：界面显示加速成功，但浏览器或 Git 出现证书错误、TLS 握手失败、超时或连接到错误服务；低 TCP 延迟并不等于实际 HTTPS 可用。

**建议**：

1. 对每个候选执行带正确 SNI/Host 的 TLS 握手和最小 HTTPS 请求，并校验证书链。
2. 将 TCP 延迟、TLS 握手时间和 HTTP 状态分别记录，只有 HTTPS 验证通过才可用于“最优”。
3. 对 hosts 候选同样应用响应归属/网段 sanity check，但不要把网段白名单当成身份验证替代品。
4. 保留原 hosts 备份，并在写入后做一次真实 URL 复验；失败时提示并支持自动回滚。

---

### BUG-10：已返回 `200` 后无法透明重试，成功统计也不代表 Git 可用

**严重度：P1**  
**证据位置**：[src/gitproxy.rs:160-198](file:///d:/fastGitHub/src/gitproxy.rs#L160-L198)、[src/gitproxy.rs:213-250](file:///d:/fastGitHub/src/gitproxy.rs#L213-L250)、[src/gitproxy.rs:345-404](file:///d:/fastGitHub/src/gitproxy.rs#L345-L404)

当前流程是：

1. 某个 IP 的 TCP 连接成功；
2. 立即把 `stats.success` 加一；
3. 向客户端返回 `HTTP/1.1 200 Connection established`；
4. 开始裸 TCP 隧道；
5. 等隧道结束后，才通过客户端/上游字节数猜测 TLS 是否失败。

问题在于，TLS 失败发现得太晚：`200` 已发送，代理不能再让同一个 CONNECT 请求透明换 IP。Git 必须重新发起连接，所谓“内部自动重试”对最关键的“TCP 可连但 TLS 被干扰”无效。

同时：

- `success` 实际表示“TCP 连接成功”，不是 TLS、HTTP 或 Git 成功；
- 字节阈值 `512` 可能把客户端取消、正常短连接或不同 TLS 实现误判为坏 IP；
- `u2c >= 512` 又会把返回大量错误数据的 IP 标记为好 IP；
- 这条失败路径只更新 `bad_ips`，不会像上游连接完全失败那样触发 DoH 刷新。

**影响**：用户仍会遇到首次 clone/fetch 失败；统计面板的“成功连接”虚高，坏 IP 排序依据也可能失真。

**建议**：

1. 明确区分 `tcp_connected`、`tls_bytes_observed`、`tunnel_closed` 和应用层成功，不要把 TCP 成功显示为业务成功。
2. 若要实现透明 TLS 重试，需要在返回 `200` 前完成可靠的上游验证，或采用能识别 ClientHello/重试新连接的设计；后者必须避免重复转发已加密请求造成副作用。
3. 至少让 Git 客户端自身的重试与代理重试协同，并在失败后刷新候选 IP。
4. 用故障注入测试“TCP 成功后立即断开”“返回少量字节后断开”“TLS 证书错误”“客户端主动取消”等路径。

---

### BUG-11：SSH 私钥检测可能强制使用错误密钥

**严重度：P1**  
**证据位置**：[src/ssh.rs:22-29](file:///d:/fastGitHub/src/ssh.rs#L22-L29)、[src/ssh.rs:56-88](file:///d:/fastGitHub/src/ssh.rs#L56-L88)

`detect_key` 只按固定顺序检查 `id_ed25519`、`id_rsa`、`id_ecdsa` 是否存在，并选择第一个。只要存在 `id_ed25519`，即使用户实际用于 GitHub 的是另一把密钥、硬件密钥、证书或原有 `IdentityFile`，配置块仍会加入：

```sshconfig
IdentityFile ~/.ssh/id_ed25519
IdentitiesOnly yes
```

`IdentitiesOnly yes` 会限制 SSH 只使用指定身份，可能让原本可用的 GitHub 认证失败。

**影响**：配置 SSH 443 后反而无法认证；多账号用户尤其容易受影响。

**建议**：不要根据文件存在与否自动添加 `IdentitiesOnly`。优先保留用户已有 GitHub 身份配置；如需指定密钥，应列出候选及公钥指纹让用户选择，并允许“不指定 IdentityFile”。

---

### BUG-12：“立即备份”会覆盖干净备份，恢复后可能重新带回加速块

**严重度：P1**  
**证据位置**：[src/hosts.rs:56-64](file:///d:/fastGitHub/src/hosts.rs#L56-L64)、[src/hosts.rs:93-103](file:///d:/fastGitHub/src/hosts.rs#L93-L103)

自动应用前的备份会调用 `strip_block`，剔除本工具的加速块；但“立即备份”直接把当前 hosts 原样写入 `backups/hosts.backup`。

如果当前已经应用加速，用户点击“立即备份”，干净备份就会被包含加速块的版本覆盖。之后“恢复备份”又原样写回，不会剔除标记块。

**影响**：

- “恢复原始 hosts”可能恢复的是上次加速后的状态；
- 恢复后工具仍显示存在加速块；
- 用户可能误以为已经回到修改前状态；
- 只有一个固定备份槽，多次操作后无法追溯更早版本。

**建议**：所有用于“恢复原始状态”的备份都应剔除本工具标记块，或明确区分“当前状态快照”和“原始基线”。自动备份与手动备份使用不同文件名；恢复前展示备份时间、大小和是否含工具块，恢复后重新校验。

---

### BUG-13：DoH 缓存没有 TTL，失败域名也不会得到及时更新

**严重度：P2**  
**证据位置**：[src/gitproxy.rs:54-55](file:///d:/fastGitHub/src/gitproxy.rs#L54-L55)、[src/gitproxy.rs:275-321](file:///d:/fastGitHub/src/gitproxy.rs#L275-L321)

`last_refresh` 只限制刷新频率，不是缓存过期时间。成功查询到的 IP 会一直保留，直到进程重启或连接完全失败触发刷新；没有按 DNS TTL 或固定有效期淘汰。

`refresh_cache` 只把本次非空结果加入 `cache`，不会移除已失效域名的旧值；`bad_ips` 也没有衰减机制，只有该 IP 后续收到足够上游字节才会移除。

**影响**：GitHub 调整地址、网络切换、Wi-Fi/代理环境变化后，工具仍长期优先使用旧 IP；坏 IP 可能在很长时间内被降序排列。

**建议**：为每个域名保存查询时间和 TTL，网络切换或代理环境变化时主动失效；失败计数按时间衰减，并在成功完成可信验证后清除。

---

### BUG-14：隧道没有空闲超时和连接数限制

**严重度：P2**  
**证据位置**：[src/gitproxy.rs:106-141](file:///d:/fastGitHub/src/gitproxy.rs#L106-L141)、[src/gitproxy.rs:345-404](file:///d:/fastGitHub/src/gitproxy.rs#L345-L404)

只有读取 CONNECT 请求头的 10 秒超时，进入隧道前就调用 `set_read_timeout(None)`。之后没有 TCP keepalive、读写空闲超时、总连接时长或最大并发连接数限制，每个连接还会创建两个转发线程及外部接入线程。

**影响**：半开连接、停滞的 Git 进程或本地异常客户端可长期占用线程和套接字；大量本地连接会造成资源增长。

**建议**：启用 TCP keepalive 和合理的空闲超时，限制请求头大小、并发连接数及单连接生命周期；退出时主动关闭监听和现有隧道。

---

### BUG-15：异步状态刷新存在旧快照覆盖新快照的竞争

**严重度：P2**  
**证据位置**：[src/ui.rs:250-257](file:///d:/fastGitHub/src/ui.rs#L250-L257)、[src/ui.rs:288-312](file:///d:/fastGitHub/src/ui.rs#L288-L312)

每次任务完成都可能调用 `refresh_async`，“重新扫描”也能独立启动刷新。所有刷新线程共用一个 channel，但没有请求序号或版本号。

较慢的旧快照如果在较新的快照之后返回，就会直接执行 `self.info = *info`，覆盖新状态。`busy` 只能阻止业务任务并发，不能阻止多个 `Info` 查询并发。

**影响**：界面可能短暂或持续显示旧代理值、旧 hosts 条目数、旧 SSH 状态，直到下一次刷新；据此做出的判断和提示可能错误。

**建议**：为刷新添加单调递增 request ID，只接受最新一代快照；或保证同一时刻最多一个状态刷新，并在每次业务变更后使旧请求失效。

---

### BUG-16：DNS 解析失败被显示为“正常”

**严重度：P2**  
**证据位置**：[src/network.rs:109-153](file:///d:/fastGitHub/src/network.rs#L109-L153)、[src/ui.rs:1283-1299](file:///d:/fastGitHub/src/ui.rs#L1283-L1299)

`dns_polluted` 在 `system_ips.is_empty()` 时固定为 `false`。UI 又把所有 `dns_polluted == false` 的情况显示为“正常”，没有区分：

- 系统 DNS 正常；
- 系统 DNS 查询失败；
- 没有 A 记录；
- DoH 也失败，无法比较；
- 候选 IP 全部不可达。

**影响**：DNS 服务器故障、网络断开或域名解析失败时，诊断仍可能显示绿色“正常”，误导排查方向。

**建议**：将 DNS 状态建模为“正常 / 疑似污染 / 查询失败 / 数据不足”，而不是单个布尔值；系统 DNS、DoH、TCP、TLS 和 HTTPS 分别展示结果。

---

### BUG-17：PowerShell 重试函数失败后可能返回成功状态

**严重度：P2**  
**证据位置**：[src/wrappers.rs:57-81](file:///d:/fastGitHub/src/wrappers.rs#L57-L81)

`gpull` / `gpush` 在所有重试失败后只输出错误信息，没有 `return` 非零退出码、`exit 1` 或抛出异常。PowerShell 的 `$?` 反映最后一条命令是否成功；最后一条 `Write-Host` 成功时，调用方可能看到 `True`。

已用本机 PowerShell 验证：原生命令失败后执行 `Write-Host`，`$?` 可以变为 `True`。

**影响**：CI、脚本串联或用户根据 `$?` 判断结果时，可能把失败的 pull/push 当成成功。

**建议**：保留并返回最后一次 `$LASTEXITCODE`，例如在结束前 `exit $code`（若不希望退出当前会话，则 `return $code` 并明确调用约定），同时提供只对网络错误重试的分类逻辑。BAT 脚本也应保留更具体的原始退出码，而不是统一变成 1。

---

### BUG-18：备份和脚本固定写入 exe 所在目录，权限不足时必然失败

**严重度：P2**  
**证据位置**：[src/utils.rs:83-88](file:///d:/fastGitHub/src/utils.rs#L83-L88)、[src/hosts.rs:24-26](file:///d:/fastGitHub/src/hosts.rs#L24-L26)、[src/wrappers.rs:83-89](file:///d:/fastGitHub/src/wrappers.rs#L83-L89)

`get_app_dir()` 始终取当前 exe 的目录，备份写到其 `backups` 子目录，脚本写到 `scripts` 子目录。若程序放在 `C:\Program Files`、受管企业目录、只读共享目录或某些下载目录，普通用户甚至管理员都可能无法创建文件。

hosts 自动备份发生在修改系统 hosts 之前，因此备份目录不可写会直接阻止加速；脚本生成也会失败。

**影响**：功能是否可用取决于 exe 的存放位置，不符合“单 exe 随处运行”的预期。

**建议**：将备份、日志、生成脚本和持久化状态迁移到 `%LOCALAPPDATA%\GitHubAccelerator` 或用户选择的目录；如果继续支持便携模式，应先检测 exe 目录可写性并明确提示，而不是在操作中途失败。

---

### BUG-19：CONNECT 服务可转发任意主机和端口，与“只服务 GitHub”宣传不符

**严重度：P2（安全边界）**  
**证据位置**：[src/gitproxy.rs:130-158](file:///d:/fastGitHub/src/gitproxy.rs#L130-L158)、[src/gitproxy.rs:202-211](file:///d:/fastGitHub/src/gitproxy.rs#L202-L211)

除 GitHub 域名外，代理并未拒绝请求，而是通过系统 DNS 直连任意目标；端口也直接取自 CONNECT 请求，没有限制为 443。任何能连接 `127.0.0.1:17891` 的本地进程都可以把它当作通用 TCP 转发器，访问其他网站、内网服务或非标准端口。

**影响**：

- 与 README 中“只服务 GitHub 的 git 操作”不一致；
- 可能绕过某些基于进程的网络访问控制；
- 扩大本地恶意程序可利用的网络面。

由于监听地址限定为回环地址，本项不直接等同于远程未授权访问漏洞。

**建议**：明确产品定位。如果坚持“GitHub 专用”，应校验目标域名和端口，非 GitHub 请求直接拒绝；如果需要代理所有 Git 远程仓库，应更新文档，并增加本地访问控制、目标端口限制和审计日志。

---

### BUG-20：后台配置任务进行中可直接关窗，缺少等待或取消保护

**严重度：P2**  
**证据位置**：[src/ui.rs:549-553](file:///d:/fastGitHub/src/ui.rs#L549-L553)、[src/ui.rs:788-809](file:///d:/fastGitHub/src/ui.rs#L788-L809)、[src/ui.rs:884-896](file:///d:/fastGitHub/src/ui.rs#L884-L896)

最新代码已经为 hosts 恢复/清除和 SSH 移除接入确认弹窗，因此“危险按钮完全没有确认”不再列为缺陷。

但后台任务执行期间仍允许直接关闭窗口；`on_exit` 只尝试恢复 Git 代理，不等待正在进行的 hosts、SSH 或其他 Git 任务，也不向用户提示操作尚未完成。

**影响**：用户可能以为操作已完成而退出程序；进程在配置写入或 Git 命令执行期间结束，可能留下临时文件、Git 锁文件或只完成部分步骤，且本次结果无法反馈。

**建议**：检测 `busy` 和未完成任务，在关闭窗口时提示“操作仍在进行”，提供等待完成、取消和强制退出选项；退出前完成必要的代理恢复与清理，并确保强制终止后的临时文件可被下次启动识别和处理。

---

### BUG-21：文档与实际行为存在多处不一致

**严重度：P3**  
**证据位置**：[README.md:7-9](file:///d:/fastGitHub/README.md#L7-L9)、[README.md:49-55](file:///d:/fastGitHub/README.md#L49-L55)、[README.md:103-114](file:///d:/fastGitHub/README.md#L103-L114)

主要不一致如下：

1. README 称“不占端口”，但程序固定监听 `127.0.0.1:17891`。
2. README 称“关闭程序时会自动把 Git 恢复直连”，实际是尝试恢复启用前的代理；若用户原本有代理，应恢复原代理而不是简单直连，且异常退出、恢复失败、多实例等情况无法保证。
3. FAQ 建议异常后执行 `git config --global --unset http.proxy`。该命令在多值情况下会失败，也不会处理 `https.proxy`，更不能恢复用户原来的代理值。
4. “所有修改均可一键恢复”不准确：Git 参数优化会直接覆盖四项配置并删除 `core.compression`、`gitconfig.retry`，没有原值备份和恢复入口；一键代理检测也可能覆盖当前代理。
5. “只服务 GitHub”与 BUG-19 的任意目标直连实现不一致。
6. “自动选取延迟最低的 IP”未说明仅测量 TCP 延迟，不等于 HTTPS 最优。
7. 根目录 exe 与最新源码不一致，README 的源码构建说明也没有提醒发布前同步二进制。

**建议**：将上述表述改成可验证的准确描述；补充异常退出后的手动恢复步骤、原代理备份位置、支持的 Git 配置作用域和已知限制。

---

### BUG-22：hosts 状态统计不准确，加速域名清单覆盖有限

**严重度：P3**  
**证据位置**：[src/utils.rs:176-196](file:///d:/fastGitHub/src/utils.rs#L176-L196)、[src/hosts.rs:28-53](file:///d:/fastGitHub/src/hosts.rs#L28-L53)、[src/network.rs:167-170](file:///d:/fastGitHub/src/network.rs#L167-L170)

`entry_count` 使用整行 `contains(domain)`，没有解析 hosts 的 IP/主机名字段，也没有要求主机名相等或是其子域。例如 `notgithub.com`、`github.com.example` 或行尾注释中的 `github.com` 都可能被计入。

另一方面，`GITHUB_DOMAINS` 只有 8 个域名，缺少 `api.github.com` 等常见 GitHub 服务域名；完整诊断还只取前 5 个。结果是“Hosts 条目数”可能虚高，而用户期望的 API、下载或资源域名又可能没有覆盖。

**建议**：按 hosts 语法解析主机字段并精确匹配；将“工具写入条数”“用户已有的 GitHub 相关条数”“外部误匹配”分开统计。根据实际 GitHub 服务清单和产品目标补齐域名，并明确诊断覆盖范围。

---

### BUG-23：没有自动化测试、CI 或强制静态检查

**严重度：P2（工程质量）**  
**证据位置**：项目中不存在 `tests/`、`.github/workflows/`；[Cargo.toml](file:///d:/fastGitHub/Cargo.toml) 未配置测试或 lint 门槛。

实际结果：

- `cargo test --all-targets` 可以完成编译时显示 **running 0 tests**；
- `cargo clippy` 无法运行，因为当前工具链未安装 `clippy` 组件；
- 最终 `cargo check` 已通过，但没有测试或静态检查门槛防止回归；
- 没有 CI 对 Windows 发布构建、格式、测试和 exe 一致性进行校验。

**影响**：标记块删除、Git 多值、代理恢复、CRLF、URL 解析等容易回归的逻辑没有防回归保护。

**建议**：优先为纯函数和可注入的命令执行层补测试，再加入 Windows CI：`cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test`、`cargo build --release`。涉及真实系统状态的测试必须使用临时目录和临时 `HOME` / `GIT_CONFIG_GLOBAL`，不得触碰开发机真实配置。

## 四、已执行的验证记录

### 1. 构建与测试

- `cargo test --all-targets`：最终复核通过，**0 个测试**。
- `cargo check --all-targets`：审查中期曾因外部未完成编辑出现 7 个错误；约 03:44 最终复核已通过。
- `cargo clippy --all-targets -- -D warnings`：未执行到 lint 阶段，当前 stable 工具链缺少 Clippy。
- `git diff --check`：未报告空白错误；仅有 LF/CRLF 转换提示。

### 2. Git 多值行为隔离实验

通过 `GIT_CONFIG_GLOBAL` 指向 `%TEMP%` 下的独立配置，未修改真实用户配置。实测普通写入和普通 `--unset` 在多个 `http.proxy` 值时均返回 5，证明 BUG-03 的失败路径真实存在。补充实验中，删除不存在的键也返回 5，而删除单个存在的键返回 0，因此实现还需区分“本来就没有”与“删除失败”，不能把前者误判为故障。

### 3. 仓库本地代理覆盖实验

在临时 Git 仓库中分别设置全局与 local `http.proxy`，`git config --get http.proxy` 返回 local 值，证明仅检查全局配置不能代表仓库实际生效值。

### 4. 标记块解析实验

将原 `strip_marked_block` 编译到独立临时探针，输入“有 BEGIN、无 END、END 后存在用户内容”的 hosts 样本，确认 END 后用户内容被全部删除。探针和临时产物位于被 Git 忽略的 `target` 临时审查目录，审查后清理。

### 5. 发布物一致性

根目录 exe 与 `target/release/github-accelerator.exe` 的 SHA-256 一致，但构建时间早于最新 `main.rs` / `ui.rs` 修改，因此不能把当前根目录 exe 视为最新源码的验证产物。

## 五、建议修复顺序

### 第一阶段：先阻止不可逆损失

1. 修复 BUG-02，异常标记块一律不写、不删并报错。
2. 为 hosts、SSH、Git 配置增加修改前备份与失败回滚。
3. 修复 BUG-03/04，确保恢复失败不丢快照、不假成功。
4. 重新构建并同步根目录 exe，确保验收的是最新源码（BUG-01）。

### 第二阶段：恢复核心功能可信度

1. 加入单实例与共享状态保护（BUG-05）。
2. 代理和 IP 必须经过协议/TLS/HTTPS 验证（BUG-06/09）。
3. 明确并检测仓库级、URL 级和环境变量覆盖（BUG-07）。
4. 修正 SSH 私钥选择和一键加速覆盖逻辑（BUG-08/11）。
5. 将统计口径从“TCP 成功”改为分层状态，并重新设计 TLS 失败后的重试预期（BUG-10）。

### 第三阶段：完善边界与工程保障

1. 修复缓存 TTL、隧道超时、UI 刷新竞争和 DNS 状态分类。
2. 修复脚本退出码、可写目录、危险操作确认。
3. 更新文档，补充异常恢复说明。
4. 为 BUG-02、03、07、12、16、17 建立自动化回归测试和 Windows CI。

## 六、建议优先补充的测试用例

| 模块 | 必测场景 |
|---|---|
| hosts/SSH 标记块 | 无 END、无 BEGIN、END 早于 BEGIN、多块、CRLF、非 UTF-8 字节、只读文件、写入失败 |
| Git 配置 | 不存在键、单值、多值、只读配置、Git 不存在、第一步成功第二步失败、原值为空/非空 |
| 代理恢复 | 启用→关闭、启用→手动修改失败、启用→一键加速、恢复失败后重试、两个实例、异常退出后重启 |
| 代理探测 | 端口关闭、HTTP 服务但非代理、SOCKS 端口误标 HTTP、需要认证、CONNECT 失败、GitHub TLS 失败 |
| IP 选择 | TCP 成功但 TLS 失败、证书域名不匹配、HTTP 502、DoH 超时、空答案、IPv4/IPv6 混合 |
| 仓库作用域 | local 覆盖 global、`http.https://github.com.proxy`、`remote.<name>.proxy`、环境变量代理 |
| UI 状态 | 新旧 Info 响应乱序、任务失败、工作线程 panic、任务中退出、重复点击、多实例 |
| 重试脚本 | pull/push 成功、认证失败、冲突、网络错误、第五次仍失败时的退出码和 `$?` |
