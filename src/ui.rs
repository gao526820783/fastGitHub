//! 原生 GUI 界面（egui / eframe）
//! 设计系统 v2：Action-First Dashboard — 高频操作置顶，卡片化布局，统一视觉语言
//! 无浏览器内核、无 HTTP 服务，界面全部原生绘制在 exe 窗口内

use eframe::egui;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::{api, git, gitproxy, hosts, network, proxy, ssh, utils};

// ---------- 设计系统：配色（Tech / SaaS 桌面工具） ----------
fn c(hex: &str) -> egui::Color32 {
    let h = hex.trim_start_matches('#');
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0);
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0);
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0);
    egui::Color32::from_rgb(r, g, b)
}
const PRIMARY: &str = "#2563EB";
const PRIMARY_DARK: &str = "#1D4ED8";
const PRIMARY_LIGHT: &str = "#EFF6FF";
const INK: &str = "#0F172A";
const MUTED: &str = "#64748B";
const LINE: &str = "#E2E8F0";
const PANEL: &str = "#FFFFFF";
const CANVAS: &str = "#F1F5F9";
const NAV_BG: &str = "#0B1220";
const NAV_TEXT: &str = "#94A3B8";
const SUCCESS: &str = "#059669";
const DANGER: &str = "#DC2626";
const WARN: &str = "#D97706";

// ---------- 标签页 ----------
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { Home, Diagnose, Hosts, Git, Ssh, More }
impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Home => "总览", Tab::Diagnose => "网络诊断", Tab::Hosts => "Hosts 加速",
            Tab::Git => "Git 配置", Tab::Ssh => "SSH 设置", Tab::More => "更多",
        }
    }
}

#[derive(Clone)]
struct DomainRow {
    domain: String, status: String, ok: bool, latency: String,
    dns: String, polluted: bool, ips: String,
}

enum TaskResult {
    Message { ok: bool, text: String },
    Diagnose { ok: bool, text: String, https_ok: bool, https_ms: u64, polluted: usize, rows: Vec<DomainRow> },
    Accelerate { ok: bool, text: String, steps: Vec<(String, bool, String)> },
}

#[derive(Default)]
struct CachedInfo {
    admin: bool,
    hosts: Option<hosts::HostsInfo>,
    ssh: Option<ssh::SshInfo>,
    git: Vec<git::GitConfigItem>,
    proxies: Vec<proxy::ProxyServer>,
    system_proxy: Option<String>,
}

// UI 命令：闭包只发命令，函数末尾统一处理，避免嵌套闭包争夺 &mut self
enum Action {
    Nav(Tab),
    EnableProxy, DisableProxy, Accelerate, Diagnose,
    HostsApply, HostsBackup, HostsRestore, HostsClear,
    GitOpt, ProxySet(String), ProxyClear, GenWrap,
    SshSetup, SshTest, SshRemove, SshKeygen(String),
    Rescan,
}
type Actions = Rc<RefCell<Vec<Action>>>;

