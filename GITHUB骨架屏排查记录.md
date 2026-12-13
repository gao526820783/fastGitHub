# GitHub 仓库页骨架屏问题排查复盘

- **排查时间**：2026-12-12 20:04 — 2026-12-13
- **排查对象**：nginx 无 SNI 反向代理（`nginx/conf/nosni.conf`，监听 17894）
- **复现页面**：`http://127.0.0.1:17894/https://github.com/nextlevelbuilder/ui-ux-pro-max-skill`
- **问题现象**：页面右侧 Releases / Packages / Contributors 和文件列表提交信息一直是灰色骨架条（初始 HTML 有 **166 个 Skeleton**），真实数据始终不渲染
- **最终状态**：**已彻底解决——放弃 URL 改写方案，改用 MITM（本地根 CA + hosts + 443 终止 TLS），全程零 URL 改写**。浏览器实测 `skeletonTotal: 0`。详见第九节

---

## 摘要：一句话结论

**骨架屏不是网络问题，是代理的 `sub_filter` 把 SSR 内嵌 JSON 里的 URL 改成了相对路径，React 组件读这些值做 `new URL()` / fetch 时失败，hydration 中断，页面永远停在骨架屏。**

排查绕了三个圈才收敛：

1. **网络层**（504、CSP、重定向、upstream 故障转移）——确实有真问题，全部修了，但骨架屏纹丝不动；
2. **React 渲染层**（`githubDomain` 被改坏）——方向对了，但只修了一半；
3. **对比诊断**（代理页 vs 直连上游页）——才锁定真正根因：embeddedData JSON 里的图片、clone、API 地址被改写。

最省时间的判断依据（事后看应该第一步就做）：

- 初始 HTML 里数据其实**齐全**——`"releases":{"releaseCount":41}`、`commitCount:363` 都在。骨架屏不是数据缺失，是 React 没把已有数据渲染出来。
- **直连 GitHub 上游（完全绕过 nginx）**，SSR 输出同样有 166 个 Skeleton 和 Suspense fallback。骨架屏是 GitHub 服务端的原始输出，真实浏览器靠 JS 拉数据替换，与代理本身无关。

---

## 一、背景：为什么会有这个代理

本机网络对 GitHub 做基于 SNI 的阻断：TCP 443 能连、CONNECT 返回 200，但 TLS 握手阶段带明文 `github.com` 的 SNI 就被掐断。Rust 写的智能代理只能换 IP，绕不过 SNI。最终方案是 nginx 反向代理（17894），四个机制缺一不可：

| 机制 | 配置 | 作用 |
|---|---|---|
| 无 SNI 上游 | `proxy_ssl_server_name off` | nginx 连上游天然不发 SNI，等价无 SNI 实现 |
| 宽容路径 | `map $request_uri $real_path`，无前缀默认按 github.com | JS 运行时拼出的相对路径能直接走代理（比 sub_filter 更根本） |
| 清 CSP | `proxy_hide_header Content-Security-Policy` + 放宽 `add_header` | URL 改成 `/https://...` 后源变 127.0.0.1，原 CSP 会拒绝加载全部 CSS/JS |
| 缓冲放大 | `proxy_buffer_size 16k` / `proxy_buffers 8 16k` | GitHub 的 Set-Cookie 很大，默认 buffer 报 502 |

再用 `sub_filter` 把 HTML 里的绝对 URL 改成 `/https://...` 前缀，让浏览器把后续请求发回本地代理。**骨架屏问题就出在这个 `sub_filter` 上。**

---

## 二、问题现象

用户截图：仓库主页首屏（导航、Issues、Star、文件树、README）都正常，但——

- 右侧 **Releases / Packages / Contributors** 是灰色骨架条；
- 文件列表的**提交信息列**是灰色骨架条；
- 网络层日志却显示请求几乎全成功（125/127 个 200，另 2 个是正常 302）。

典型的「网络全绿、前端静默失败」。headless Chrome 复现，`--dump-dom` 抓到的 DOM 同样有 166 个 `Skeleton`。

---

## 三、排查过程

### 阶段 1：先排除网络层（有真问题，但不是骨架屏根因）

**动作与证据**：

