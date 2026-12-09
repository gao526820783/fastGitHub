// GitHub 加速助手 - 前端逻辑
const $ = (id) => document.getElementById(id);

const TITLES = {
    overview: ['总览', '一键加速 GitHub 访问与代码拉取推送'],
    diagnose: ['网络诊断', '检测域名连通性、延迟与 DNS 污染'],
    hosts: ['Hosts 加速', '写入最优 IP，绕过 DNS 污染'],
    git: ['Git 配置', '网络参数调优与代理设置'],
    ssh: ['SSH 设置', '443 端口配置与密钥管理'],
    proxy: ['智能代理', '只代理 GitHub 的 git 操作，自动轮换 IP 与重试'],
};

// Tab 切换
document.querySelectorAll('.nav-item').forEach(btn => {
    btn.addEventListener('click', () => {
        const tab = btn.dataset.tab;
        document.querySelectorAll('.nav-item').forEach(b => b.classList.remove('active'));
        document.querySelectorAll('.tab-content').forEach(c => c.classList.remove('active'));
        btn.classList.add('active');
        $('tab-' + tab).classList.add('active');
        $('pageTitle').textContent = TITLES[tab][0];
        $('pageDesc').textContent = TITLES[tab][1];
    });
});

// Toast 提示
let toastTimer;
function toast(msg, type = 'ok') {
    const el = $('toast');
    el.textContent = msg;
    el.className = 'toast show ' + type;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove('show'), 3500);
}

// API 请求
async function api(path, body = null) {
    try {
        const res = await fetch(path, body ? {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify(body),
        } : { method: 'GET' });
        const data = await res.json();
        return data;
    } catch (e) {
        return { ok: false, message: '请求失败: ' + e.message };
    }
}

function setLoading(btn, loading, text) {
    if (loading) {
        btn.dataset.orig = btn.innerHTML;
        btn.innerHTML = '<span class="spinner"></span>处理中...';
        btn.disabled = true;
    } else {
        btn.innerHTML = text || btn.dataset.orig || btn.innerHTML;
        btn.disabled = false;
    }
}

// 加载状态
async function loadStatus() {
    const r = await api('/api/status');
    if (!r.ok) return;
    const d = r.data;
    const badge = $('adminBadge');
    badge.textContent = d.admin ? '● 管理员权限' : '● 普通权限';
    badge.className = 'badge ' + (d.admin ? 'badge-ok' : 'badge-warn');
    $('statAdmin').textContent = d.admin ? '已获取' : '未获取';
    $('statHosts').textContent = d.hosts_entries + ' 条';
    $('statSsh').textContent = d.ssh_443 ? '已配置' : '未配置';
    $('statProxy').textContent = d.git_proxy ? '已设置' : '未设置';
}

// 一键加速
$('accelerateBtn').addEventListener('click', async () => {
    const btn = $('accelerateBtn');
    setLoading(btn, true);
    toast('正在执行一键加速，请稍候...', 'ok');
    const r = await api('/api/accelerate', {});
    setLoading(btn, false, '⚡ 一键加速');
    toast(r.message, r.ok ? 'ok' : 'err');
    loadStatus();
});

// 网络诊断
$('diagBtn').addEventListener('click', async () => {
    const btn = $('diagBtn');
    setLoading(btn, true);
    $('diagResult').innerHTML = '<div class="loading"><span class="spinner"></span>正在诊断，可能需要 10-20 秒...</div>';
    const r = await api('/api/diagnose', {});
    setLoading(btn, false, '开始诊断');
    if (!r.ok) { $('diagResult').innerHTML = ''; toast(r.message, 'err'); return; }
    const d = r.data;
    const summary = $('diagSummary');
    summary.style.display = 'flex';
    summary.innerHTML = `
        <div class="summary-chip">HTTPS 连通: <b style="color:${d.https_reachable ? 'var(--success)' : 'var(--danger)'}">${d.https_reachable ? '正常' : '异常'}</b></div>
        <div class="summary-chip">响应延迟: <b>${d.https_latency_ms} ms</b></div>
        <div class="summary-chip">DNS 污染域名: <b style="color:${d.polluted_count > 0 ? 'var(--warn)' : 'var(--success)'}">${d.polluted_count}</b></div>`;
    let html = '<table><thead><tr><th>域名</th><th>状态</th><th>最佳延迟</th><th>DNS</th><th>IP 地址</th></tr></thead><tbody>';
    for (const x of d.domains) {
        const statusTag = x.reachable
            ? '<span class="tag tag-ok">可连接</span>'
            : '<span class="tag tag-bad">不可达</span>';
        const dnsTag = x.dns_polluted
            ? '<span class="tag tag-warn">污染</span>'
            : '<span class="tag tag-ok">正常</span>';
        const latency = x.best_latency_ms !== null ? x.best_latency_ms + ' ms' : '-';
        const ips = (x.doh_ips.length ? x.doh_ips : x.system_ips).join(', ') || '-';
        html += `<tr><td class="domain-name">${x.domain}</td><td>${statusTag}</td><td class="latency">${latency}</td><td>${dnsTag}</td><td class="ip-list">${ips}</td></tr>`;
    }
    html += '</tbody></table>';
    $('diagResult').innerHTML = html;
});