pub struct App {
    tab: Tab,
    tx: Sender<TaskResult>,
    rx: Receiver<TaskResult>,
    busy: bool,
    toast: Option<(bool, String, Instant)>,
    info: CachedInfo,
    diag_rows: Vec<DomainRow>,
    diag_summary: Option<(bool, u64, usize)>,
    accel_steps: Vec<(String, bool, String)>,
    proxy_url_input: String,
    email_input: String,
    we_set_proxy: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_fonts(cc.egui_ctx.clone());
        let (tx, rx) = mpsc::channel();
        let mut app = App {
            tab: Tab::Home, tx, rx, busy: false, toast: None,
            info: CachedInfo::default(), diag_rows: Vec::new(), diag_summary: None,
            accel_steps: Vec::new(), proxy_url_input: String::new(),
            email_input: String::new(), we_set_proxy: false,
        };
        app.refresh();
        app
    }

    fn refresh(&mut self) {
        self.info = CachedInfo {
            admin: utils::is_admin(),
            hosts: Some(hosts::get_info()),
            ssh: Some(ssh::get_info()),
            git: git::get_configs(),
            proxies: proxy::detect_local_proxies(),
            system_proxy: Some(proxy::get_system_proxy()),
        };
    }

    fn notify(&mut self, ok: bool, text: impl Into<String>) {
        self.toast = Some((ok, text.into(), Instant::now()));
    }

    fn proxy_on(&self) -> bool {
        git::get_proxy().0.contains("127.0.0.1:17891")
    }

    fn run<F>(&mut self, f: F)
    where F: FnOnce() -> TaskResult + Send + 'static {
        if self.busy {
            self.notify(false, "上一个操作还在进行中，请稍候");
            return;
        }
        self.busy = true;
        let tx = self.tx.clone();
        let ctx = egui_context();
        std::thread::spawn(move || {
            let result = f();
            let _ = tx.send(result);
            if let Some(c) = ctx { c.request_repaint(); }
        });
    }

    fn poll(&mut self) {
        if let Ok(result) = self.rx.try_recv() {
            self.busy = false;
            match result {
                TaskResult::Message { ok, text } => { self.notify(ok, text); self.refresh(); }
                TaskResult::Diagnose { ok, text, https_ok, https_ms, polluted, rows } => {
                    self.diag_rows = rows;
                    self.diag_summary = Some((https_ok, https_ms, polluted));
                    self.notify(ok, text);
                }
                TaskResult::Accelerate { ok, text, steps } => {
                    self.accel_steps = steps; self.notify(ok, text); self.refresh();
                }
            }
        }
    }

    fn handle_actions(&mut self, actions: &Actions) {
        let list = std::mem::take(&mut *actions.borrow_mut());
        for action in list {
            match action {
                Action::Nav(t) => self.tab = t,
                Action::EnableProxy => { self.we_set_proxy = true; self.run(|| simple(api::gitproxy_enable())); }
                Action::DisableProxy => { self.we_set_proxy = false; self.run(|| simple(api::gitproxy_disable())); }
                Action::Accelerate => self.run(|| {
                    let r = api::accelerate();
                    let steps = r.data
                        .and_then(|d| d.get("steps").cloned())
                        .and_then(|v| v.as_array().cloned())
                        .map(|arr| arr.iter().map(|s| {
                            (
                                s.get("step").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                s.get("ok").and_then(|x| x.as_bool()).unwrap_or(false),
                                s.get("detail").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                            )
                        }).collect()).unwrap_or_default();
                    TaskResult::Accelerate { ok: r.ok, text: r.message, steps }
                }),
                Action::Diagnose => { self.tab = Tab::Diagnose; self.run(diagnose_task); }
                Action::HostsApply => self.run(|| simple(api::hosts_apply())),
                Action::HostsBackup => self.run(|| simple(api::hosts_backup())),
                Action::HostsRestore => self.run(|| simple(api::hosts_restore())),
                Action::HostsClear => self.run(|| simple(api::hosts_clear())),
                Action::GitOpt => self.run(|| simple(api::git_optimize())),
                Action::ProxySet(url) => self.run(move || simple(api::git_set_proxy(&url))),
                Action::ProxyClear => { self.proxy_url_input.clear(); self.run(|| simple(api::git_clear_proxy())); }
                Action::GenWrap => self.run(|| simple(api::gen_wrappers())),
                Action::SshSetup => self.run(|| simple(api::ssh_setup())),
                Action::SshTest => self.run(|| simple(api::ssh_test())),
                Action::SshRemove => self.run(|| simple(api::ssh_remove())),
                Action::SshKeygen(email) => self.run(move || simple(api::ssh_keygen(&email))),
                Action::Rescan => self.refresh(),
            }
        }
    }
}

static CTX: Mutex<Option<egui::Context>> = Mutex::new(None);
fn egui_context() -> Option<egui::Context> { CTX.lock().ok().and_then(|g| g.clone()) }

