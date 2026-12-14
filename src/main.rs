//! GitHub 加速助手 - 主入口（原生 GUI，无控制台/无浏览器/无 HTTP 服务）
// Windows 下使用 windows 子系统，不弹出命令行窗口
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod api;
mod browser;
mod git;
mod gitproxy;
mod hosts;
mod icon;
mod mcp;
mod mitm;
mod network;
mod proxy;
mod ssh;
mod tray;
mod utils;
mod wrappers;
mod ui;

use std::process::Command;

const PROXY_PORT: u16 = 17891;
/// 浮窗与屏幕边缘的间距（逻辑像素）
const SCREEN_MARGIN: f32 = 16.0;
/// 窗口标题；托盘线程按“类名 + 标题”定位主窗口
pub const WINDOW_TITLE: &str = "GitHub 加速助手";

#[derive(Clone, Copy)]
struct WindowMetrics {
    initial: [f32; 2],
    minimum: [f32; 2],
    position: Option<[f32; 2]>,
}

/// 迷你浮窗：宽度固定，高度首帧给个估计值，界面会按内容自动校正。
/// 位置默认贴在主屏工作区右上角，符合“桌面小部件”的直觉。
fn window_metrics() -> WindowMetrics {
    let fallback = WindowMetrics {
        initial: [ui::MINI_W, ui::MINI_INITIAL_H],
        minimum: [ui::MINI_W, ui::MINI_MIN_H],
        position: None,
    };

    #[cfg(windows)]
    {
        if let Some(metrics) = windows_work_area_metrics() {
            return metrics;
        }
    }
    fallback
}

#[cfg(windows)]
fn windows_work_area_metrics() -> Option<WindowMetrics> {
    use std::ffi::c_void;

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: usize, data: *mut c_void, flags: u32) -> i32;
        fn GetDpiForSystem() -> u32;
        fn SetProcessDpiAwarenessContext(context: *mut c_void) -> i32;
    }

    unsafe {
        // PER_MONITOR_AWARE_V2 = -4。提前设置可让工作区和 DPI 使用同一套物理像素；
        // winit 之后再次设置同一上下文不会改变这里取得的坐标。
        let _ = SetProcessDpiAwarenessContext(-4isize as *mut c_void);
        let mut rect = std::mem::zeroed::<Rect>();
        // SPI_GETWORKAREA = 0x0030
        if SystemParametersInfoW(0x0030, 0, &mut rect as *mut Rect as *mut c_void, 0) == 0 {
            return None;
        }
        let dpi = GetDpiForSystem().max(96) as f32;
        let scale = dpi / 96.0;
        let work_w = (rect.right - rect.left).max(1) as f32 / scale;
        let work_h = (rect.bottom - rect.top).max(1) as f32 / scale;

        // 给标题栏、边框和任务栏留余量；极小的逻辑工作区允许进一步缩小最小窗口。
        let avail_w = (work_w - 24.0).max(320.0);
        let avail_h = (work_h - 48.0).max(260.0);
        let min_w = ui::MINI_W.min(avail_w);
        let min_h = ui::MINI_MIN_H.min(avail_h);
        let x = (rect.right as f32 / scale - ui::MINI_W - SCREEN_MARGIN).max(0.0);
        let y = (rect.top as f32 / scale + SCREEN_MARGIN).max(0.0);
        Some(WindowMetrics {
            initial: [ui::MINI_W.min(avail_w).max(min_w), ui::MINI_INITIAL_H.min(avail_h).max(min_h)],
            minimum: [min_w, min_h],
            position: Some([x, y]),
        })
    }
}

