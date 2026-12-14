//! 原生 GUI 界面（egui / eframe）
//! 无边框迷你浮窗：默认只放核心开关，点“展开”后同一个窗口放大显示高级页面
//! 无浏览器内核、无 HTTP 服务，界面全部原生绘制在 exe 窗口内

use eframe::egui;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::{api, browser, git, gitproxy, hosts, icon, mitm, network, proxy, ssh, tray};

// ---------- 设计系统：随深浅主题切换的语义配色 ----------
fn c(hex: &str) -> egui::Color32 {
    let h = hex.trim_start_matches('#');
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0);
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0);
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0);
    egui::Color32::from_rgb(r, g, b)
}

#[derive(Clone, Copy)]
struct Palette {
    primary: egui::Color32,
    primary_hover: egui::Color32,
    primary_active: egui::Color32,
    on_primary: egui::Color32,
    ink: egui::Color32,
    muted: egui::Color32,
    line: egui::Color32,
    panel: egui::Color32,
    canvas: egui::Color32,
    input: egui::Color32,
    hover: egui::Color32,
    active: egui::Color32,
    disabled_bg: egui::Color32,
    disabled_text: egui::Color32,
    nav_selected_bg: egui::Color32,
    nav_selected_text: egui::Color32,
    success: egui::Color32,
    success_bg: egui::Color32,
    warning: egui::Color32,
    danger: egui::Color32,
    danger_line: egui::Color32,
    danger_hover_line: egui::Color32,
    danger_hover: egui::Color32,
    danger_active: egui::Color32,
    danger_button: egui::Color32,
    danger_button_hover: egui::Color32,
    danger_button_active: egui::Color32,
    badge_bg: egui::Color32,
}

impl Palette {
    const LIGHT: Self = Self {
        primary: egui::Color32::from_rgb(0x25, 0x63, 0xEB),
        primary_hover: egui::Color32::from_rgb(0x1D, 0x4E, 0xD8),
        primary_active: egui::Color32::from_rgb(0x1E, 0x40, 0xAF),
        on_primary: egui::Color32::WHITE,
        ink: egui::Color32::from_rgb(0x0F, 0x17, 0x2A),
        muted: egui::Color32::from_rgb(0x5B, 0x66, 0x75),
        line: egui::Color32::from_rgb(0xDF, 0xE5, 0xEC),
        panel: egui::Color32::WHITE,
        canvas: egui::Color32::from_rgb(0xF6, 0xF8, 0xFB),
        input: egui::Color32::WHITE,
        hover: egui::Color32::from_rgb(0xF1, 0xF5, 0xF9),
        active: egui::Color32::from_rgb(0xE2, 0xE8, 0xF0),
        disabled_bg: egui::Color32::from_rgb(0xE8, 0xED, 0xF3),
        disabled_text: egui::Color32::from_rgb(0x59, 0x64, 0x74),
        nav_selected_bg: egui::Color32::from_rgb(0xEA, 0xF2, 0xFF),
        nav_selected_text: egui::Color32::from_rgb(0x1D, 0x4E, 0xD8),
        success: egui::Color32::from_rgb(0x04, 0x78, 0x57),
        success_bg: egui::Color32::from_rgb(0xE7, 0xF6, 0xEF),
        warning: egui::Color32::from_rgb(0xB4, 0x53, 0x09),
        danger: egui::Color32::from_rgb(0xC9, 0x24, 0x24),
        danger_line: egui::Color32::from_rgb(0xFE, 0xCA, 0xCA),
        danger_hover_line: egui::Color32::from_rgb(0xFC, 0xA5, 0xA5),
        danger_hover: egui::Color32::from_rgb(0xFE, 0xF2, 0xF2),
        danger_active: egui::Color32::from_rgb(0xFE, 0xE2, 0xE2),
        danger_button: egui::Color32::from_rgb(0xC9, 0x24, 0x24),
        danger_button_hover: egui::Color32::from_rgb(0xB9, 0x1C, 0x1C),
        danger_button_active: egui::Color32::from_rgb(0x99, 0x1B, 0x1B),
        badge_bg: egui::Color32::from_rgb(0xF1, 0xF5, 0xF9),
    };

    const DARK: Self = Self {
        primary: egui::Color32::from_rgb(0x25, 0x63, 0xEB),
        primary_hover: egui::Color32::from_rgb(0x1D, 0x4E, 0xD8),
        primary_active: egui::Color32::from_rgb(0x1E, 0x40, 0xAF),
        on_primary: egui::Color32::WHITE,
        ink: egui::Color32::from_rgb(0xE6, 0xED, 0xF7),
        muted: egui::Color32::from_rgb(0xA7, 0xB4, 0xC6),
        line: egui::Color32::from_rgb(0x2B, 0x38, 0x4A),
        panel: egui::Color32::from_rgb(0x15, 0x1E, 0x2C),
        canvas: egui::Color32::from_rgb(0x0B, 0x11, 0x1B),
        input: egui::Color32::from_rgb(0x10, 0x18, 0x24),
        hover: egui::Color32::from_rgb(0x22, 0x30, 0x44),
        active: egui::Color32::from_rgb(0x2C, 0x3D, 0x55),
        disabled_bg: egui::Color32::from_rgb(0x1B, 0x25, 0x33),
        disabled_text: egui::Color32::from_rgb(0x9A, 0xA8, 0xBA),
        nav_selected_bg: egui::Color32::from_rgb(0x1E, 0x3A, 0x8A),
        nav_selected_text: egui::Color32::from_rgb(0xDB, 0xEA, 0xFE),
        success: egui::Color32::from_rgb(0x6E, 0xE7, 0xB7),
        success_bg: egui::Color32::from_rgb(0x0F, 0x2E, 0x25),
        warning: egui::Color32::from_rgb(0xFB, 0xBF, 0x24),
        danger: egui::Color32::from_rgb(0xFC, 0xA5, 0xA5),
        danger_line: egui::Color32::from_rgb(0x7F, 0x1D, 0x1D),
        danger_hover_line: egui::Color32::from_rgb(0xB9, 0x1C, 0x1C),
        danger_hover: egui::Color32::from_rgb(0x3B, 0x1D, 0x24),
        danger_active: egui::Color32::from_rgb(0x4C, 0x1D, 0x24),
        danger_button: egui::Color32::from_rgb(0xB9, 0x1C, 0x1C),
        danger_button_hover: egui::Color32::from_rgb(0x99, 0x1B, 0x1B),
        danger_button_active: egui::Color32::from_rgb(0x7F, 0x1D, 0x1D),
        badge_bg: egui::Color32::from_rgb(0x22, 0x30, 0x44),
    };
}

thread_local! {
    static PALETTE: std::cell::Cell<Palette> = const { std::cell::Cell::new(Palette::LIGHT) };
}

impl Palette {
    fn for_theme(theme: egui::Theme) -> Self {
        match theme {
            egui::Theme::Light => Self::LIGHT,
            egui::Theme::Dark => Self::DARK,
        }
    }

    fn set_current(theme: egui::Theme) {
        PALETTE.with(|p| p.set(Self::for_theme(theme)));
    }

    fn current() -> Self {
        PALETTE.with(|p| p.get())
    }
}

fn primary() -> egui::Color32 { Palette::current().primary }
fn ink() -> egui::Color32 { Palette::current().ink }
fn muted() -> egui::Color32 { Palette::current().muted }
fn line() -> egui::Color32 { Palette::current().line }
fn panel() -> egui::Color32 { Palette::current().panel }
fn success() -> egui::Color32 { Palette::current().success }
fn danger() -> egui::Color32 { Palette::current().danger }
fn warning() -> egui::Color32 { Palette::current().warning }

/// 展开后主内容区最大宽度：超宽窗口下限制行宽
const MAX_CONTENT_W: f32 = 1120.0;

/// 迷你浮窗宽度固定；高度由界面按内容自动校正
pub const MINI_W: f32 = 320.0;
/// 创建窗口时给的初始高度，随后按内容校正
pub const MINI_INITIAL_H: f32 = 300.0;
pub const MINI_MIN_H: f32 = 140.0;
/// 展开后的默认尺寸与最小尺寸（按显示器尺寸再收缩）；高度随后贴合内容
const EXPANDED_SIZE: (f32, f32) = (560.0, 600.0);
const EXPANDED_MIN: (f32, f32) = (480.0, 240.0);
/// 展开态高度上限：超过就改为滚动，不让窗口顶满屏幕
const EXPANDED_MAX_H: f32 = 760.0;

/// 任务进行中时操作按钮统一禁用，避免点了没反应、只能靠提示条才知道在忙
static BUSY: AtomicBool = AtomicBool::new(false);

// ---------- 标签页 ----------
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { Home, Diagnose, Hosts, Git, Ssh }
impl Tab {
    fn short_label(self) -> &'static str {
        match self {
            Tab::Home => "总览", Tab::Diagnose => "诊断", Tab::Hosts => "Hosts",
            Tab::Git => "Git", Tab::Ssh => "SSH",
        }
    }
}

const NAV_TABS: [Tab; 5] = [Tab::Home, Tab::Diagnose, Tab::Hosts, Tab::Git, Tab::Ssh];

#[derive(Clone)]
struct DomainRow {
    domain: String, status: String, ok: bool, latency: String,
    dns: String, polluted: bool, ips: String,
}