fn configure_fonts(ctx: egui::Context) {
    *CTX.lock().unwrap() = Some(ctx.clone());
    let mut fonts = egui::FontDefinitions::default();
    // 系统自带微软雅黑作为中文 fallback，无需打包进 exe
    for path in ["C:/Windows/Fonts/msyh.ttc", "C:/Windows/Fonts/simhei.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("cjk".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().push("cjk".to_owned());
            fonts.families.entry(egui::FontFamily::Monospace).or_default().push("cjk".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.toast.as_ref().map_or(false, |t| t.2.elapsed().as_secs() >= 4) {
            self.toast = None;
        }

        let mut visuals = egui::Visuals::light();
        visuals.widgets.noninteractive.bg_fill = c(CANVAS);
        visuals.widgets.inactive.bg_fill = c(PANEL);
        visuals.widgets.hovered.bg_fill = c("#F1F5F9");
        visuals.selection.bg_fill = c(PRIMARY);
        ctx.set_visuals(visuals);

        let actions: Actions = Rc::new(RefCell::new(Vec::new()));

        // ---------- 左侧导航（加宽 + 分组 + 精致选中态） ----------
        {
            let tab = self.tab;
            let admin = self.info.admin;
            egui::SidePanel::left("nav")
                .exact_width(208.0)
                .frame(egui::Frame::new().fill(c(NAV_BG)).inner_margin(
                    egui::Margin { left: 14, right: 14, top: 22, bottom: 16, ..Default::default() }
                ))
                .show(ctx, |ui| {
                    // Logo 区
                    ui.horizontal(|ui| {
                        egui::Frame::new().fill(c(PRIMARY)).corner_radius(egui::CornerRadius::same(9))
                            .inner_margin(egui::Margin::symmetric(9, 7)).show(ui, |ui| {
                            ui.label(egui::RichText::new("GH").size(14.0).strong().color(c("#FFFFFF")));
                        });
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("GitHub 加速助手").size(13.5).strong().color(c("#FFFFFF")));
                            ui.add_space(1.0);
                            ui.label(egui::RichText::new("v1.2 · 本地工具").size(10.0).color(c("#64748B")));
                        });
                    });
                    ui.add_space(26.0);

                    // 分组：工作台
                    ui.label(egui::RichText::new("工作台").size(10.5).strong().color(c("#64748B")));
                    ui.add_space(8.0);
                    let mut cur = tab;
                    if nav_item(ui, Tab::Home.label(), cur == Tab::Home) { cur = Tab::Home; }
                    if nav_item(ui, Tab::Diagnose.label(), cur == Tab::Diagnose) { cur = Tab::Diagnose; }
                    ui.add_space(18.0);

                    // 分组：配置
                    ui.label(egui::RichText::new("配置").size(10.5).strong().color(c("#64748B")));
                    ui.add_space(8.0);
                    if nav_item(ui, Tab::Hosts.label(), cur == Tab::Hosts) { cur = Tab::Hosts; }
                    if nav_item(ui, Tab::Git.label(), cur == Tab::Git) { cur = Tab::Git; }
                    if nav_item(ui, Tab::Ssh.label(), cur == Tab::Ssh) { cur = Tab::Ssh; }
                    if nav_item(ui, Tab::More.label(), cur == Tab::More) { cur = Tab::More; }

                    if cur != tab { actions.borrow_mut().push(Action::Nav(cur)); }

                    // 底部权限状态（用 bottom_up 锚定，避免被窗口边缘截断）
                    let bottom_rect = egui::Rect::from_min_max(
                        egui::pos2(ui.min_rect().left(), ui.max_rect().bottom() - 62.0),
                        ui.max_rect().max,
                    );
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bottom_rect), |ui| {
                        egui::Frame::new().fill(c("#111C2E")).corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(11, 9)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(if admin { "●" } else { "○" })
                                    .size(10.0).color(if admin { c(SUCCESS) } else { c(WARN) }));
                                ui.label(egui::RichText::new(if admin { "管理员权限" } else { "普通权限" })
                                    .size(11.0).color(c("#CBD5E1")));
                            });
                            if !admin {
                                ui.label(egui::RichText::new("hosts 加速需管理员").size(9.5).color(c("#64748B")));
                            }
                        });
                    });
                });
        }

        // ---------- 主内容区（统一内边距，消除贴边） ----------
        {
            let tab = self.tab;
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(c(CANVAS)).inner_margin(
                    egui::Margin { left: 28, right: 28, top: 24, bottom: 20, ..Default::default() }
                ))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        match tab {
                            Tab::Home => self.page_home(ui, &actions),
                            Tab::Diagnose => self.page_diagnose(ui, &actions),
                            Tab::Hosts => self.page_hosts(ui, &actions),
                            Tab::Git => self.page_git(ui, &actions),
                            Tab::Ssh => self.page_ssh(ui, &actions),
                            Tab::More => self.page_more(ui, &actions),
                        }
                        ui.add_space(4.0);
                    });
                });
        }

        draw_toast(ctx, &self.toast);
        self.handle_actions(&actions);

        let need_repaint = self.busy || self.toast.is_some();
        if need_repaint { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.we_set_proxy || self.proxy_on() { let _ = git::clear_proxy(); }
    }
}