1. 抓 `nginx/logs/nosni-access.log`，状态分布 125/127 为 200，无 4xx/5xx → 网络层基本全绿。
2. 但此前确实抓到大量 `github.githubassets.com` 的 JS/CSS **504**。追查发现是 `ip_watch.py` 守护脚本把稳定的 `.215` 节点误切到会偶发超时的节点，每 3-4 分钟 reload 一次，制造新超时。
3. 根治：废弃单 IP + 外部脚本切换，改用 **nginx upstream 组 + `proxy_next_upstream`**。实测证明变量 `proxy_pass` 可以引用 upstream 组名，组内一个 IP 超时会自动切下一个。`ip_watch.py` 停用（文件保留）。
4. 另外修过：`proxy_redirect https:// /https://` 兜底（头像 302 到根路径时浏览器直连触发 SNI 阻断）。

**结论**：这些修复让网络层真正稳定，但骨架屏一个数都没少。**说明根因不在网络。**

### 阶段 2：404 与单双斜杠（修掉一个真 bug，仍不是骨架屏根因）

**动作与证据**：

1. access log 里发现真实异步请求是 `/releases_partial`、`/contributors_list`，返回 **404**。
2. 看日志里上游收到的 path：`path=[/https:/github.com/nextlevelbuilder/...]`——**带着 `/https:/github.com/` 前缀**。正确应该是 `/nextlevelbuilder/...`。
3. 根因：**Chrome 会把 URL 里的 `//` 规范化成 `/`**，浏览器实际发的是单斜杠 `/https:/github.com/...`。而三个 `map` 正则只匹配双斜杠 `https://`，`$real_path` 匹配失败后 fallback 到 `$uri`，把带前缀的完整路径原样发给上游 → 404。
4. 修复：三个 map（`$up_ip` / `$up_host` / `$real_path`）正则全部改成 `https:/+`（一个或多个斜杠）。`contributors_list` 立刻 200。
5. `releases_partial` 上游直连也是 404——该端点 GitHub 已弃用，这个 404 是真实的，与代理无关。

**结论**：修掉了一个真实的路径 bug，但骨架屏依旧。**继续往渲染层查。**

### 阶段 3：怀疑 React 渲染中断（方向对了，只修了一半）

**关键判断**：初始 HTML 里 `"releases":{"releaseCount":41}`、`commitCount:363` 都在。数据在，却渲染不出来 → 不是数据缺失，是 **React hydration 失败**。

**动作与证据**：

1. 检查 `client-env` 运行时配置，发现 `githubDomain` 被 `sub_filter` 从 `https://github.com` 改成了 `/https://github.com`。
2. Node 实测：`new URL('/a/b', '/https://github.com')` 抛 `Invalid URL`。GitHub 前端用 `githubDomain` 做 `new URL(path, base)` 的 base，相对 base 直接抛异常，React 渲染中断。
3. 根因是我上一轮为修页脚 logo 加的规则：`sub_filter '"https://github.com"' → '"/https://github.com"'`，它同时命中了 HTML 属性和 JS 配置值。

**修复**：

- 该规则改成只匹配 HTML 属性 `href="https://github.com"`，避开 JS 配置值。
- 删掉 `sub_filter_types *`，改回默认（仅 `text/html`）。`*` 会把 JS/JSON 里的绝对 URL 全改成相对路径，破坏 `new URL()`；JS 拼出的请求走宽容模式照样能代理。

**验证**：`githubDomain` 保持绝对 URL，页脚 logo 仍正确改写，语法零警告。

**结论**：方向对了，但骨架屏还在。**说明还有别的字段被改坏。**

### 阶段 4：对比诊断锁定真正根因（决定性手段）

headless 这条路走不通：`--dump-dom` 因页面慢（主站 10-20s + JS）常返回 0 字节；`--enable-logging=stderr` 在这个 Chrome 版本不输出 console。改成**对比代理页和直连上游页**，这是本轮最有效的诊断手段。

**动作与证据**：

1. 直连上游（`curl -H "Host: github.com" --resolve`），完全绕过 nginx：SSR 输出**同样有 166 个 Skeleton 和 Suspense fallback**。→ 骨架屏是 GitHub SSR 的原始状态，与代理无关。
2. 逐字段对比代理页 vs 直连页：代理页有 **185 处 URL 被改写**，其中混着 embeddedData JSON 的数据值被改成了相对路径：
   - `ownerAvatarUrl`、`ownerAvatar`（头像地址）
   - `httpUrl`（git clone 地址）
   - `cmcApiUrl`、`api.github.com/_private/browser/errors`（API 上报地址）