enum TaskResult {
    Message { ok: bool, text: String },
    Diagnose { ok: bool, text: String, https_ok: bool, https_ms: u64, polluted: usize, rows: Vec<DomainRow> },
    /// 一键开启 / 一键关闭的分步结果
    Batch { ok: bool, text: String, steps: Vec<(String, bool, String)> },
    /// 后台刷新到的状态快照；gen 是发起刷新的序号，只接受最新一代
    Info { gen: u64, info: Box<CachedInfo> },
    /// 开关成功后的定向刷新（后台线程计算，界面线程不再跑子进程）
    Switch { gen: u64, github_proxy: Option<String>, browser: Option<browser::BrowserStatus>, mitm: Option<mitm::MitmStatus> },
}

#[derive(Default)]
struct CachedInfo {
    hosts: Option<hosts::HostsInfo>,
    ssh: Option<ssh::SshInfo>,
    git: Vec<git::GitConfigItem>,
    /// GitHub HTTPS 远程专属代理；智能代理开关以此为准。
    github_proxy: String,
    proxies: Vec<proxy::ProxyServer>,
    system_proxy: Option<String>,
    /// 浏览器 PAC 加速状态
    browser: Option<browser::BrowserStatus>,
    /// 浏览器 MITM 加速状态
    mitm: Option<mitm::MitmStatus>,
    /// 启动自检发现的残留配置（指向已停止的本地服务）
    residuals: Vec<String>,
    /// 是否存在“Git 优化”删除过的用户配置备份
    optimize_backup: bool,
}

fn load_info() -> CachedInfo {
    CachedInfo {
        hosts: Some(hosts::get_info()),
        ssh: Some(ssh::get_info()),
        git: git::get_configs(),
        github_proxy: git::get_github_proxy().ok().flatten().unwrap_or_default(),
        proxies: proxy::detect_local_proxies(),
        system_proxy: Some(proxy::get_system_proxy()),
        browser: Some(browser::status()),
        mitm: Some(mitm::status()),
        residuals: api::residual_report(),
        optimize_backup: git::has_optimize_backup(),
    }
}

// UI 命令：闭包只发命令，函数末尾统一处理，避免嵌套闭包争夺 &mut self
#[derive(Clone, PartialEq)]
enum Action {
    Nav(Tab),
    ToggleExpand,
    EnableProxy, DisableProxy, BrowserEnable, BrowserDisable,
    MitmEnable, MitmDisable,
    EnableAll, DisableAll, Diagnose,
    HostsApply, HostsBackup, HostsRestore, HostsClear,
    GitOpt, GitRestoreOpt, ProxySet(String), ProxyClear, GenWrap,
    SshSetup, SshTest, SshRemove, SshKeygen(String),
    /// 清理启动自检发现的残留配置
    CleanupResidual,
    Rescan,
}

#[derive(Clone)]
struct Confirmation {
    title: &'static str,
    message: String,
    confirm_text: &'static str,
    danger: bool,
    action: Action,
}
type Actions = Rc<RefCell<Vec<Action>>>;