impl App {
    fn page_home(&mut self, ui: &mut egui::Ui, a: &Actions) {
        // 页头
        ui.label(egui::RichText::new("总览").size(25.0).strong().color(c(INK)));
        ui.add_space(3.0);
        ui.label(egui::RichText::new("最常用的操作都在这里，打开即可用").size(12.5).color(c(MUTED)));
        ui.add_space(20.0);

        let on = self.proxy_on();
        let stats = gitproxy::get_stats();
        let admin = self.info.admin;
        let hosts_count = self.info.hosts.as_ref().map(|x| x.entry_count).unwrap_or(0);
        let ssh443 = self.info.ssh.as_ref().map(|x| x.has_443_config).unwrap_or(false);
        let gp = git::get_proxy().0;
        let accel_steps = &self.accel_steps;

        // ---------- 主操作卡：Git 智能代理 ----------
        egui::Frame::new()
            .fill(c(PANEL))
            .corner_radius(egui::CornerRadius::same(14))
            .stroke(egui::Stroke::new(1.0, c(LINE)))
            .inner_margin(egui::Margin::same(20))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    icon_badge(ui, "⇄", PRIMARY_LIGHT, PRIMARY);
                    ui.add_space(13.0);
                    let btn_w = 186.0;
                    let text_w = ui.available_width() - btn_w - 12.0;
                    ui.allocate_ui(egui::vec2(text_w, 0.0), |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Git 智能代理").size(17.0).strong().color(c(INK)));
                                ui.add_space(8.0);
                                status_badge(ui, if on { "运行中" } else { "未启用" }, on);
                            });
                            ui.add_space(5.0);
                            ui.label(egui::RichText::new(
                                "只代理 GitHub 的 git 操作，多 IP 轮换 + 自动重试，根治“时通时断”。命令行与 TortoiseGit 均生效。")
                                .size(12.0).color(c(MUTED)));
                        });
                    });
                    ui.add_space(ui.available_width() - btn_w);
                    if on {
                        if ghost_btn(ui, "关闭代理（恢复直连）", false) { a.borrow_mut().push(Action::DisableProxy); }
                    } else if primary_btn(ui, "启用 Git 智能代理", egui::vec2(btn_w, 40.0)) {
                        a.borrow_mut().push(Action::EnableProxy);
                    }
                });

                if let Some(s) = stats {
                    ui.add_space(16.0);
                    egui::Frame::new().fill(c(CANVAS)).corner_radius(egui::CornerRadius::same(9))
                        .inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                        ui.columns(4, |cols| {
                            stat(&mut cols[0], "监听端口", &s.port.to_string(), None);
                            stat(&mut cols[1], "成功连接", &s.success.to_string(), Some(SUCCESS));
                            stat(&mut cols[2], "失败 / 重试", &format!("{} / {}", s.failed, s.retries), None);
                            stat(&mut cols[3], "最近使用 IP", if s.last_ip.is_empty() { "-" } else { &s.last_ip }, None);
                        });
                    });
                }
            });
        ui.add_space(16.0);

        // ---------- 两个动作卡（等宽填满，消除大片空白） ----------
        ui.columns(2, |cols| {
            card(&mut cols[0], |ui| {
                ui.horizontal(|ui| {
                    icon_badge(ui, "↑", PRIMARY_LIGHT, PRIMARY);
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("一键加速").size(15.0).strong().color(c(INK)));
                });
                ui.add_space(9.0);
                ui.label(egui::RichText::new("自动完成代理检测、Git 优化、hosts 与 SSH 配置").size(11.5).color(c(MUTED)));
                ui.add_space(12.0);
                if primary_btn(ui, "开始一键加速", egui::vec2(150.0, 34.0)) {
                    a.borrow_mut().push(Action::Accelerate);
                }
            });
            card(&mut cols[1], |ui| {
                ui.horizontal(|ui| {
                    icon_badge(ui, "◎", PRIMARY_LIGHT, PRIMARY);
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("网络诊断").size(15.0).strong().color(c(INK)));
                });
                ui.add_space(9.0);
                ui.label(egui::RichText::new("检测各域名连通性、延迟与 DNS 污染情况").size(11.5).color(c(MUTED)));
                ui.add_space(12.0);
                if primary_btn(ui, "开始诊断", egui::vec2(150.0, 34.0)) {
                    a.borrow_mut().push(Action::Diagnose);
                }
            });
        });

        // ---------- 当前状态 ----------
        card(ui, |ui| {
            ui.label(egui::RichText::new("当前状态").size(14.0).strong().color(c(INK)));
            ui.add_space(11.0);
            egui::Frame::new().fill(c(CANVAS)).corner_radius(egui::CornerRadius::same(9))
                .inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.columns(4, |cols| {
                    stat_status(&mut cols[0], "管理员权限", if admin { "已获取" } else { "未获取" }, Some(admin));
                    stat_status(&mut cols[1], "Hosts 条目", &format!("{} 条", hosts_count), None);
                    stat_status(&mut cols[2], "SSH 443", if ssh443 { "已配置" } else { "未配置" }, Some(ssh443));
                    stat_status(&mut cols[3], "Git 代理", if gp.is_empty() { "直连" } else { "已设置" }, Some(!gp.is_empty()));
                });
            });
        });

        if !accel_steps.is_empty() {
            card(ui, |ui| {
                ui.label(egui::RichText::new("最近一次一键加速").size(14.0).strong().color(c(INK)));
                ui.add_space(10.0);
                for (name, ok, detail) in accel_steps {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(if *ok { "✓" } else { "!" })
                            .color(if *ok { c(SUCCESS) } else { c(WARN) }).strong());
                        ui.label(egui::RichText::new(name).size(12.5).strong().color(c(INK)));
                        ui.label(egui::RichText::new(detail).size(11.5).color(c(MUTED)));
                    });
                }
            });
        }
    }

    fn page_diagnose(&mut self, ui: &mut egui::Ui, a: &Actions) {
        heading(ui, "网络诊断", "通过 DoH 查询真实 IP 并测试 TCP 443 延迟");
        let busy = self.busy;
        let summary = self.diag_summary;
        let rows = &self.diag_rows;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                if primary_btn(ui, if busy { "诊断中..." } else { "开始诊断" }, egui::vec2(130.0, 34.0)) {
                    a.borrow_mut().push(Action::Diagnose);
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("可能需要 10-20 秒").size(11.5).color(c(MUTED)));
            });
            if let Some((https_ok, ms, polluted)) = summary {
                ui.add_space(16.0);
                ui.horizontal_wrapped(|ui| {
                    chip(ui, "HTTPS 连通", if https_ok { "正常" } else { "异常" }, https_ok);
                    chip(ui, "响应延迟", &format!("{} ms", ms), true);
                    chip(ui, "DNS 污染域名", &polluted.to_string(), polluted == 0);
                });
            }
        });
        if !rows.is_empty() {
            card(ui, |ui| {
                egui::Grid::new("diag").striped(true).num_columns(5).spacing(egui::vec2(12.0, 8.0)).show(ui, |ui| {
                    for h in ["域名", "状态", "最佳延迟", "DNS", "IP 地址"] {
                        ui.label(egui::RichText::new(h).size(11.5).strong().color(c(MUTED)));
                    }
                    ui.end_row();
                    for r in rows {
                        ui.label(egui::RichText::new(&r.domain).size(12.0).strong().color(c(INK)));
                        ui.label(egui::RichText::new(&r.status).size(12.0).color(if r.ok { c(SUCCESS) } else { c(DANGER) }));
                        ui.label(egui::RichText::new(&r.latency).size(12.0).color(c(INK)));
                        ui.label(egui::RichText::new(&r.dns).size(12.0).color(if r.polluted { c(WARN) } else { c(SUCCESS) }));
                        ui.label(egui::RichText::new(&r.ips).size(10.5).color(c(MUTED)));
                        ui.end_row();
                    }
                });
            });
        }
    }

    fn page_hosts(&mut self, ui: &mut egui::Ui, a: &Actions) {
        heading(ui, "Hosts 加速", "写入最优 GitHub IP 绕过 DNS 污染，修改前自动备份");
        let info = &self.info.hosts;
        card(ui, |ui| {
            if let Some(h) = info {
                info_row(ui, "hosts 路径", &h.path);
                info_row(ui, "管理员权限", if h.admin { "是" } else { "否（修改需管理员）" });
                info_row(ui, "加速条目数", &h.entry_count.to_string());
                info_row(ui, "加速块状态", if h.has_accelerator_entries { "已写入" } else { "未写入" });
                info_row(ui, "备份文件", if h.backup_exists { "存在" } else { "无" });
            }
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                if primary_btn(ui, "应用加速 IP", egui::vec2(130.0, 34.0)) { a.borrow_mut().push(Action::HostsApply); }
                ui.add_space(6.0);
                if ghost_btn(ui, "立即备份", false) { a.borrow_mut().push(Action::HostsBackup); }
                ui.add_space(6.0);
                if ghost_btn(ui, "恢复备份", false) { a.borrow_mut().push(Action::HostsRestore); }
                ui.add_space(6.0);
                if ghost_btn(ui, "清除加速条目", true) { a.borrow_mut().push(Action::HostsClear); }
            });
            ui.add_space(12.0);
            ui.label(egui::RichText::new("提示：修改 hosts 需管理员权限。若无权限，请右键 exe 选择“以管理员身份运行”。").size(11.5).color(c(WARN)));
        });
    }

    fn page_git(&mut self, ui: &mut egui::Ui, a: &Actions) {
        heading(ui, "Git 配置", "网络参数调优、代理设置与智能重试脚本");
        let configs = &self.info.git;
        card(ui, |ui| {
            ui.label(egui::RichText::new("Git 网络参数优化").size(14.0).strong().color(c(INK)));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("优化缓冲区与低速限制，提升大仓库推送稳定性").size(11.5).color(c(MUTED)));
            ui.add_space(10.0);
            if primary_btn(ui, "一键应用优化", egui::vec2(130.0, 32.0)) { a.borrow_mut().push(Action::GitOpt); }
            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);
            for item in configs {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&item.key).size(11.5).color(c(INK)));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(format!("建议 {}", item.recommended)).size(10.5).color(c(MUTED)));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(if item.optimized { "✓ 已优化" } else { "未优化" })
                        .size(11.0).color(if item.optimized { c(SUCCESS) } else { c(WARN) }));
                });
            }
        });
        card(ui, |ui| {
            ui.label(egui::RichText::new("手动代理设置").size(14.0).strong().color(c(INK)));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("如需使用 Clash、v2ray 等外部代理，填写地址后设置").size(11.5).color(c(MUTED)));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.proxy_url_input)
                    .hint_text("http://127.0.0.1:7890").desired_width(240.0));
                if primary_btn(ui, "设置", egui::vec2(72.0, 30.0)) {
                    a.borrow_mut().push(Action::ProxySet(self.proxy_url_input.clone()));
                }
                ui.add_space(6.0);
                if ghost_btn(ui, "清除", false) { a.borrow_mut().push(Action::ProxyClear); }
            });
        });
        card(ui, |ui| {
            ui.label(egui::RichText::new("智能重试脚本").size(14.0).strong().color(c(INK)));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("生成 gpull.bat / gpush.bat，网络波动时自动重试，放在仓库目录使用").size(11.5).color(c(MUTED)));
            ui.add_space(10.0);
            if ghost_btn(ui, "生成脚本", false) { a.borrow_mut().push(Action::GenWrap); }
        });
    }

    fn page_ssh(&mut self, ui: &mut egui::Ui, a: &Actions) {
        heading(ui, "SSH 设置", "443 端口配置与密钥管理");
        let info = &self.info.ssh;
        card(ui, |ui| {
            if let Some(s) = info {
                info_row(ui, "配置文件", &s.config_path);
                info_row(ui, "SSH 443 配置", if s.has_443_config { "已配置" } else { "未配置" });
                info_row(ui, "SSH Key", if s.key_exists { &s.key_type } else { "未生成" });
            }
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                if primary_btn(ui, "配置 SSH 443", egui::vec2(130.0, 34.0)) { a.borrow_mut().push(Action::SshSetup); }
                ui.add_space(6.0);
                if ghost_btn(ui, "测试连接", false) { a.borrow_mut().push(Action::SshTest); }
                ui.add_space(6.0);
                if ghost_btn(ui, "移除配置", true) { a.borrow_mut().push(Action::SshRemove); }
            });
        });
        card(ui, |ui| {
            ui.label(egui::RichText::new("生成 SSH Key").size(14.0).strong().color(c(INK)));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("输入 GitHub 注册邮箱生成 ed25519 密钥").size(11.5).color(c(MUTED)));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.email_input)
                    .hint_text("your@email.com").desired_width(240.0));
                if ghost_btn(ui, "生成密钥", false) {
                    a.borrow_mut().push(Action::SshKeygen(self.email_input.clone()));
                }
            });
        });
    }

    fn page_more(&mut self, ui: &mut egui::Ui, a: &Actions) {
        heading(ui, "更多", "本机代理端口扫描与使用说明");
        let sp = &self.info.system_proxy;
        let proxies = &self.info.proxies;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("本机代理端口扫描").size(14.0).strong().color(c(INK)));
                ui.add_space(10.0);
                if ghost_btn(ui, "重新扫描", false) { a.borrow_mut().push(Action::Rescan); }
            });
            ui.add_space(10.0);
            if let Some(sp) = sp { info_row(ui, "系统代理", sp); }
            for p in proxies {
                info_row(ui, &p.name, &format!("端口 {}{}", p.port,
                    p.latency_ms.map(|m| format!(" · {}ms", m)).unwrap_or_default()));
            }
            if proxies.is_empty() && sp.as_deref().unwrap_or("").is_empty() {
                ui.label(egui::RichText::new("未检测到本地代理").size(12.0).color(c(MUTED)));
            }
        });
        card(ui, |ui| {
            ui.label(egui::RichText::new("使用说明").size(14.0).strong().color(c(INK)));
            ui.add_space(8.0);
            for line in [
                "1. 首页点“启用 Git 智能代理”，之后命令行和 TortoiseGit 的 GitHub 操作自动走代理。",
                "2. 关闭本程序前，回到首页点“关闭代理”，避免 git 指向已停止的代理导致提交失败。",
                "3. 若希望开机即用，可把 exe 快捷方式放进“启动”文件夹。",
                "4. TortoiseGit 若单独设置过代理，需在 Settings → Network 清空才能继承全局配置。",
            ] {
                ui.label(egui::RichText::new(line).size(12.0).color(c(MUTED)));
            }
        });
    }
}