3. React 组件读这些值做 `new URL()` 或 fetch，相对路径直接失败 → 停在骨架屏。

**关键洞察**：`sub_filter` 是**无上下文的纯文本替换**，无法区分 HTML 属性和 JSON 数据值。但两者在文本形态上其实可区分：

- HTML 属性：`href="https://...`（**等号 + 引号**）
- JSON 值：`"key":"https://...`（**引号 + 冒号 + 引号**）

所以用 `="` 前缀锚定所有规则即可精确区分。

---

## 四、真正根因

代理的通用 `sub_filter` 规则（`sub_filter 'https://github.com/' → '/https://github.com/'` 等 8 条）不带上下文，把 **SSR 内嵌 JSON 里的绝对 URL 数据值**也改成了相对路径。React 组件拿这些值作为 `new URL()` 的 base 或 fetch 目标时抛异常 / 请求失败，hydration 中断，页面就永远停在 SSR 输出的骨架屏状态。

网络层完全正常（这也是为什么 125/127 请求都 200），问题在前端 JS 解释数据失败——这一层 headless 抓不到 console，所以前三个圈都在外围打转。

---

## 五、修复方案

`nginx/conf/nosni.conf` 的最终关键改动：

**1. 所有 `sub_filter` 规则加 `="` 前缀，只锚定 HTML 属性：**

```nginx
# HTML 属性形如 href="https://...（等号+引号）→ 改写
# JSON 数据值形如 "key":"https://...（引号+冒号+引号）→ 不改写
sub_filter '="https://api.github.com/'              '="/https://api.github.com/';
sub_filter '="https://github.com/'                  '="/https://github.com/';
sub_filter '="https://github.githubassets.com/'     '="/https://github.githubassets.com/';
sub_filter '="https://avatars.githubusercontent.com/' '="/https://avatars.githubusercontent.com/';
sub_filter '="https://objects.githubusercontent.com/' '="/https://objects.githubusercontent.com/';
sub_filter '="https://user-images.githubusercontent.com/' '="/https://user-images.githubusercontent.com/';
sub_filter '="https://camo.githubusercontent.com/'  '="/https://camo.githubusercontent.com/';
sub_filter '="https://codeload.github.com/'         '="/https://codeload.github.com/';
```

页脚 logo 的特例用精确匹配保留：

```nginx
sub_filter 'href="https://github.com"' 'href="/https://github.com"';
```

**2. 不写 `sub_filter_types`，保持默认仅 `text/html`。** JS 文件不改写——里面绝对 URL 参与 `new URL()` 拼接，改成相对路径会抛异常。

**3. 三个 map 正则改 `https:/+`，兼容 Chrome 把 `//` 规范化成 `/` 的行为**（阶段 2 的修复）：

```nginx
map $request_uri $real_path {
    default                        $uri;
    ~^/https:/+[^/]+(?<p>/[^?]*)$  $p;
    ~^/https:/+[^/]+\?             /;
    ~^/https:/+[^/]+$              /;
}
```

**4. 上游改用 upstream 组 + `proxy_next_upstream`**，替代易误切的 `ip_watch.py` 守护脚本（阶段 1 的修复）。

---

## 六、验证

| 检查项 | 结果 |
|---|---|
| embeddedData JSON 里的 URL | 13 个全部保持绝对 URL（`https://...`） |
| `githubDomain` | 保持 `https://github.com` 绝对值 |
| HTML 属性改写 | 正常，如 `href="/https://github.com/nextlevelbuilder"` |
| nginx 语法测试 | 通过，零 warning |
| 页面状态 | 200 |
| `contributors_list` | 200（阶段 2 修复后） |
| JS 文件 | 0 处被 sub_filter 改写 |

**遗留说明（已解决）**：当时 headless Chrome 抓不到完整 DOM，无法自动验证 React 渲染后的最终 DOM，因此只做了 HTML 文本层面的验证。