pub struct App {
    tab: Tab,
    /// 是否展开成大窗口显示高级页面
    expanded: bool,
    /// 迷你态下最近一次测得的内容高度，收起时直接复用
    mini_height: f32,
    /// 展开态下最近一次贴合到的内容高度；内容没变就不再干预，用户手动拖拽的高度得以保留
    expanded_fit_h: f32,
    /// 托盘图标；创建失败时为空，界面照常工作
    tray: Option<tray::Tray>,
    /// 标题栏图标的贴图，与窗口/托盘图标同一套形状
    icon_tex: Option<egui::TextureHandle>,
    /// 托盘图标当前是否为彩色，避免每帧重复设置
    tray_active: Option<bool>,
    /// 首次状态检测是否已完成；完成前只显示加载动画
    loaded: bool,
    tx: Sender<TaskResult>,
    rx: Receiver<TaskResult>,
    busy: bool,
    toast: Option<(bool, String, Instant)>,
    info: CachedInfo,
    diag_rows: Vec<DomainRow>,
    diag_summary: Option<(bool, u64, usize)>,
    /// 最近一次一键开启 / 一键关闭的分步结果
    batch_steps: Vec<(String, bool, String)>,
    /// 正在执行的操作：对应按钮显示加载动画，其余按钮照常禁用
    pending: Option<Action>,
    proxy_url_input: String,
    email_input: String,
    /// Git 智能代理启动失败原因（端口被占用等），Some 时禁止启用代理
    proxy_error: Option<String>,
    confirmation: Option<Confirmation>,
    started_at: Instant,
    /// 异步刷新的请求序号：只接受最新一代的结果，旧快照不能覆盖新状态
    refresh_gen: u64,
    applied_gen: u64,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        proxy_error: Option<String>,
        tray: Option<tray::Tray>,
    ) -> Self {
        configure_fonts(cc.egui_ctx.clone());
        apply_visuals(&cc.egui_ctx);
        let (tx, rx) = mpsc::channel();
        let icon_image = egui::ColorImage::from_rgba_unmultiplied([64, 64], &icon::rgba(64, true));
        let icon_tex = Some(cc.egui_ctx.load_texture(
            "app-icon",
            icon_image,
            egui::TextureOptions::LINEAR,
        ));
        let mut app = App {
            tab: Tab::Home, expanded: false, mini_height: MINI_INITIAL_H, expanded_fit_h: 0.0,
            tray, icon_tex, tray_active: None, loaded: false,
            tx, rx, busy: false, toast: None,
            info: CachedInfo::default(), diag_rows: Vec::new(), diag_summary: None,
            batch_steps: Vec::new(), pending: None, proxy_url_input: String::new(),
            email_input: String::new(), proxy_error,
            confirmation: None, started_at: Instant::now(),
            refresh_gen: 0, applied_gen: 0,
        };
        // 状态检测要起 git / reg 进程并探测本机端口，放到后台线程；
        // 窗口先带着加载动画出来，不再卡在首帧
        app.refresh_async();
        app
    }

    /// 托盘图标只看 Git 智能代理：它开着才算“加速已开启”，浏览器加速和 MITM 不计入
    fn sync_tray(&mut self) {
        let active = self.proxy_on();
        if self.tray_active == Some(active) {
            return;
        }
        self.tray_active = Some(active);
        if let Some(tray) = &self.tray {
            tray.set_active(active);
        }
    }

    /// 迷你态高度跟随内容：窗口只包住面板，不留空白
    fn fit_mini_height(&mut self, ctx: &egui::Context, content_h: f32) {
        self.mini_height = content_h;
        let current = ctx.screen_rect().height();
        if (current - content_h).abs() > 1.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(
                egui::vec2(MINI_W, content_h.max(MINI_MIN_H)),
            ));
        }
    }

    /// 展开态高度也贴合内容：切换页面时自动调整，页面内容超过上限时改为滚动。
    /// 只在内容高度变化时出手，避免和用户手动拖拽窗口打架。
    fn fit_expanded_height(&mut self, ctx: &egui::Context, natural_h: f32) {
        if (natural_h - self.expanded_fit_h).abs() <= 1.0 { return; }
        self.expanded_fit_h = natural_h;
        let monitor_h = ctx.input(|i| i.viewport().monitor_size.map(|m| (m.y - 64.0).max(MINI_MIN_H)));
        let max_h = monitor_h.unwrap_or(EXPANDED_MAX_H).min(EXPANDED_MAX_H);
        let target = natural_h.clamp(EXPANDED_MIN.1, max_h);
        let current = ctx.screen_rect();
        if (current.height() - target).abs() > 1.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(
                egui::vec2(current.width(), target),
            ));
        }
    }

    fn set_expanded(&mut self, ctx: &egui::Context, expanded: bool) {
        if self.expanded == expanded { return; }
        self.expanded = expanded;
        let viewport = ctx.input(|i| (i.viewport().inner_rect, i.viewport().monitor_size));
        if expanded {
            // 重新展开时重新贴合一次高度，否则会沿用上次的旧值
            self.expanded_fit_h = 0.0;
            let (mut w, mut h) = EXPANDED_SIZE;
            let (mut min_w, mut min_h) = EXPANDED_MIN;
            if let Some(monitor) = viewport.1 {
                // 无标题栏，但任务栏和窗口边框仍要留出余量
                let max_w = (monitor.x - 24.0).max(MINI_W);
                let max_h = (monitor.y - 64.0).max(MINI_MIN_H);
                w = w.min(max_w);
                h = h.min(max_h);
                min_w = min_w.min(max_w);
                min_h = min_h.min(max_h);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(min_w, min_h)));
            // 放大后别掉出屏幕：只在校验过的坐标范围内挪动，避免把副屏上的窗口拉回主屏
            if let (Some(inner), Some(monitor)) = viewport {
                let on_primary = inner.min.x >= 0.0 && inner.min.y >= 0.0
                    && inner.max.x <= monitor.x && inner.max.y <= monitor.y;
                if on_primary {
                    let pos = egui::pos2(
                        inner.min.x.clamp(0.0, (monitor.x - w).max(0.0)),
                        inner.min.y.clamp(0.0, (monitor.y - h).max(0.0)),
                    );
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
        } else {
            self.tab = Tab::Home;
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(MINI_W, MINI_MIN_H)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(
                egui::vec2(MINI_W, self.mini_height.max(MINI_MIN_H)),
            ));
        }
    }

    fn ask_confirmation(&mut self, confirmation: Confirmation) {
        if !self.busy {
            self.confirmation = Some(confirmation);
        }
    }

    fn draw_confirmation(&mut self, ctx: &egui::Context, actions: &Actions) {
        let Some(confirmation) = self.confirmation.clone() else { return };
        let mut close = false;
        let mut confirmed = false;
        let viewport_w = ctx.screen_rect().width();
        let dialog_w = (viewport_w - 40.0).clamp(240.0, 460.0).min((viewport_w - 16.0).max(200.0));
        let response = egui::Modal::new(egui::Id::new("confirm-action"))
            .frame(egui::Frame::new()
                .fill(panel())
                .corner_radius(egui::CornerRadius::same(14))
                .stroke(egui::Stroke::new(1.0_f32, line()))
                .inner_margin(egui::Margin::same(22))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 32,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(45),
                }))
            .show(ctx, |ui| {
                ui.set_width(dialog_w);
                ui.label(egui::RichText::new(confirmation.title).size(17.0).strong().color(ink()));
                ui.add_space(8.0);
                ui.label(egui::RichText::new(&confirmation.message).size(12.5).color(muted()));
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_btn(ui, confirmation.confirm_text, egui::vec2(104.0, 36.0), confirmation.danger) {
                        confirmed = true;
                    }
                    ui.add_space(8.0);
                    if ghost_btn(ui, "取消", false) { close = true; }
                });
            });
        if response.should_close() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if confirmed {
            actions.borrow_mut().push(confirmation.action);
            close = true;
        }
        if close { self.confirmation = None; }
    }

    /// 后台刷新：读状态要起 git / reg 进程并探测本机端口，放到界面线程会卡住窗口
    fn refresh_async(&mut self) {
        let tx = self.tx.clone();
        let ctx = egui_context();
        self.refresh_gen += 1;
        let gen = self.refresh_gen;
        std::thread::spawn(move || {
            // 检测中途 panic 也必须把结果送回来，否则启动加载动画会一直转下去
            let info = std::panic::catch_unwind(std::panic::AssertUnwindSafe(load_info))
                .unwrap_or_default();
            let _ = tx.send(TaskResult::Info { gen, info: Box::new(info) });
            if let Some(c) = ctx { c.request_repaint(); }
        });
    }

    fn notify(&mut self, ok: bool, text: impl Into<String>) {
        self.toast = Some((ok, text.into(), Instant::now()));
    }

    fn proxy_on(&self) -> bool {
        git::is_local_smart_proxy(&self.info.github_proxy, crate::PROXY_PORT)
    }

    /// 开关成功后只重读这一项的状态，让按钮立刻翻转。
    /// 整轮状态检测要跑 git、注册表、代理端口探测，要好几秒才回来，不能让按钮等它。
    ///
    /// 这些读取本身要起 certutil / reg / git 子进程，必须在后台线程做：
    /// 放在界面线程上，每次开关操作后窗口都会卡一下（证书库大时可达秒级）。
    fn refresh_switch_state(&mut self, action: Action) {
        let tx = self.tx.clone();
        let ctx = egui_context();
        self.refresh_gen += 1;
        let gen = self.refresh_gen;
        std::thread::spawn(move || {
            let (github_proxy, browser, mitm) = match action {
                Action::EnableProxy | Action::DisableProxy => {
                    (Some(git::get_github_proxy().ok().flatten().unwrap_or_default()), None, None)
                }
                Action::BrowserEnable | Action::BrowserDisable => (None, Some(browser::status()), None),
                Action::MitmEnable | Action::MitmDisable => (None, None, Some(mitm::status())),
                Action::EnableAll | Action::DisableAll | Action::CleanupResidual => (
                    Some(git::get_github_proxy().ok().flatten().unwrap_or_default()),
                    Some(browser::status()),
                    Some(mitm::status()),
                ),
                _ => (None, None, None),
            };
            let _ = tx.send(TaskResult::Switch { gen, github_proxy, browser, mitm });
            if let Some(c) = ctx { c.request_repaint(); }
        });
    }

    fn run<F>(&mut self, action: &Action, f: F)
    where F: FnOnce() -> TaskResult + Send + 'static {
        if self.busy {
            self.notify(false, "上一个操作还在进行中，请稍候");
            return;
        }
        self.busy = true;
        self.pending = Some(action.clone());
        let tx = self.tx.clone();
        let ctx = egui_context();
        std::thread::spawn(move || {
            // 工作线程 panic 时也必须把结果送回来，否则 busy 永远为 true，界面就锁死了
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .unwrap_or_else(|_| TaskResult::Message {
                    ok: false,
                    text: "操作执行异常，已中止".into(),
                });
            let _ = tx.send(result);
            if let Some(c) = ctx { c.request_repaint(); }
        });
    }

    fn poll(&mut self) {
        // 一次把队列里的结果都取完：任务结果和随后的状态快照常常先后到达
        while let Ok(result) = self.rx.try_recv() {
            match result {
                TaskResult::Info { gen, info } => {
                    // 旧的慢快照不能覆盖新状态
                    if gen >= self.applied_gen {
                        self.applied_gen = gen;
                        self.info = *info;
                        self.loaded = true;
                    }
                }
                TaskResult::Switch { gen, github_proxy, browser, mitm } => {
                    if gen >= self.applied_gen {
                        self.applied_gen = gen;
                        if let Some(value) = github_proxy {
                            self.info.github_proxy = value;
                        }
                        if browser.is_some() {
                            self.info.browser = browser;
                        }
                        if mitm.is_some() {
                            self.info.mitm = mitm;
                        }
                    }
                }
                TaskResult::Message { ok, text } => {
                    let action = self.pending.take();
                    self.busy = false;
                    if ok {
                        if let Some(action) = action {
                            self.refresh_switch_state(action);
                        }
                    }
                    self.notify(ok, text);
                    self.refresh_async();
                }
                TaskResult::Diagnose { ok, text, https_ok, https_ms, polluted, rows } => {
                    self.busy = false;
                    self.pending = None;
                    self.diag_rows = rows;
                    self.diag_summary = Some((https_ok, https_ms, polluted));
                    self.notify(ok, text);
                }
                TaskResult::Batch { ok, text, steps } => {
                    let action = self.pending.take();
                    self.busy = false;
                    self.batch_steps = steps;
                    if ok {
                        if let Some(action) = action {
                            self.refresh_switch_state(action);
                        }
                    }
                    self.notify(ok, text);
                    self.refresh_async();
                }
            }
        }
    }

    fn handle_actions(&mut self, actions: &Actions) {
        let list = std::mem::take(&mut *actions.borrow_mut());
        for action in list {
            let pending = action.clone();
            match action {
                Action::Nav(t) => self.tab = t,
                Action::ToggleExpand => {
                    // 加载完成前不切换形态：展开页要读状态，此时还是空的
                    if self.loaded {
                        if let Some(c) = egui_context() {
                            let expanded = !self.expanded;
                            self.set_expanded(&c, expanded);
                        }
                    }
                }
                Action::EnableProxy => {
                    // 代理服务没起来时不能让 git 指向死端口，直接把失败原因告诉用户
                    if let Some(err) = self.proxy_error.clone() {
                        self.notify(false, err);
                    } else {
                        self.run(&pending, || switched(api::gitproxy_enable(), "开启成功"));
                    }
                }
                Action::DisableProxy => self.run(&pending, || switched(api::gitproxy_disable(), "关闭成功")),
                Action::BrowserEnable => {
                    // 和 Git 智能代理一样：代理服务没起来就不改系统 PAC
                    if let Some(err) = self.proxy_error.clone() {
                        self.notify(false, err);
                    } else {
                        self.run(&pending, || switched(api::browser_enable(), "开启成功"));
                    }
                }
                Action::BrowserDisable => self.run(&pending, || switched(api::browser_disable(), "关闭成功")),
                Action::MitmEnable => self.run(&pending, || switched(api::mitm_enable(), "开启成功")),
                Action::MitmDisable => self.run(&pending, || switched(api::mitm_disable(), "关闭成功")),
                Action::EnableAll => {
                    // 一键开启会把 Git 与系统 PAC 都指向本地代理，代理没起来就一步都不能动
                    if let Some(err) = self.proxy_error.clone() {
                        self.notify(false, err);
                    } else {
                        self.run(&pending, || batch(api::enable_all(), "开启成功"));
                    }
                }
                Action::DisableAll => self.run(&pending, || batch(api::disable_all(), "关闭成功")),
                Action::Diagnose => {
                    // 诊断结果要表格才看得清，迷你态放不下，直接展开
                    if let Some(c) = egui_context() { self.set_expanded(&c, true); }
                    self.tab = Tab::Diagnose;
                    self.run(&pending, diagnose_task);
                }
                Action::HostsApply => self.run(&pending, || simple(api::hosts_apply())),
                Action::HostsBackup => self.run(&pending, || simple(api::hosts_backup())),
                Action::HostsRestore => self.run(&pending, || simple(api::hosts_restore())),
                Action::HostsClear => self.run(&pending, || simple(api::hosts_clear())),
                Action::GitOpt => self.run(&pending, || simple(api::git_optimize())),
                Action::GitRestoreOpt => self.run(&pending, || simple(api::git_restore_optimizations())),
                Action::CleanupResidual => {
                    self.run(&pending, || batch(api::cleanup_residuals(), "残留配置已清理"))
                }
                Action::ProxySet(url) => self.run(&pending, move || simple(api::git_set_proxy(&url))),
                Action::ProxyClear => { self.proxy_url_input.clear(); self.run(&pending, || simple(api::git_clear_proxy())); }
                Action::GenWrap => self.run(&pending, || simple(api::gen_wrappers())),
                Action::SshSetup => self.run(&pending, || simple(api::ssh_setup())),
                Action::SshTest => self.run(&pending, || simple(api::ssh_test())),
                Action::SshRemove => self.run(&pending, || simple(api::ssh_remove())),
                Action::SshKeygen(email) => self.run(&pending, move || simple(api::ssh_keygen(&email))),
                Action::Rescan => self.refresh_async(),
            }
        }
    }
}