// ---------- 模块级纯 UI 组件 ----------
fn nav_item(ui: &mut egui::Ui, label: &str, selected: bool) -> bool {
    let w = ui.available_width();
    let clicked = ui.add(
        egui::Button::new(
            egui::RichText::new(label).size(13.0).strong()
                .color(if selected { c("#FFFFFF") } else { c(NAV_TEXT) })
        )
        .fill(if selected { c(PRIMARY_DARK) } else { egui::Color32::TRANSPARENT })
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(8))
        .min_size(egui::vec2(w, 38.0))
    ).clicked();
    ui.add_space(4.0);
    clicked
}

fn icon_badge(ui: &mut egui::Ui, symbol: &str, bg: &str, fg: &str) {
    egui::Frame::new().fill(c(bg)).corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.label(egui::RichText::new(symbol).size(19.0).strong().color(c(fg)));
    });
}

fn status_badge(ui: &mut egui::Ui, text: &str, ok: bool) {
    egui::Frame::new()
        .fill(if ok { c("#ECFDF5") } else { c("#F1F5F9") })
        .corner_radius(egui::CornerRadius::same(20))
        .inner_margin(egui::Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if ok { "●" } else { "○" })
                    .size(9.0).color(if ok { c(SUCCESS) } else { c(MUTED) }));
                ui.label(egui::RichText::new(text).size(11.0).strong()
                    .color(if ok { c(SUCCESS) } else { c(MUTED) }));
            });
        });
}

fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(c(PANEL))
        .corner_radius(egui::CornerRadius::same(12))
        .stroke(egui::Stroke::new(1.0, c(LINE)))
        .inner_margin(egui::Margin::same(18))
        .show(ui, |ui| { ui.vertical(content); });
    ui.add_space(16.0);
}

fn heading(ui: &mut egui::Ui, title: &str, desc: &str) {
    ui.label(egui::RichText::new(title).size(23.0).strong().color(c(INK)));
    ui.add_space(3.0);
    ui.label(egui::RichText::new(desc).size(12.5).color(c(MUTED)));
    ui.add_space(18.0);
}

fn primary_btn(ui: &mut egui::Ui, text: &str, size: egui::Vec2) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(text).size(13.5).strong().color(c("#FFFFFF")))
        .fill(c(PRIMARY)).stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(8)).min_size(size)).clicked()
}

fn ghost_btn(ui: &mut egui::Ui, text: &str, danger: bool) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(text).size(12.5)
        .color(if danger { c(DANGER) } else { c(INK) }))
        .fill(c(PANEL))
        .stroke(egui::Stroke::new(1.0, if danger { c("#FECACA") } else { c(LINE) }))
        .corner_radius(egui::CornerRadius::same(7))).clicked()
}

fn stat(ui: &mut egui::Ui, label: &str, value: &str, color: Option<&str>) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).size(11.0).color(c(MUTED)));
        ui.add_space(4.0);
        ui.label(egui::RichText::new(value).size(16.0).strong()
            .color(color.map(c).unwrap_or(c(INK))));
    });
}