/// 单实例保护：已有实例在运行时，唤起它的窗口后让新进程直接退出。
/// 返回 true 表示当前进程是唯一实例，可以继续启动。
#[cfg(windows)]
fn acquire_single_instance() -> bool {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attributes: *mut c_void, owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    const ERROR_ALREADY_EXISTS: u32 = 183;

    let name: Vec<u16> = "GitHubAcceleratorSingleInstance"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // 句柄故意不关闭：进程结束前一直持有，命名互斥量才能一直生效
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if !handle.is_null() && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return true;
    }

    // 已有实例：优先让它的托盘线程显示窗口；托盘窗口不存在时直接唤起主窗口
    let activated = tray::activate_existing() || tray::show_main_window();

    // 互斥量创建失败（权限不足等）不等于“已有实例”：旧实现会把新进程静默退出，
    // 用户既看不到窗口也看不到报错。这里以“能否唤起已有窗口”为准，唤不起来就照常启动。
    if handle.is_null() {
        return !activated;
    }
    false
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // 状态目录与安装目录分离后，旧版本留在安装目录里的恢复快照要搬过来，
    // 否则用户会失去“关闭并恢复原配置”的依据。
    utils::migrate_state_dir();

    // MCP stdio 模式：由客户端通过管道拉起，必须先于提权和单实例检查。
    // 提权会断开 stdin/stdout 管道；单实例会把第二次启动（GUI 正在运行时）直接拦掉。
    if args.iter().any(|a| a == "--mcp") {
        // gitproxy_enable / enable_all 依赖本地代理已监听，这里与 GUI 模式保持一致。
        // 启动失败不能丢：api 层会真实探测端口，失败时不会把 Git / PAC 指向死端口。
        let _ = gitproxy::start(PROXY_PORT);
        mcp::serve();
        // MCP 客户端断开后进程退出，PAC / Git 代理 / MITM 必须随之还原，
        // 否则系统会一直指向已经消失的本地服务。
        api::restore_on_exit();
        return;
    }

    // 卸载清理模式：由安装包卸载时调用，必须在提权和单实例检查之前。
    // 完整恢复 hosts（含加速块）/ 根证书 / git 代理 / 注册表 PAC / SSH 443，
    // 避免卸载后 hosts 指向 127.0.0.1 但 nginx 已被删除导致断网。
    // 清理失败时返回非零退出码，卸载器据此保留 nginx 运行文件。
    if args.iter().any(|a| a == "--cleanup") {
        let result = api::cleanup_for_uninstall();
        std::process::exit(if result.ok { 0 } else { 1 });
    }

    // 默认不提权：智能代理等核心功能无需管理员权限，避免每次启动都弹 UAC。
    // 仅当显式传 --elevate 且当前不是管理员时，才通过 UAC 重新启动自身。
    #[cfg(windows)]
    if args.iter().any(|a| a == "--elevate")
        && !args.iter().any(|a| a == "--elevated" || a == "--no-elevate")
        && !utils::is_admin()
        && elevate(&args)
    {
        return;
    }

    // 单实例：已有实例在运行时只唤起它的窗口，避免多开抢代理端口、托盘出现重复图标
    #[cfg(windows)]
    if !acquire_single_instance() {
        return;
    }

    // 启动 Git 专用智能代理（后台线程，随窗口生命周期运行）
    // 启动失败（端口被占用等）必须交给界面展示，否则 UI 仍会把 git 指向一个死端口
    let proxy_error = gitproxy::start(PROXY_PORT).err();

    // 启动原生窗口界面：无边框圆角浮窗，始终置顶
    let metrics = window_metrics();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size(metrics.initial)
        .with_min_inner_size(metrics.minimum)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_clamp_size_to_monitor_size(true)
        .with_title(WINDOW_TITLE)
        .with_resizable(true);
    if let Some(position) = metrics.position {
        viewport = viewport.with_position(position);
    }
    // 窗口图标用彩色版本；托盘图标才会按开关状态在彩色/灰色间切换
    let icon_rgba = icon::rgba(64, true);
    viewport = viewport.with_icon(eframe::egui::IconData {
        rgba: icon_rgba,
        width: 64,
        height: 64,
    });
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    // 托盘图标要早于窗口创建，界面一出现就能在通知区看到状态
    let tray = tray::Tray::spawn();
    let _ = eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, proxy_error, tray)))),
    );
}

/// 通过 PowerShell 以管理员身份重新启动自身
#[cfg(windows)]
fn elevate(args: &[String]) -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe_path = exe.to_string_lossy().to_string();
    let mut pass_through: Vec<String> = vec!["--elevated".to_string()];
    pass_through.extend_from_slice(&args[1..]);
    let arg_str = pass_through
        .iter()
        .map(|a| format!("'{}'", a.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    let ps = format!(
        "Start-Process -FilePath '{}' -ArgumentList @({}) -Verb RunAs -WindowStyle Normal",
        exe_path.replace('\'', "''"),
        arg_str
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", &ps]);
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    match cmd.status() {
        Ok(s) => s.success(),
        Err(_) => false,
    }
}