static CTX: Mutex<Option<egui::Context>> = Mutex::new(None);
pub(crate) fn egui_context() -> Option<egui::Context> { CTX.lock().ok().and_then(|g| g.clone()) }

fn configure_fonts(ctx: egui::Context) {
    *CTX.lock().unwrap() = Some(ctx.clone());
    let mut fonts = egui::FontDefinitions::default();
    // 系统自带中文字体作为 fallback，无需打包进 exe
    for path in [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/msyh.ttf",
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/Deng.ttf",
        "C:/Windows/Fonts/simsun.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("cjk".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().push("cjk".to_owned());
            fonts.families.entry(egui::FontFamily::Monospace).or_default().push("cjk".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

/// 同时定制两套主题。只改当前主题会在 Windows 深浅色切换后丢失定制颜色。
fn apply_visuals(ctx: &egui::Context) {
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let p = Palette::for_theme(theme);
        let mut visuals = match theme {
            egui::Theme::Light => egui::Visuals::light(),
            egui::Theme::Dark => egui::Visuals::dark(),
        };
        visuals.override_text_color = Some(p.ink);
        visuals.panel_fill = p.canvas;
        visuals.window_fill = p.panel;
        visuals.extreme_bg_color = p.input;
        visuals.faint_bg_color = if theme == egui::Theme::Light {
            egui::Color32::from_rgb(0xF8, 0xFA, 0xFC)
        } else {
            egui::Color32::from_rgb(0x18, 0x22, 0x31)
        };
        visuals.code_bg_color = p.input;
        visuals.hyperlink_color = p.nav_selected_text;
        visuals.warn_fg_color = p.warning;
        visuals.error_fg_color = p.danger;
        visuals.selection.bg_fill = p.primary;
        visuals.selection.stroke = egui::Stroke::new(1.0_f32, p.on_primary);
        visuals.text_cursor.stroke = egui::Stroke::new(2.0_f32, p.primary);
        visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);

        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = p.canvas;
        widgets.noninteractive.weak_bg_fill = p.panel;
        widgets.noninteractive.fg_stroke.color = p.muted;
        widgets.noninteractive.bg_stroke.color = p.line;
        widgets.inactive.bg_fill = p.input;
        widgets.inactive.weak_bg_fill = p.panel;
        widgets.inactive.fg_stroke.color = p.ink;
        widgets.inactive.bg_stroke.color = p.line;
        widgets.hovered.bg_fill = p.hover;
        widgets.hovered.weak_bg_fill = p.hover;
        widgets.hovered.fg_stroke.color = p.ink;
        widgets.hovered.bg_stroke.color = p.muted;
        widgets.active.bg_fill = p.active;
        widgets.active.weak_bg_fill = p.active;
        widgets.active.fg_stroke.color = p.ink;
        widgets.active.bg_stroke.color = p.primary;
        widgets.open.bg_fill = p.input;
        widgets.open.weak_bg_fill = p.panel;
        widgets.open.fg_stroke.color = p.ink;
        widgets.open.bg_stroke.color = p.primary;
        for widget in [
            &mut widgets.inactive, &mut widgets.hovered,
            &mut widgets.active, &mut widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(7);
            widget.expansion = 0.0;
        }
        ctx.set_visuals_of(theme, visuals);
    }
    Palette::set_current(ctx.theme());
}

impl eframe::App for App {
    /// 无边框圆角面板：窗口本体全透明，只有面板自己上色
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 系统主题变化时 egui 会切换活动样式；同步自绘组件使用的语义色。
        Palette::set_current(ctx.theme());
        BUSY.store(self.busy, Ordering::Relaxed);
        // 后台任务还在跑时不能关窗：on_exit 要还原 hosts / PAC / Git 代理，
        // 与正在执行的操作并发会留下改了一半的系统配置。
        if self.busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.notify(false, "操作进行中，请等待完成后再关闭窗口");
        }
        self.poll();
        // 状态还没检测完时不放托盘图标：此刻读到的开关全是默认值，图标会先灰后彩闪一下
        if self.loaded { self.sync_tray(); }
        if self.toast.as_ref().map_or(false, |t| t.2.elapsed().as_secs() >= toast_seconds(&t.1)) {
            self.toast = None;
        }

        let actions: Actions = Rc::new(RefCell::new(Vec::new()));
        let expanded = self.expanded;
        let mut content_h = 0.0;
        // 展开态：标题与标签占的高度 + 内容的自然高度，用来把窗口高度贴合到内容
        let mut natural_h = 0.0;

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::TRANSPARENT))
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                // 空白处按住可拖动窗口。先注册拖动区，控件叠在上面优先响应。
                let drag = ui.interact(screen, egui::Id::new("panel-drag"), egui::Sense::click_and_drag());
                if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                // 迷你态固定尺寸，不给缩放；展开后四边四角都可拖拽调整
                if expanded { resize_handles(ui, ctx, screen); }

                let frame = egui::Frame::new()
                    .fill(panel())
                    .corner_radius(egui::CornerRadius::same(12))
                    .stroke(egui::Stroke::new(1.0_f32, line()))
                    .inner_margin(egui::Margin::same(if expanded { 16 } else { 12 }))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        // 加载中同样撑满窗口，面板不会比窗口小、露出透明边
                        if expanded || !self.loaded { ui.set_min_height(ui.available_height()); }
                        self.header(ui, ctx, &actions);
                        ui.add_space(10.0);
                        if !self.loaded {
                            self.page_loading(ui);
                        } else if expanded {
                            self.nav(ui, &actions);
                            ui.add_space(10.0);
                            // 面板内边距以下的起点高度；不能用 min_rect，它会把撑满窗口的最小高度也算进去
                            let inner_top = ui.max_rect().min.y;
                            let output = egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let avail = ui.available_width();
                                    let max_w = avail.min(MAX_CONTENT_W);
                                    let pad = ((avail - max_w) / 2.0).max(0.0);
                                    ui.horizontal(|ui| {
                                        if pad > 0.0 { ui.add_space(pad); }
                                        ui.vertical(|ui| {
                                            ui.set_max_width(max_w);
                                            ui.set_min_width(max_w);
                                            match self.tab {
                                                Tab::Home => self.page_overview(ui, &actions, false),
                                                Tab::Diagnose => self.page_diagnose(ui, &actions),
                                                Tab::Hosts => self.page_hosts(ui, &actions),
                                                Tab::Git => self.page_git(ui, &actions),
                                                Tab::Ssh => self.page_ssh(ui, &actions),
                                            }
                                            ui.add_space(2.0);
                                        });
                                    });
                                });
                            natural_h = (output.inner_rect.min.y - inner_top) + output.content_size.y + 34.0;
                        } else {
                            self.page_overview(ui, &actions, true);
                        }
                    });
                content_h = frame.response.rect.height();
            });

        // 加载中保持窗口初始尺寸，检测完成后一次性贴合到内容高度，窗口不会来回跳
        if self.loaded {
            if expanded {
                self.fit_expanded_height(ctx, natural_h);
            } else {
                self.fit_mini_height(ctx, content_h);
            }
        }
        self.draw_confirmation(ctx, &actions);
        draw_toast(ctx, &self.toast);
        self.handle_actions(&actions);

        // 任务进行中、启动加载中都需要连续重绘（转圈动画），提示条只需低频刷新
        let interval = if self.busy || !self.loaded {
            80
        } else if self.toast.is_some() || self.started_at.elapsed().as_secs() < 3 {
            250
        } else {
            0
        };
        if interval > 0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(interval));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // 退出时直接读真实配置和持久化快照判断，不依赖可能过期的缓存。
        // Git 代理、系统 PAC、浏览器 MITM 一起还原；失败会写进状态目录，
        // 下次启动时由启动自检提示，不会悄悄留下指向死端口的配置。
        api::restore_on_exit();
        // 退出前主动摘掉托盘图标，并等托盘线程收尾，避免留下幽灵图标
        if let Some(tray) = &self.tray {
            tray.shutdown();
        }
    }
}