fn stat_status(ui: &mut egui::Ui, label: &str, value: &str, state: Option<bool>) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).size(11.0).color(c(MUTED)));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if let Some(ok) = state {
                ui.label(egui::RichText::new("●").size(9.0)
                    .color(if ok { c(SUCCESS) } else { c(WARN) }));
            }
            ui.label(egui::RichText::new(value).size(15.0).strong().color(c(INK)));
        });
    });
}

fn chip(ui: &mut egui::Ui, label: &str, value: &str, ok: bool) {
    egui::Frame::new().fill(c(PANEL)).corner_radius(egui::CornerRadius::same(7))
        .stroke(egui::Stroke::new(1.0, c(LINE))).inner_margin(egui::Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(label).size(11.5).color(c(MUTED)));
                ui.label(egui::RichText::new(value).size(12.0).strong()
                    .color(if ok { c(SUCCESS) } else { c(DANGER) }));
            });
        });
}

fn info_row(ui: &mut egui::Ui, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(k).size(12.0).color(c(MUTED)));
        ui.add_space(10.0);
        ui.label(egui::RichText::new(v).size(12.0).strong().color(c(INK)));
    });
    ui.add_space(4.0);
}

fn draw_toast(ctx: &egui::Context, toast: &Option<(bool, String, Instant)>) {
    if let Some((ok, text, t)) = toast {
        if t.elapsed().as_secs() >= 4 { return; }
        egui::TopBottomPanel::top("toast")
            .frame(egui::Frame::new().fill(if *ok { c(SUCCESS) } else { c(DANGER) })
                .inner_margin(egui::Margin::symmetric(16, 10)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(if *ok { "✓" } else { "!" })
                        .color(c("#FFFFFF")).strong());
                    ui.label(egui::RichText::new(text).size(12.5).color(c("#FFFFFF")));
                });
            });
    }
}

fn simple(r: api::ApiResult) -> TaskResult {
    TaskResult::Message { ok: r.ok, text: r.message }
}
fn diagnose_task() -> TaskResult {
    let results = network::full_diagnostic();
    let (https_ok, https_ms, _) = network::test_https("https://github.com");
    let polluted = results.iter().filter(|r| r.dns_polluted).count();
    let rows = results.into_iter().map(|d| DomainRow {
        domain: d.domain,
        status: if d.reachable { "可连接".into() } else { "不可达".into() },
        ok: d.reachable,
        latency: d.best_latency_ms.map(|x| format!("{} ms", x)).unwrap_or_else(|| "-".into()),
        dns: if d.dns_polluted { "污染".into() } else { "正常".into() },
        polluted: d.dns_polluted,
        ips: {
            let v = if d.doh_ips.is_empty() { d.system_ips } else { d.doh_ips };
            v.join(", ")
        },
    }).collect();
    TaskResult::Diagnose { ok: true, text: "诊断完成".into(), https_ok, https_ms, polluted, rows }
}