// Hosts
async function loadHosts() {
    const r = await api('/api/hosts');
    if (!r.ok) return;
    const d = r.data;
    $('hostsInfo').innerHTML = `
        <div class="info-row"><span class="k">hosts 路径</span><span class="v">${d.path}</span></div>
        <div class="info-row"><span class="k">管理员权限</span><span class="v">${d.admin ? '是' : '否'}</span></div>
        <div class="info-row"><span class="k">加速条目数</span><span class="v">${d.entry_count}</span></div>
        <div class="info-row"><span class="k">加速块状态</span><span class="v">${d.has_accelerator_entries ? '已写入' : '未写入'}</span></div>
        <div class="info-row"><span class="k">备份文件</span><span class="v">${d.backup_exists ? '存在' : '无'}</span></div>`;
}
$('hostsApplyBtn').addEventListener('click', async () => {
    const btn = $('hostsApplyBtn'); setLoading(btn, true);
    const r = await api('/api/hosts/apply', {}); setLoading(btn, false, '应用加速 IP');
    toast(r.message, r.ok ? 'ok' : 'err'); loadHosts(); loadStatus();
});
$('hostsBackupBtn').addEventListener('click', async () => {
    // 调用 restore 前的备份逻辑：通过 apply 空操作触发备份不可行，改用专门接口
    const r = await api('/api/hosts/backup', {});
    toast(r.message, r.ok ? 'ok' : 'err'); loadHosts();
});
$('hostsRestoreBtn').addEventListener('click', async () => {
    const r = await api('/api/hosts/restore', {});
    toast(r.message, r.ok ? 'ok' : 'err'); loadHosts(); loadStatus();
});
$('hostsClearBtn').addEventListener('click', async () => {
    const r = await api('/api/hosts/clear', {});
    toast(r.message, r.ok ? 'ok' : 'err'); loadHosts(); loadStatus();
});

// Git
async function loadGit() {
    const r = await api('/api/git');
    if (!r.ok) return;
    $('gitConfigList').innerHTML = r.data.map(x => `
        <div class="config-item">
            <div><div class="config-key">${x.key}</div><div class="config-value">建议值: ${x.recommended}</div></div>
            <div>${x.optimized ? '<span class="tag tag-ok">已优化</span>' : `<span class="tag tag-warn">当前: ${x.value || '未设置'}</span>`}</div>
        </div>`).join('');
}
$('gitOptBtn').addEventListener('click', async () => {
    const btn = $('gitOptBtn'); setLoading(btn, true);
    const r = await api('/api/git/optimize', {}); setLoading(btn, false, '一键应用优化');
    toast(r.message, r.ok ? 'ok' : 'err'); loadGit();
});
$('setProxyBtn').addEventListener('click', async () => {
    const url = $('proxyInput').value.trim();
    if (!url) { toast('请输入代理地址', 'err'); return; }
    const r = await api('/api/git/proxy', { url });
    toast(r.message, r.ok ? 'ok' : 'err'); loadStatus();
});
$('clearProxyBtn').addEventListener('click', async () => {
    const r = await api('/api/git/proxy/clear', {});
    toast(r.message, r.ok ? 'ok' : 'err');
    $('proxyInput').value = ''; loadStatus();
});
$('genWrapBtn').addEventListener('click', async () => {
    const r = await api('/api/wrappers', {});
    toast(r.message, r.ok ? 'ok' : 'err');
});