impl App {
    fn header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, a: &Actions) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            match &self.icon_tex {
                // 图标本身已带圆角，直接铺满 22×22
                Some(texture) => {
                    ui.add(egui::Image::new((texture.id(), egui::vec2(22.0, 22.0))));
                }
                None => {
                    let (logo, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                    ui.painter().rect_filled(logo, 6, primary());
                    ui.painter().text(logo.center(), egui::Align2::CENTER_CENTER, "G",
                        egui::FontId::proportional(12.0), Palette::current().on_primary);
                }
            }
            ui.label(egui::RichText::new("GitHub 加速助手").size(13.0).strong().color(ink()));
            if self.expanded {
                ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(10.5).color(muted()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // right_to_left 布局：添加顺序即从右往左的排列顺序。
                // 视觉从左到右是「最小化 — / 展开 □ / 关闭 ×」，所以这里反着加。
                if ghost_btn_sized(ui, "×", true, egui::vec2(24.0, 24.0)) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ghost_btn_sized(ui, if self.expanded { "▣" } else { "□" }, false, egui::vec2(24.0, 24.0)) {
                    a.borrow_mut().push(Action::ToggleExpand);
                }
                if ghost_btn_sized(ui, "—", false, egui::vec2(24.0, 24.0)) {
                    // 托盘不可用时不能隐藏窗口：隐藏后没有任何入口能把它唤回来
                    if !crate::tray::minimize_to_tray() {
                        self.notify(false, "托盘图标不可用，无法最小化到托盘");
                    }
                }
                if self.busy {
                    ui.add(egui::Spinner::new().size(12.0).color(primary()));
                }
            });
        });
    }

    fn nav(&mut self, ui: &mut egui::Ui, a: &Actions) {
        let mut cur = self.tab;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 5.0);
            for item in NAV_TABS {
                if nav_item(ui, item, cur == item) { cur = item; }
            }
        });
        if cur != self.tab { a.borrow_mut().push(Action::Nav(cur)); }
    }

    /// 启动后首次状态检测完成前的加载动画：窗口先出来，不让用户对着空白等待
    fn page_loading(&self, ui: &mut egui::Ui) {
        let avail = ui.available_height();
        ui.vertical_centered(|ui| {
            ui.add_space(((avail - 56.0) / 2.0).max(6.0));
            ui.add(egui::Spinner::new().size(24.0).color(primary()));
            ui.add_space(10.0);
            ui.label(egui::RichText::new("正在检测本机状态...").size(12.5).color(muted()));
        });
    }

    /// 总览：迷你态只展示这一页，展开后附带上次一键开启的分步结果
    fn page_overview(&mut self, ui: &mut egui::Ui, a: &Actions, mini: bool) {
        let on = self.proxy_on();
        let stats = gitproxy::get_stats();
        let proxy_error = self.proxy_error.as_deref();
        let browser_on = self.info.browser.as_ref().map_or(false, |s| s.enabled);
        let mitm_on = self.info.mitm.as_ref().map_or(false, |s| s.hosts_written && s.nginx_running);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // 迷你态两个按钮铺满一行；展开后固定宽度，避免在宽窗口里被拉得过大
            let w = if mini { (ui.available_width() - 8.0) / 2.0 } else { 200.0 };
            let all_pending = matches!(self.pending, Some(Action::EnableAll) | Some(Action::DisableAll));
            // Git 代理和 MITM 都开着才算“全部开启”：MITM 会自动关掉 PAC，一键开启的最终状态就是这两项
            let all_on = on && mitm_on;
            if all_pending {
                pending_btn(ui, egui::vec2(w, 32.0));
            } else if primary_btn(ui, if all_on { "一键关闭" } else { "一键开启" }, egui::vec2(w, 32.0)) {
                a.borrow_mut().push(if all_on { Action::DisableAll } else { Action::EnableAll });
            }
            if ghost_btn_sized(ui, "网络诊断", false, egui::vec2(w, 32.0)) {
                a.borrow_mut().push(Action::Diagnose);
            }
        });
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(10.0);

        feature_row(
            ui, a, "Git 智能代理",
            "点「启用」后，github.com 的 Git 拉取和推送走本地代理，IP 自动轮换。其他仓库和原有代理设置不变。",
            on, Action::EnableProxy, Action::DisableProxy, self.pending.as_ref(),
        );
        if let Some(err) = proxy_error {
            // 启动失败优先展示：此时 stats 为空，绝不能让界面显示“成功 0 失败 0”
            ui.add_space(5.0);
            note(ui, &format!("启动失败：{err}"), danger());
        } else if let Some(s) = &stats {
            ui.add_space(5.0);
            stat_line(ui, &[
                format!("端口 {}", s.port),
                format!("成功 {}", s.success),
                format!("失败 {}", s.failed),
                format!("重试 {}", s.retries),
            ]);
        }
        ui.add_space(9.0);

        feature_row(
            ui, a, "浏览器加速",
            "让浏览器访问 GitHub 也走本地代理，其他网站不受影响。系统里若已有其他自动代理脚本，需先清除。",
            browser_on, Action::BrowserEnable, Action::BrowserDisable, self.pending.as_ref(),
        );
        if let Some(s) = &self.info.browser {
            if s.conflicting {
                ui.add_space(5.0);
                note(ui, "检测到其他自动代理脚本，需先在系统里清除。", warning());
            }
            if s.needs_cleanup {
                // 快照还在但 PAC 已不是我们的：未启用时也要给出恢复入口，否则用户无路可走
                ui.add_space(5.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new("上次浏览器加速没有恢复干净。")
                        .size(11.0).color(warning())).wrap());
                    if ghost_btn_sized(ui, "恢复原设置", false, egui::vec2(0.0, 24.0)) {
                        a.borrow_mut().push(Action::BrowserDisable);
                    }
                });
            }
        }
        ui.add_space(9.0);

        feature_row(
            ui, a, "浏览器 MITM",
            "浏览器加速无效（页面卡在骨架屏）时用：本地终止 TLS，上游不带 SNI。启用会安装一张本地根证书并写 hosts（弹 UAC）。",
            mitm_on, Action::MitmEnable, Action::MitmDisable, self.pending.as_ref(),
        );
        if let Some(s) = &self.info.mitm {
            if !s.certs_ready && !mitm_on {
                ui.add_space(5.0);
                note(ui, "证书未生成或已过期，启用时会在本机自动重新签发（无需 openssl）。", warning());
            } else if s.pac_enabled && !mitm_on {
                ui.add_space(5.0);
                note(ui, "启用时会自动关闭 PAC 浏览器加速。", warning());
            }
        }

        // 启动自检发现的残留：指向已停止的本地服务，必须让用户看得见并能一键清理
        if !self.info.residuals.is_empty() {
            ui.add_space(9.0);
            card(ui, |ui| {
                ui.label(egui::RichText::new("检测到上次没有清理干净的配置").size(12.5).strong().color(warning()));
                ui.add_space(5.0);
                for item in &self.info.residuals {
                    note(ui, &format!("· {item}"), muted());
                }
                ui.add_space(7.0);
                if ghost_btn_sized(ui, "一键清理残留", true, egui::vec2(0.0, 28.0)) {
                    a.borrow_mut().push(Action::CleanupResidual);
                }
            });
        }

        if mini { return; }

        // 展开态只多一块：一键开启 / 一键关闭的分步结果。权限、条目数、是否直连这类状态对用户没有意义，不显示
        let batch_steps = &self.batch_steps;
        if !batch_steps.is_empty() {
            ui.add_space(12.0);
            card(ui, |ui| {
                ui.label(egui::RichText::new("最近一次一键操作").size(12.5).strong().color(ink()));
                ui.add_space(7.0);
                for (name, ok, detail) in batch_steps {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(if *ok { "√" } else { "!" })
                            .size(11.5).color(if *ok { success() } else { warning() }).strong());
                        ui.label(egui::RichText::new(name).size(11.5).strong().color(ink()));
                        ui.label(egui::RichText::new(detail).size(11.0).color(muted()));
                    });
                }
            });
        }
    }

    fn page_diagnose(&mut self, ui: &mut egui::Ui, a: &Actions) {
        let busy = self.busy;
        let summary = self.diag_summary;
        let rows = &self.diag_rows;
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                if primary_btn(ui, if busy { "诊断中..." } else { "开始诊断" }, egui::vec2(116.0, 34.0)) {
                    a.borrow_mut().push(Action::Diagnose);
                }
                if let Some((https_ok, ms, polluted)) = summary {
                    chip(ui, "HTTPS", if https_ok { "正常" } else { "异常" }, https_ok);
                    chip(ui, "延迟", &format!("{} ms", ms), true);
                    chip(ui, "DNS 污染", &polluted.to_string(), polluted == 0);
                }
            });
        });
        if !rows.is_empty() {
            card(ui, |ui| {
                if ui.available_width() < 620.0 {
                    for (index, r) in rows.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(8.0);
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&r.domain).size(12.5).strong().color(ink())).truncate());
                            ui.label(egui::RichText::new(&r.status).size(11.5).strong().color(if r.ok { success() } else { danger() }));
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(format!("延迟 {}", r.latency)).size(11.5).color(muted()));
                            ui.label(egui::RichText::new(format!("DNS {}", r.dns)).size(11.5).color(if r.polluted { warning() } else { success() }));
                        });
                        let resp = ui.add(egui::Label::new(egui::RichText::new(&r.ips).size(11.0).color(muted())).wrap());
                        resp.on_hover_text(&r.ips);
                    }
                } else {
                    let max_ips = 2;
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        egui::Grid::new("diag").striped(true).num_columns(5).spacing(egui::vec2(14.0, 9.0)).show(ui, |ui| {
                            for h in ["域名", "状态", "最佳延迟", "DNS", "IP 地址"] {
                                ui.label(egui::RichText::new(h).size(11.5).strong().color(muted()));
                            }
                            ui.end_row();
                            for r in rows {
                                ui.label(egui::RichText::new(&r.domain).size(12.0).strong().color(ink()));
                                ui.label(egui::RichText::new(&r.status).size(12.0).color(if r.ok { success() } else { danger() }));
                                ui.label(egui::RichText::new(&r.latency).size(12.0).color(ink()));
                                ui.label(egui::RichText::new(&r.dns).size(12.0).color(if r.polluted { warning() } else { success() }));
                                let ips = short_ips(&r.ips, max_ips);
                                let resp = ui.add(egui::Label::new(egui::RichText::new(&ips).size(11.5).color(muted())).truncate());
                                if ips != r.ips { resp.on_hover_text(r.ips.as_str()); }
                                ui.end_row();
                            }
                        });
                    });
                }
            });
        }

        let sp = &self.info.system_proxy;
        let proxies = &self.info.proxies;
        card(ui, |ui| {
            card_title_with(ui, "本机代理", "扫描本机常见代理端口，方便在 Git 页填写手动代理地址。", |ui| {
                if ghost_btn_sized(ui, "重新扫描", false, egui::vec2(0.0, 28.0)) {
                    a.borrow_mut().push(Action::Rescan);
                }
            });
            ui.add_space(8.0);
            if let Some(sp) = sp.as_deref().filter(|s| !s.is_empty()) {
                info_row(ui, "系统代理", sp);
            }
            for p in proxies.iter().filter(|p| p.running) {
                info_row(ui, &p.name, &format!("端口 {}{}", p.port,
                    p.latency_ms.map(|m| format!(" · {}ms", m)).unwrap_or_default()));
            }
            if !proxies.iter().any(|p| p.running) && sp.as_deref().unwrap_or("").is_empty() {
                ui.label(egui::RichText::new("未检测到本地代理").size(11.5).color(muted()));
            }
        });
    }

    fn page_hosts(&mut self, ui: &mut egui::Ui, a: &Actions) {
        let info = self.info.hosts.clone();
        card(ui, |ui| {
            card_title(ui, "Hosts 加速", "把 GitHub 域名指向最快的 IP，绕过 DNS 污染。修改前自动备份，可随时恢复。");
            ui.add_space(8.0);
            if let Some(h) = &info {
                info_row(ui, "hosts 路径", &h.path);
                info_row(ui, "加速条目", &format!("{} 条", h.entry_count));
                info_row(ui, "加速块", if h.has_accelerator_entries { "已写入" } else { "未写入" });
                info_row(ui, "备份", if h.backup_exists { "存在" } else { "无" });
            }
            ui.add_space(10.0);
            action_button_row(ui, |ui| {
                if primary_btn(ui, "应用加速 IP", egui::vec2(118.0, 32.0)) { a.borrow_mut().push(Action::HostsApply); }
                if ghost_btn(ui, "立即备份", false) { a.borrow_mut().push(Action::HostsBackup); }
                if ghost_btn(ui, "恢复备份", false) {
                    self.ask_confirmation(Confirmation {
                        title: "恢复 hosts 备份？",
                        message: "当前 hosts 文件会被备份内容覆盖。".into(),
                        confirm_text: "恢复备份",
                        danger: false,
                        action: Action::HostsRestore,
                    });
                }
                if ghost_btn(ui, "清除加速条目", true) {
                    self.ask_confirmation(Confirmation {
                        title: "清除 Hosts 加速条目？",
                        message: "只移除本工具写入的 GitHub 加速块，其他 hosts 内容保留。".into(),
                        confirm_text: "确认清除",
                        danger: true,
                        action: Action::HostsClear,
                    });
                }
            });
            if let Some(h) = &info {
                if !h.admin {
                    ui.add_space(8.0);
                    note(ui, "修改 hosts 需要管理员权限：右键 exe，选择“以管理员身份运行”。", warning());
                }
            }
        });
    }

    fn page_git(&mut self, ui: &mut egui::Ui, a: &Actions) {
        let configs = self.info.git.clone();
        card(ui, |ui| {
            card_title_with(ui, "Git 网络参数", "调整 4 项 Git 网络参数（低速限制、长连接等），大仓库推送更稳定。", |ui| {
                if primary_btn(ui, "一键优化", egui::vec2(96.0, 28.0)) { a.borrow_mut().push(Action::GitOpt); }
            });
            ui.add_space(8.0);
            for item in &configs {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let key = ui.add(egui::Label::new(egui::RichText::new(&item.key).size(11.5).strong().color(ink())).truncate());
                    ui.add(egui::Label::new(egui::RichText::new(format!("建议 {}", item.recommended)).size(11.5).color(muted())).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(if item.optimized { "已优化" } else { "待优化" })
                            .size(11.5).strong().color(if item.optimized { success() } else { warning() }));
                    });
                    key.on_hover_text(format!(
                        "当前值 {}，建议 {}",
                        if item.value.is_empty() { "未设置" } else { &item.value },
                        item.recommended,
                    ));
                });
                ui.add_space(3.0);
            }
            if self.info.optimize_backup {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new("“一键优化”删除过你的 core.compression / gitconfig.retry，原值已备份。")
                        .size(11.0).color(warning())).wrap());
                    if ghost_btn_sized(ui, "恢复原值", false, egui::vec2(0.0, 26.0)) {
                        a.borrow_mut().push(Action::GitRestoreOpt);
                    }
                });
            }
        });
        card(ui, |ui| {
            card_title(ui, "手动全局代理", "对所有 HTTP(S) Git 远程生效。只想加速 GitHub，请用总览里的智能代理。");
            ui.add_space(8.0);
            let field_w = responsive_field_width(ui, 280.0, 190.0);
            ui.horizontal_wrapped(|ui| {
                let response = ui.add(egui::TextEdit::singleline(&mut self.proxy_url_input)
                    .hint_text(egui::RichText::new("http://127.0.0.1:7890").color(muted()))
                    .desired_width(field_w)
                    .min_size(egui::vec2(0.0, 34.0)));
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.proxy_url_input.trim().is_empty() {
                    a.borrow_mut().push(Action::ProxySet(self.proxy_url_input.trim().to_string()));
                }
                if primary_btn(ui, "设置代理", egui::vec2(88.0, 34.0)) {
                    let url = self.proxy_url_input.trim().to_string();
                    if url.is_empty() {
                        self.notify(false, "请先输入代理地址");
                    } else {
                        a.borrow_mut().push(Action::ProxySet(url));
                    }
                }
                if ghost_btn_sized(ui, "清除代理", false, egui::vec2(88.0, 34.0)) {
                    a.borrow_mut().push(Action::ProxyClear);
                }
            });
        });
        card(ui, |ui| {
            card_title_with(ui, "智能重试脚本", "在仓库目录生成 gpull.bat / gpush.bat，网络波动时自动重试。", |ui| {
                if ghost_btn_sized(ui, "生成脚本", false, egui::vec2(0.0, 28.0)) { a.borrow_mut().push(Action::GenWrap); }
            });
        });
    }

    fn page_ssh(&mut self, ui: &mut egui::Ui, a: &Actions) {
        let info = self.info.ssh.clone();
        let key_exists = info.as_ref().map(|s| s.key_exists).unwrap_or(false);
        card(ui, |ui| {
            card_title(ui, "SSH 443", "作用：让 git@github.com 的 SSH 连接改走 443 端口。22 端口常被公司网络或运营商封锁，改走 443 后 SSH 拉取和推送才能通。不影响 HTTPS 方式，也不影响其他服务器。");
            ui.add_space(8.0);
            if let Some(s) = &info {
                info_row(ui, "配置文件", &s.config_path);
                info_row(ui, "443 配置", if s.has_443_config { "已配置" } else { "未配置" });
                info_row(ui, "私钥", if s.key_exists { &s.key_type } else { "未检测到" });
            }
            ui.add_space(10.0);
            action_button_row(ui, |ui| {
                if primary_btn(ui, "配置 SSH 443", egui::vec2(118.0, 32.0)) { a.borrow_mut().push(Action::SshSetup); }
                if ghost_btn(ui, "测试连接", false) { a.borrow_mut().push(Action::SshTest); }
                if ghost_btn(ui, "移除配置", true) {
                    self.ask_confirmation(Confirmation {
                        title: "移除 SSH 443 配置？",
                        message: "只删除本工具添加的 GitHub SSH 443 配置块，私钥和其他配置保留。".into(),
                        confirm_text: "移除配置",
                        danger: true,
                        action: Action::SshRemove,
                    });
                }
            });
        });
        card(ui, |ui| {
            card_title(ui, "生成 SSH Key", "作用：没有 SSH 密钥时生成一对新的（ed25519）。生成后把 .pub 公钥贴到 GitHub → Settings → SSH and GPG keys，就能用 git@github.com 的方式拉取推送。已有私钥时不会覆盖。");
            ui.add_space(8.0);
            let field_w = responsive_field_width(ui, 280.0, 190.0);
            ui.horizontal_wrapped(|ui| {
                let p = Palette::current();
                ui.add(egui::TextEdit::singleline(&mut self.email_input)
                    .interactive(!key_exists)
                    .background_color(if key_exists { p.disabled_bg } else { p.input })
                    .text_color(if key_exists { p.disabled_text } else { p.ink })
                    .hint_text(egui::RichText::new(if key_exists { "已有私钥，无需重复生成" } else { "your@email.com" }).color(muted()))
                    .desired_width(field_w)
                    .min_size(egui::vec2(0.0, 34.0)));
                if primary_btn(ui, "生成密钥", egui::vec2(96.0, 34.0)) {
                    let email = self.email_input.trim().to_string();
                    if email.is_empty() || !email.contains('@') {
                        self.notify(false, "请输入有效的 GitHub 邮箱地址");
                    } else {
                        a.borrow_mut().push(Action::SshKeygen(email));
                    }
                }
            });
        });
    }
}