后续改用 **Chrome DevTools 协议**（等网络空闲后再取 DOM 和截图）补上了这一环，并确认：**即使加了 `="` 前缀锚定，`sub_filter` 方案仍然无法彻底解决问题**——启发式规则无法穷尽所有文本形态。真正的解法是换掉整个架构，见第九节。

---

## 七、方法论与教训

1. **先确认「数据是否在初始 HTML 里」**，能快速把「网络取数失败」和「前端渲染失败」分开。这次数据明明在，却一直在网络层打转。
2. **对比诊断优于 headless**：抓「代理页 vs 直连上游页」做逐字段 diff，比 headless `--dump-dom` 可靠得多，直接暴露了 JSON 值被改写。
3. **`sub_filter` 无上下文，不能对 JS/JSON 做 URL 重写**。JS 里的域名常作为 `new URL()` 的 base，改成相对路径会抛异常。这类问题网络层全绿、前端静默失败，最隐蔽。
4. **URL 重写类代理的核心难点是区分 HTML 属性（要改）和 JSON/JS 数据值（不能改）**。纯文本替换只能靠引号上下文形态区分，规则必须锚定 `="` 或 `":"`。
5. **单 IP + 外部脚本切换是脆弱架构**，upstream 组 + `proxy_next_upstream` 才是正解。变量 `proxy_pass` 能引用 upstream 组名，这点很关键，避免了拆分 location 的大改。
6. **IP 测活不能单次判定**，Fastly 节点偶发超时很常见，守护脚本误伤比手工写死更危险。
7. **URL 重写类代理是死路，该用 MITM**。只要还依赖「把绝对 URL 改成相对路径」，区分 HTML 属性和 JSON/JS 数据值就只能靠文本形态启发式，而启发式永远穷尽不了——每修一个字段就可能漏下一个。正确做法是让浏览器看到真实的 `https://github.com`（本地根 CA + hosts + 终止 TLS），从根上消掉「改写」这个动作。代价是装一张根证书和写 hosts，换来的是零改写、零漏网。
8. **headless `--screenshot` 会产生假象**。它常在 hydration 完成前就截图，看起来像骨架屏依旧，其实是异步请求根本没发出（日志里请求数为 0 可以证明）。要验证渲染结果必须用 CDP 等网络空闲。

---

## 八、关联修复时间线（同一时期）

| 时间 | 事件 |
|---|---|
| 12-12 19:33-19:57 | CSP 放宽、camo GIF 失效改源站直连、写死 IP 失效（`20.205.243.166` → `20.247.166.64`）、新增 `ip_watch.py` 守护 |
| 12-12 20:04-20:25 | 骨架屏首次排查：头像 302 根路径直连修复、JS/CSS 504 追到守护脚本误切 IP、守护改多轮投票 |
| 12-12 深夜 | 架构升级：upstream 组替代守护脚本，根治偶发 504 |
| 12-12 深夜 | 骨架屏根因第一轮：`githubDomain` 改坏 + `sub_filter_types *` 删除 |
| 12-12 ~ 12-13 | 骨架屏最终根因：embeddedData JSON URL 被改写，全部规则加 `="` 前缀锚定 |
| 12-13 | 参照 SteamTools 改用 MITM：本地根 CA + hosts + 443 终止 TLS，零 URL 改写，骨架屏彻底解决 |
| 12-13 | MITM 集成进主程序（`src/mitm.rs` + 首页按钮），不再需要独立 bat 脚本 |

---

## 九、最终方案：改用 MITM，零 URL 改写

### 9.1 为什么 `sub_filter` 方案注定修不好

第九节之前的结论是「加 `="` 前缀锚定即可」。但这条路的根本缺陷是：**`sub_filter` 是无上下文的纯文本替换，区分 HTML 属性和 JSON 数据值只能靠引号形态这类启发式，而启发式永远无法穷尽**。

只要还依赖「把绝对 URL 改成相对路径」，就永远存在漏网的数据值被改坏、hydration 中断的风险。骨架屏只是这个架构缺陷的一个症状。

### 9.2 参照 SteamTools 的做法

拉取 `https://github.com/BeyondDimension/SteamTools`（本地 `d:\SteamTools`），重点读了这条链路：