// SSH
async function loadSsh() {
    const r = await api('/api/ssh');
    if (!r.ok) return;
    const d = r.data;
    $('sshInfo').innerHTML = `
        <div class="info-row"><span class="k">配置文件</span><span class="v">${d.config_path}</span></div>
        <div class="info-row"><span class="k">SSH 443 配置</span><span class="v">${d.has_443_config ? '已配置' : '未配置'}</span></div>
        <div class="info-row"><span class="k">SSH Key</span><span class="v">${d.key_exists ? d.key_type : '未生成'}</span></div>`;
}
$('sshSetupBtn').addEventListener('click', async () => {
    const r = await api('/api/ssh/setup', {});
    toast(r.message, r.ok ? 'ok' : 'err'); loadSsh(); loadStatus();
});
$('sshRemoveBtn').addEventListener('click', async () => {
    const r = await api('/api/ssh/remove', {});
    toast(r.message, r.ok ? 'ok' : 'err'); loadSsh(); loadStatus();
});
$('sshTestBtn').addEventListener('click', async () => {
    const btn = $('sshTestBtn'); setLoading(btn, true);
    const r = await api('/api/ssh/test', {}); setLoading(btn, false, '测试连接');
    toast(r.message, r.ok ? 'ok' : 'err');
});
$('keygenBtn').addEventListener('click', async () => {
    const email = $('emailInput').value.trim();
    if (!email) { toast('请输入邮箱地址', 'err'); return; }
    const r = await api('/api/ssh/keygen', { email });
    toast(r.message, r.ok ? 'ok' : 'err'); loadSsh();
});

// Git 智能代理
async function loadSmartProxy() {
    const r = await api('/api/gitproxy/status');
    if (!r.ok) {
        $('proxyRunningBadge').innerHTML = '<span class="tag tag-bad">未运行</span>';
        $('proxyStats').innerHTML = '';
        return;
    }
    const d = r.data;
    $('proxyRunningBadge').innerHTML = d.running
        ? '<span class="tag tag-ok">● 服务运行中</span>'
        : '<span class="tag tag-bad">已停止</span>';
    $('proxyStats').innerHTML = `
        <div class="stat-card"><div class="stat-label">监听端口</div><div class="stat-value">${d.port}</div></div>
        <div class="stat-card"><div class="stat-label">成功连接</div><div class="stat-value" style="color:var(--success)">${d.success}</div></div>
        <div class="stat-card"><div class="stat-label">失败/重试</div><div class="stat-value">${d.failed} / ${d.retries}</div></div>
        <div class="stat-card"><div class="stat-label">最近使用 IP</div><div class="stat-value" style="font-size:13px">${d.last_ip || '-'}</div></div>`;
}
$('smartProxyEnableBtn').addEventListener('click', async () => {
    const r = await api('/api/gitproxy/enable', {});
    toast(r.message, r.ok ? 'ok' : 'err'); loadStatus();
});
$('smartProxyDisableBtn').addEventListener('click', async () => {
    const r = await api('/api/gitproxy/disable', {});
    toast(r.message, r.ok ? 'ok' : 'err'); loadStatus();
});
$('proxyRefreshBtn').addEventListener('click', loadSmartProxy);

// 代理
async function loadProxies() {
    const btn = $('proxyScanBtn');
    setLoading(btn, true);
    const r = await api('/api/proxy');
    setLoading(btn, false, '重新扫描');
    if (!r.ok) return;
    const d = r.data;
    let html = '';
    for (const p of d.proxies) {
        html += `<div class="proxy-card ${p.running ? 'running' : ''}">
            <div><div class="proxy-name">${p.name}</div><div class="proxy-port">端口 ${p.port}${p.latency_ms ? ' · ' + p.latency_ms + 'ms' : ''}</div></div>
            <div>${p.running ? '<span class="tag tag-ok">运行中</span>' : '<span class="tag tag-bad">未检测</span>'}</div>
        </div>`;
    }
    $('proxyList').innerHTML = html;
    if (d.system_proxy) {
        $('proxyList').insertAdjacentHTML('afterbegin',
            `<div class="proxy-card running" style="grid-column:1/-1"><div><div class="proxy-name">系统代理</div><div class="proxy-port">${d.system_proxy}</div></div><span class="tag tag-ok">已启用</span></div>`);
    }
}
$('proxyScanBtn').addEventListener('click', loadProxies);

// 初始化
loadStatus();
loadHosts();
loadGit();
loadSsh();
loadSmartProxy();
loadProxies();