// ---------- 模块级纯 UI 组件 ----------
fn nav_item(ui: &mut egui::Ui, tab: Tab, selected: bool) -> bool {
    let response = ui.scope(|ui| {
        let p = Palette::current();
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = if selected { p.nav_selected_bg } else { egui::Color32::TRANSPARENT };
        v.widgets.hovered.weak_bg_fill = if selected { p.active } else { p.hover };
        v.widgets.active.weak_bg_fill = p.active;
        for widget in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            widget.bg_stroke = egui::Stroke::NONE;
        }
        let response = ui.add(
            egui::Button::new(
                egui::RichText::new(tab.short_label()).size(12.0)
                    .strong()
                    .color(if selected { p.nav_selected_text } else { p.muted })
            )
            .corner_radius(6)
            .min_size(egui::vec2(0.0, 30.0))
        );
        draw_focus_ring(ui, &response, primary());
        response
    }).inner;
    response.clicked()
}

fn status_badge(ui: &mut egui::Ui, text: &str, ok: bool) {
    let p = Palette::current();
    egui::Frame::new()
        .fill(if ok { p.success_bg } else { p.badge_bg })
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if ok { "●" } else { "○" })
                    .size(9.0).color(if ok { p.success } else { p.muted }));
                ui.label(egui::RichText::new(text).size(11.0).strong()
                    .color(if ok { p.success } else { p.muted }));
            });
        });
}