- `HttpReverseProxyMiddleware` —— YARP `IHttpForwarder` + `HttpTransformer.Empty`，**不做任何 URL 改写**
- `TlsInvadeMiddleware` / `CertService` —— 本地根 CA，按 SNI 动态签发域名证书
- `WindowsCertificateTrust` —— 根证书装进系统受信任存储
- `ReverseProxyHttpClientHandler.ConnectCallback` —— 按 IP 直连上游，SNI 由 `TlsSniPattern` 控制
- `TunnelPassThroughMiddleware` —— 非加速域名原样透传，不 MITM

核心思路：**让浏览器全程看到真实的 `https://github.com`**，这样源站、CSP、Cookie、JSON 数据值全部天然正确，根本不需要改写。

### 9.3 实现

| 环节 | 做法 |
|---|---|
| 证书 | 本地根 CA + 通配符 SAN 服务器证书（`nginx/certs/`），根证书装进 `CurrentUser\Root`（**免管理员**） |
| hosts | GitHub 域名 → `127.0.0.1`，块写在**文件顶部**（首个匹配生效，必须抢在其它 GitHub 条目之前） |
| nginx | `nginx/conf/mitm.conf`，监听 443 终止 TLS，按 IP + **空 SNI** + 真实 Host 头连上游 |
| 改写 | **零**——无 `sub_filter`、不删 CSP、`proxy_redirect off` |

集成进主程序：`src/mitm.rs` + 首页「浏览器加速（MITM）」卡片，一个按钮完成。只有写 hosts 需要提权（单次 UAC，主程序不重启）；装证书和启停 nginx 都不需要。

### 9.4 验证结果

**浏览器渲染（Chrome DevTools 协议，等网络空闲后取 DOM + 截图）**：

```
DOM 检查: {"skeletonTotal":0,"skeletonVisible":0,
           "hasReleasesHeading":true,"hasContributorsHeading":true,
           "hasPackagesHeading":true,"bodyTextLen":42857}
```

| 位置 | 修复前 | 修复后 |
|---|---|---|
| 文件列表 commit 列 | 灰色骨架条 | 真实提交信息 + PR 号 + 时间 |
| Releases | 骨架条 | `41` 个，`v2.15.0 Latest · 4 months ago` |
| Contributors | 骨架条 | `155` 人，头像全部加载 |
| 分支/标签 | 骨架条 | `17 Branches`、`49 Tags`、`364 Commits` |

**协议层**：

| 检查项 | 结果 |
|---|---|
| 相对前缀 `/https://` | **0 处**（旧方案 206 处） |
| `githubDomain` / `ownerAvatarUrl` / `httpUrl` / `cmcApiUrl` | 全部保持绝对 URL |
| 响应体 vs 直连上游 | 逐字节一致，仅 `request-id` 等每请求 nonce 不同 |
| CSP / Set-Cookie(`domain=.github.com`) / HSTS | 原样透传 |
| Windows 证书链校验 | `SslPolicyErrors = None`（未用 `-k` / `--cacert`） |
| 带 SNI vs 不带 SNI（同一 IP） | 带 SNI 空响应；不带 SNI → `HTTP/1.1 200 OK` |
| 关闭流程 | nginx 优雅退出 → hosts 还原为原始 1274 bytes/29 行 → 根证书移除 |

### 9.5 一个反直觉的发现

日志显示 `releases_partial`、`contributors_list` 这些端点**请求数是 0**，但 Releases 和 Contributors 却渲染出了真实数据。

说明 GitHub 把这些数据**内嵌在 SSR 的 `embeddedData` JSON** 里，前端靠 hydration 直接取用，不走单独请求。MITM 不改写 JSON 数据值，所以一次请求就全拿到了。

这反过来印证了根因：旧方案改坏 JSON 数据值 → hydration 拿不到数据 → 骨架屏永远消不掉。

### 9.6 已知代价

- **git 会受影响**：hosts 生效后 git 也走 MITM，Windows Schannel 强制吊销检查可能拒绝本地签发的证书（SteamTools 源码专门处理了 `CRYPT_E_NO_REVOCATION_CHECK`）。遇到时 git 继续用 17891 智能代理，浏览器走 MITM，互不影响。
- 需要在系统里装一张本地根证书。
- 与系统 PAC 浏览器加速互斥，启用 MITM 时会自动关闭 PAC。