/// 问号提示：说明文字全部收在这里，悬停或点击都会显示，页面上只留功能名
fn tip(ui: &mut egui::Ui, text: &str) {
    let id = egui::Id::new(("tip", text));
    let p = Palette::current();
    let response = ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = p.badge_bg;
        v.widgets.hovered.weak_bg_fill = p.hover;
        v.widgets.active.weak_bg_fill = p.active;
        for widget in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            widget.bg_stroke = egui::Stroke::NONE;
        }
        ui.add(
            egui::Button::new(egui::RichText::new("?").size(11.0).strong().color(p.muted))
                .corner_radius(9)
                .min_size(egui::vec2(18.0, 18.0)),
        )
    }).inner;
    let show = |ui: &mut egui::Ui| {
        ui.set_max_width(260.0);
        ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(ink())).wrap());
    };
    response.clone().on_hover_cursor(egui::CursorIcon::Help);
    if response.clicked() {
        ui.ctx().memory_mut(|m| m.toggle_popup(id));
    }
    if ui.ctx().memory(|m| m.is_popup_open(id)) {
        // 点击后固定显示，点别处自动收起
        egui::containers::popup::popup_below_widget(
            ui, id, &response,
            egui::containers::popup::PopupCloseBehavior::CloseOnClickOutside,
            show,
        );
    } else {
        response.on_hover_ui(show);
    }
}

/// 功能开关行：名称 + 提示 + 状态 + 右侧启用/关闭按钮
fn feature_row(
    ui: &mut egui::Ui,
    a: &Actions,
    title: &str,
    tip_text: &str,
    on: bool,
    enable: Action,
    disable: Action,
    pending: Option<&Action>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(egui::Label::new(egui::RichText::new(title).size(13.0).strong().color(ink())).truncate());
        tip(ui, tip_text);
        status_badge(ui, if on { "已开启" } else { "未开启" }, on);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // 这一行的开关正在执行：按钮换成加载动画，其余按钮只是禁用
            if pending.is_some_and(|p| *p == enable || *p == disable) {
                pending_btn(ui, egui::vec2(52.0, 26.0));
            } else if on {
                if ghost_btn_sized(ui, "关闭", false, egui::vec2(52.0, 26.0)) { a.borrow_mut().push(disable); }
            } else if primary_btn(ui, "启用", egui::vec2(52.0, 26.0)) {
                a.borrow_mut().push(enable);
            }
        });
    });
}

/// 等待结果的按钮：不可点击，只显示转圈的加载动画
fn pending_btn(ui: &mut egui::Ui, size: egui::Vec2) {
    let p = Palette::current();
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 6, p.disabled_bg);
    // 四分之三圆弧跟着时间转，和标题栏的转圈同一套画法
    let center = rect.center();
    let radius = 6.0_f32;
    let start = ui.input(|i| i.time) as f32 * 5.0_f32;
    let points: Vec<egui::Pos2> = (0..=18)
        .map(|i| {
            let angle = start + i as f32 / 18.0_f32 * std::f32::consts::TAU * 0.75_f32;
            center + radius * egui::vec2(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, egui::Stroke::new(2.0_f32, p.primary)));
}

fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    let compact = ui.available_width() < 520.0;
    let pad = if compact { 12 } else { 14 };
    egui::Frame::new()
        .fill(panel())
        .corner_radius(egui::CornerRadius::same(9))
        .stroke(egui::Stroke::new(1.0_f32, line()))
        .inner_margin(egui::Margin::same(pad))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(content);
        });
    ui.add_space(10.0);
}

fn card_title(ui: &mut egui::Ui, title: &str, tip_text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(egui::Label::new(egui::RichText::new(title).size(13.0).strong().color(ink())).truncate());
        tip(ui, tip_text);
    });
}

/// 标题行右侧带一个操作按钮
fn card_title_with(ui: &mut egui::Ui, title: &str, tip_text: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(egui::Label::new(egui::RichText::new(title).size(13.0).strong().color(ink())).truncate());
        tip(ui, tip_text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

/// 只有在需要用户处理时才出现的短提示
fn note(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(egui::RichText::new(text).size(11.0).color(color)).wrap());
}

fn stat_line(ui: &mut egui::Ui, items: &[String]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(12.0, 2.0);
        for item in items {
            ui.label(egui::RichText::new(item).size(11.0).color(muted()));
        }
    });
}

fn action_button_row(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        content(ui);
    });
}

fn responsive_field_width(ui: &egui::Ui, preferred: f32, minimum: f32) -> f32 {
    // 给同行按钮和间距留位；极窄时让输入框独占一行，而不是把按钮挤出卡片。
    let avail = ui.available_width();
    (avail - 190.0).clamp(minimum, preferred).min(avail)
}

/// 无边框窗口没有系统缩放边，四边四角自己画拖拽区
fn resize_handles(ui: &mut egui::Ui, ctx: &egui::Context, screen: egui::Rect) {
    use egui::ResizeDirection as D;
    let t = 6.0;
    let (l, r, tp, b) = (screen.min.x, screen.max.x, screen.min.y, screen.max.y);
    let c = t * 2.0;
    let handles = [
        (D::North, egui::Rect::from_min_max(egui::pos2(l, tp), egui::pos2(r, tp + t)), egui::CursorIcon::ResizeVertical),
        (D::South, egui::Rect::from_min_max(egui::pos2(l, b - t), egui::pos2(r, b)), egui::CursorIcon::ResizeVertical),
        (D::West, egui::Rect::from_min_max(egui::pos2(l, tp), egui::pos2(l + t, b)), egui::CursorIcon::ResizeHorizontal),
        (D::East, egui::Rect::from_min_max(egui::pos2(r - t, tp), egui::pos2(r, b)), egui::CursorIcon::ResizeHorizontal),
        (D::NorthWest, egui::Rect::from_min_max(egui::pos2(l, tp), egui::pos2(l + c, tp + c)), egui::CursorIcon::ResizeNwSe),
        (D::NorthEast, egui::Rect::from_min_max(egui::pos2(r - c, tp), egui::pos2(r, tp + c)), egui::CursorIcon::ResizeNeSw),
        (D::SouthWest, egui::Rect::from_min_max(egui::pos2(l, b - c), egui::pos2(l + c, b)), egui::CursorIcon::ResizeNeSw),
        (D::SouthEast, egui::Rect::from_min_max(egui::pos2(r - c, b - c), egui::pos2(r, b)), egui::CursorIcon::ResizeNwSe),
    ];
    for (direction, rect, cursor) in handles {
        let response = ui.interact(rect, egui::Id::new(format!("resize-{direction:?}")), egui::Sense::click_and_drag());
        if response.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
        }
        if response.hovered() {
            ctx.set_cursor_icon(cursor);
        }
    }
}

fn draw_focus_ring(ui: &mut egui::Ui, response: &egui::Response, color: egui::Color32) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            9,
            egui::Stroke::new(2.0_f32, color),
            egui::StrokeKind::Inside,
        );
    }
}

fn primary_btn(ui: &mut egui::Ui, text: &str, size: egui::Vec2) -> bool {
    let enabled = !BUSY.load(Ordering::Relaxed);
    let p = Palette::current();
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = if enabled { p.primary } else { p.disabled_bg };
        v.widgets.hovered.weak_bg_fill = if enabled { p.primary_hover } else { p.disabled_bg };
        v.widgets.active.weak_bg_fill = if enabled { p.primary_active } else { p.disabled_bg };
        v.widgets.noninteractive.weak_bg_fill = p.disabled_bg;
        v.interact_cursor = if enabled { Some(egui::CursorIcon::PointingHand) } else { None };
        for widget in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive] {
            widget.bg_stroke = egui::Stroke::NONE;
        }
        let response = ui.add(egui::Button::new(
            egui::RichText::new(text).size(13.0).strong()
                .color(if enabled { p.on_primary } else { p.disabled_text }))
            .sense(if enabled { egui::Sense::click() } else { egui::Sense::hover() })
            .corner_radius(6)
            .wrap()
            .min_size(size));
        if !enabled {
            response.widget_info(|| egui::WidgetInfo::labeled(
                egui::WidgetType::Button, false, text));
        }
        draw_focus_ring(ui, &response, p.primary_active);
        enabled && response.clicked()
    }).inner
}

fn ghost_btn(ui: &mut egui::Ui, text: &str, danger: bool) -> bool {
    ghost_btn_sized(ui, text, danger, egui::vec2(0.0, 34.0))
}

fn ghost_btn_sized(ui: &mut egui::Ui, text: &str, danger: bool, size: egui::Vec2) -> bool {
    let enabled = !BUSY.load(Ordering::Relaxed);
    let p = Palette::current();
    let text_color = if !enabled { p.disabled_text } else if danger { p.danger } else { p.ink };
    let border = if danger { p.danger_line } else { p.line };
    let hover_line = if danger { p.danger_hover_line } else { p.muted };
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.widgets.inactive.weak_bg_fill = if enabled { p.panel } else { p.disabled_bg };
        v.widgets.hovered.weak_bg_fill = if !enabled {
            p.disabled_bg
        } else if danger { p.danger_hover } else { p.hover };
        v.widgets.active.weak_bg_fill = if !enabled {
            p.disabled_bg
        } else if danger { p.danger_active } else { p.active };
        v.widgets.noninteractive.weak_bg_fill = if enabled { p.panel } else { p.disabled_bg };
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(
            1.0_f32,
            if enabled { hover_line } else { border },
        );
        v.widgets.active.bg_stroke = v.widgets.hovered.bg_stroke;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, border);
        v.interact_cursor = if enabled { Some(egui::CursorIcon::PointingHand) } else { None };
        let response = ui.add(egui::Button::new(
            egui::RichText::new(text).size(12.5).color(text_color))
            .sense(if enabled { egui::Sense::click() } else { egui::Sense::hover() })
            .corner_radius(6)
            .wrap()
            .min_size(size));
        if !enabled {
            response.widget_info(|| egui::WidgetInfo::labeled(
                egui::WidgetType::Button, false, text));
        }
        draw_focus_ring(ui, &response, primary());
        enabled && response.clicked()
    }).inner
}

fn danger_btn(ui: &mut egui::Ui, text: &str, size: egui::Vec2, danger: bool) -> bool {
    if danger {
        let p = Palette::current();
        ui.scope(|ui| {
            let v = ui.visuals_mut();
            v.widgets.inactive.weak_bg_fill = p.danger_button;
            v.widgets.hovered.weak_bg_fill = p.danger_button_hover;
            v.widgets.active.weak_bg_fill = p.danger_button_active;
            for widget in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
                widget.bg_stroke = egui::Stroke::NONE;
            }
            let response = ui.add(egui::Button::new(
                egui::RichText::new(text).size(12.5).strong().color(Palette::current().on_primary))
                .corner_radius(6).wrap().min_size(size));
            draw_focus_ring(ui, &response, p.danger_button_active);
            response.clicked()
        }).inner
    } else {
        primary_btn(ui, text, size)
    }
}

fn chip(ui: &mut egui::Ui, label: &str, value: &str, ok: bool) {
    egui::Frame::new().fill(panel()).corner_radius(egui::CornerRadius::same(7))
        .stroke(egui::Stroke::new(1.0_f32, line())).inner_margin(egui::Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(label).size(11.5).color(muted()));
                ui.label(egui::RichText::new(value).size(12.0).strong()
                    .color(if ok { success() } else { danger() }));
            });
        });
}

fn info_row(ui: &mut egui::Ui, k: &str, v: &str) {
    ui.horizontal(|ui| {
        let key_w = 88.0_f32.min(ui.available_width() * 0.36);
        ui.allocate_ui(egui::vec2(key_w, 20.0), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(k).size(11.5).color(muted())).truncate());
        });
        let response = ui.add(
            egui::Label::new(egui::RichText::new(v).size(11.5).strong().color(ink())).truncate()
        );
        response.on_hover_text(v);
    });
    ui.add_space(1.0);
}

/// 提示条停留时间：文字越长留得越久，避免长报错一闪而过
fn toast_seconds(text: &str) -> u64 {
    4 + (text.chars().count() as u64 / 40).min(8)
}

/// 提示条用浮层绘制。原来的 TopBottomPanel 每次出现和消失都会把整个内容区顶下去再弹回来
fn draw_toast(ctx: &egui::Context, toast: &Option<(bool, String, Instant)>) {
    let Some((ok, text, t)) = toast else { return };
    if t.elapsed().as_secs() >= toast_seconds(text) { return; }
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 32.0).max(160.0).min(560.0);
    egui::Area::new(egui::Id::new("toast"))
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .order(egui::Order::Tooltip)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(if *ok { c("#065F46") } else { c("#B91C1C") })
                .corner_radius(egui::CornerRadius::same(10))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(35)))
                .inner_margin(egui::Margin::symmetric(15, 10))
                .show(ui, |ui| {
                    ui.set_max_width(max_w - 30.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(if *ok { "√" } else { "!" })
                            .size(13.0).color(Palette::current().on_primary).strong());
                        ui.add_space(5.0);
                        ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(Palette::current().on_primary)).wrap());
                    });
                });
        });
}

/// IP 列最多显示 max 个，其余折叠成 "+N"，悬停看全量（否则窄窗口下表格会被撑到溢出）
fn short_ips(ips: &str, max: usize) -> String {
    let list: Vec<&str> = ips.split(", ").filter(|s| !s.is_empty()).collect();
    if list.len() <= max { return ips.to_string(); }
    format!("{} +{}", list[..max].join(", "), list.len() - max)
}

fn simple(r: api::ApiResult) -> TaskResult {
    TaskResult::Message { ok: r.ok, text: r.message }
}

/// 开关类操作：成功只提示“开启成功 / 关闭成功”，失败才把原因告诉用户
fn switched(r: api::ApiResult, ok_text: &str) -> TaskResult {
    TaskResult::Message { ok: r.ok, text: if r.ok { ok_text.to_string() } else { r.message } }
}

/// 一键开启 / 一键关闭：成功只提示一句话，分步结果留给展开页展示
fn batch(r: api::ApiResult, ok_text: &str) -> TaskResult {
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
    TaskResult::Batch { ok: r.ok, text: if r.ok { ok_text.to_string() } else { r.message }, steps }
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
        dns: if !d.system_dns_ok {
            // 系统 DNS 解析不出来时不能显示“正常”
            "解析失败".into()
        } else if d.dns_polluted {
            "污染".into()
        } else {
            "正常".into()
        },
        polluted: d.dns_polluted || !d.system_dns_ok,
        ips: {
            let v = if d.doh_ips.is_empty() { d.system_ips } else { d.doh_ips };
            v.join(", ")
        },
    }).collect();
    TaskResult::Diagnose { ok: true, text: "诊断完成".into(), https_ok, https_ms, polluted, rows }
}

#[cfg(test)]
mod theme_tests {
    use super::{apply_visuals, Palette};
    use eframe::egui;

    fn luminance(color: egui::Color32) -> f32 {
        fn linear(value: u8) -> f32 {
            let value = value as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }

    fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
        let (high, low) = (luminance(a), luminance(b));
        let (high, low) = (high.max(low), high.min(low));
        (high + 0.05) / (low + 0.05)
    }

    fn assert_readable(name: &str, foreground: egui::Color32, background: egui::Color32) {
        let ratio = contrast(foreground, background);
        assert!(ratio >= 4.5, "{name} contrast {ratio:.2} is below 4.5:1");
    }

    #[test]
    fn semantic_text_meets_minimum_contrast() {
        for (name, p) in [("light", Palette::LIGHT), ("dark", Palette::DARK)] {
            assert_readable(&format!("{name} primary text on canvas"), p.ink, p.canvas);
            assert_readable(&format!("{name} primary text on panel"), p.ink, p.panel);
            assert_readable(&format!("{name} secondary text on canvas"), p.muted, p.canvas);
            assert_readable(&format!("{name} secondary text on panel"), p.muted, p.panel);
            assert_readable(&format!("{name} input text"), p.ink, p.input);
            assert_readable(&format!("{name} input placeholder"), p.muted, p.input);
            assert_readable(&format!("{name} selected navigation"), p.nav_selected_text, p.nav_selected_bg);
            assert_readable(&format!("{name} success badge"), p.success, p.success_bg);
            assert_readable(&format!("{name} warning text"), p.warning, p.panel);
            assert_readable(&format!("{name} danger text"), p.danger, p.panel);
            assert_readable(&format!("{name} danger hover"), p.danger, p.danger_hover);
            assert_readable(&format!("{name} danger active"), p.danger, p.danger_active);
            assert_readable(&format!("{name} disabled button"), p.disabled_text, p.disabled_bg);
            assert_readable(&format!("{name} primary button"), p.on_primary, p.primary);
            assert_readable(&format!("{name} danger button"), p.on_primary, p.danger_button);
        }
    }

    #[test]
    fn both_eframe_themes_are_customized() {
        let ctx = egui::Context::default();
        apply_visuals(&ctx);
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            ctx.set_theme(theme);
            let p = Palette::for_theme(theme);
            let visuals = ctx.style().visuals.clone();
            assert_eq!(visuals.override_text_color, Some(p.ink));
            assert_eq!(visuals.panel_fill, p.canvas);
            assert_eq!(visuals.extreme_bg_color, p.input);
            assert_eq!(visuals.widgets.inactive.fg_stroke.color, p.ink);
            assert_eq!(visuals.widgets.noninteractive.fg_stroke.color, p.muted);
        }
    }
}
