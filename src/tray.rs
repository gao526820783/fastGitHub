//! 系统托盘图标（Windows Shell_NotifyIcon，裸 FFI，无第三方依赖）
//! 独立线程 + 隐藏消息窗口：加速开启时显示彩色图标，关闭时显示灰色图标
//! 左键切换窗口显示，右键菜单：显示窗口 / 隐藏窗口 / 退出
#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::icon;

type Hwnd = isize;
type Hicon = isize;
type Hmenu = isize;
type Hinstance = isize;
type Hdc = isize;
type Hgdiobj = isize;
type Lresult = isize;
type Wparam = usize;
type Lparam = isize;

#[repr(C)]
struct WNDCLASSEXW {
    cbSize: u32,
    style: u32,
    lpfnWndProc: Option<unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult>,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: Hinstance,
    hIcon: isize,
    hCursor: isize,
    hbrBackground: isize,
    lpszMenuName: *const u16,
    lpszClassName: *const u16,
    hIconSm: isize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct MSG {
    hwnd: Hwnd,
    message: u32,
    wParam: Wparam,
    lParam: Lparam,
    time: u32,
    pt: POINT,
}

#[repr(C)]
#[derive(Default)]
struct BITMAPINFOHEADER {
    biSize: u32,
    biWidth: i32,
    biHeight: i32,
    biPlanes: u16,
    biBitCount: u16,
    biCompression: u32,
    biSizeImage: u32,
    biXPelsPerMeter: i32,
    biYPelsPerMeter: i32,
    biClrUsed: u32,
    biClrImportant: u32,
}

#[repr(C)]
#[derive(Default)]
struct BITMAPINFO {
    bmiHeader: BITMAPINFOHEADER,
    bmiColors: [u32; 3],
}

#[repr(C)]
struct ICONINFO {
    fIcon: i32,
    xHotspot: u32,
    yHotspot: u32,
    hbmMask: Hgdiobj,
    hbmColor: Hgdiobj,
}

#[repr(C)]
struct NOTIFYICONDATAW {
    cbSize: u32,
    hWnd: Hwnd,
    uID: u32,
    uFlags: u32,
    uCallbackMessage: u32,
    hIcon: Hicon,
    szTip: [u16; 128],
    dwState: u32,
    dwStateMask: u32,
    szInfo: [u16; 256],
    uVersion: u32,
    szInfoTitle: [u16; 64],
    dwInfoFlags: u32,
    guidItem: [u8; 16],
    hBalloonIcon: Hicon,
}

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const WM_APP: u32 = 0x8000;
const TRAY_CALLBACK: u32 = WM_APP + 1;
const TRAY_WAKE: u32 = WM_APP + 2;
/// 其他进程重复启动时发来的消息：让已有实例自己把窗口显示出来
const TRAY_ACTIVATE: u32 = WM_APP + 3;
/// 托盘消息窗口的类名，重复启动的进程靠它找到已有实例
const TRAY_CLASS: &str = "GitHubAcceleratorTray";
/// winit 创建的主窗口类名（实测值）；托盘线程靠“类名 + 标题”定位主窗口
const MAIN_WINDOW_CLASS: &str = "Window Class";
const SW_HIDE: i32 = 0;
const SW_RESTORE: i32 = 9;
const WM_CLOSE: u32 = 0x0010;
const WM_DESTROY: u32 = 0x0002;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const HWND_MESSAGE: Hwnd = -3;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;
const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const BI_RGB: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;
const ID_SHOW: usize = 1;
const ID_HIDE: usize = 2;
const ID_QUIT: usize = 3;

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(wc: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(
        ex_style: u32, class: *const u16, title: *const u16, style: u32,
        x: i32, y: i32, width: i32, height: i32, parent: Hwnd, menu: Hmenu,
        instance: Hinstance, param: *mut c_void,
    ) -> Hwnd;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
    fn GetMessageW(msg: *mut MSG, hwnd: Hwnd, filter_min: u32, filter_max: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> Lresult;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    fn ShowWindow(hwnd: Hwnd, command: i32) -> i32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
    fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    fn CreatePopupMenu() -> Hmenu;
    fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(
        menu: Hmenu, flags: u32, x: i32, y: i32, reserved: i32,
        hwnd: Hwnd, rect: *const c_void,
    ) -> i32;
    fn DestroyMenu(menu: Hmenu) -> i32;
    fn GetCursorPos(point: *mut POINT) -> i32;
    fn GetDC(hwnd: Hwnd) -> Hdc;
    fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
    fn LoadCursorW(instance: Hinstance, cursor: *const u16) -> isize;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *const NOTIFYICONDATAW) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateDIBSection(
        hdc: Hdc, info: *const BITMAPINFO, usage: u32, bits: *mut *mut c_void,
        section: isize, offset: u32,
    ) -> Hgdiobj;
    fn CreateBitmap(width: i32, height: i32, planes: u32, bpp: u32, bits: *const c_void) -> Hgdiobj;
    fn DeleteObject(object: Hgdiobj) -> i32;
    fn CreateIconIndirect(info: *const ICONINFO) -> Hicon;
    fn DestroyIcon(icon: Hicon) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Hinstance;
}

enum Cmd {
    SetActive(bool),
    Shutdown,
}

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);

/// 主窗口句柄：窗口隐藏后界面线程不再处理事件，显隐只能由托盘线程直接操作
fn main_window() -> Hwnd {
    unsafe {
        let class = wide(MAIN_WINDOW_CLASS);
        let title = wide(crate::WINDOW_TITLE);
        FindWindowW(class.as_ptr(), title.as_ptr())
    }
}

/// 把主窗口显示出来并提到前台；重复启动的进程也用它兜底唤起窗口
pub fn show_main_window() -> bool {
    let hwnd = main_window();
    if hwnd == 0 {
        return false;
    }
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    true
}

unsafe fn hide_main_window() {
    let hwnd = main_window();
    if hwnd != 0 {
        ShowWindow(hwnd, SW_HIDE);
    }
}

/// 标题栏“最小化”按钮入口：隐藏窗口到托盘，进程与托盘图标继续存活。
/// 隐藏后界面线程不再绘制，恢复只能靠托盘线程，与右键菜单“隐藏窗口”是同一条路径。
/// 托盘不可用时返回 false：此时隐藏窗口会让用户失去唯一的入口。
pub fn minimize_to_tray() -> bool {
    if TRAY_HWND.load(Ordering::SeqCst) == 0 {
        return false;
    }
    let hwnd = main_window();
    if hwnd == 0 {
        return false;
    }
    unsafe { ShowWindow(hwnd, SW_HIDE) };
    true
}

unsafe fn toggle_main_window() {
    let hwnd = main_window();
    if hwnd == 0 {
        return;
    }
    if IsWindowVisible(hwnd) != 0 {
        ShowWindow(hwnd, SW_HIDE);
    } else {
        show_main_window();
    }
}

unsafe fn quit_main_window() {
    // 隐藏状态下界面线程不处理 WM_CLOSE，退出流程（还原代理配置、摘托盘图标）就不会执行，
    // 所以先显示再关
    let hwnd = main_window();
    if hwnd != 0 {
        ShowWindow(hwnd, SW_RESTORE);
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
}

pub struct Tray {
    tx: Sender<Cmd>,
    done: Arc<AtomicBool>,
}

impl Tray {
    /// 在独立线程里建消息窗口并挂上托盘图标。
    /// 建不起来时返回 None，界面据此禁用“最小化到托盘”。
    pub fn spawn() -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<bool>();
        let done = Arc::new(AtomicBool::new(false));
        let done_bg = done.clone();
        std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || unsafe { run(rx, ready_tx, done_bg) })
            .ok()?;
        // 等托盘线程确认消息窗口建好再返回：否则界面以为托盘可用，
        // 实际图标永远出不来，窗口却已经被隐藏。
        match ready_rx.recv_timeout(Duration::from_millis(2000)) {
            Ok(true) => Some(Tray { tx, done }),
            _ => None,
        }
    }

    /// 加速开关变化时切换彩色/灰色图标和提示文字
    pub fn set_active(&self, active: bool) {
        if self.tx.send(Cmd::SetActive(active)).is_ok() {
            let hwnd = TRAY_HWND.load(Ordering::SeqCst);
            if hwnd != 0 {
                unsafe { PostMessageW(hwnd, TRAY_WAKE, 0, 0); }
            }
        }
    }

    /// 程序退出前移除图标，避免留下无法点击的幽灵图标
    pub fn shutdown(&self) {
        let _ = self.tx.send(Cmd::Shutdown);
        let hwnd = TRAY_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe { PostMessageW(hwnd, TRAY_WAKE, 0, 0); }
        }
        // 等托盘线程真正摘掉图标再退出：进程先退会留下点不动的幽灵图标
        for _ in 0..40 {
            if self.done.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// 重复启动时由新进程调用：通知已有实例显示窗口。
/// 托盘窗口不存在（托盘创建失败）时返回 false，由调用方直接唤起主窗口。
pub fn activate_existing() -> bool {
    unsafe {
        // 托盘窗口的类名和标题同名；实测用 HWND_MESSAGE 作父窗口查找找不到它，按类名+标题查才稳
        let name = wide(TRAY_CLASS);
        let hwnd = FindWindowW(name.as_ptr(), name.as_ptr());
        hwnd != 0 && PostMessageW(hwnd, TRAY_ACTIVATE, 0, 0) != 0
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn make_icon(size: i32, active: bool) -> Hicon {
    let pixels = icon::premultiplied_bgra(size as u32, active);
    let hdc = GetDC(0);
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = size;
    info.bmiHeader.biHeight = -size; // 自上而下
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let color = CreateDIBSection(hdc, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
    if color == 0 || bits.is_null() {
        ReleaseDC(0, hdc);
        return 0;
    }
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
    // 掩码全 0 表示不透明，透明区域由 alpha 通道决定
    let mask = CreateBitmap(size, size, 1, 1, std::ptr::null());
    let icon_info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let hicon = CreateIconIndirect(&icon_info);
    DeleteObject(mask);
    DeleteObject(color);
    ReleaseDC(0, hdc);
    hicon
}

unsafe fn notify(hwnd: Hwnd, message: u32, icon: Hicon, tip: &str) {
    let mut data: NOTIFYICONDATAW = std::mem::zeroed();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = TRAY_CALLBACK;
    data.hIcon = icon;
    let tip = wide(tip);
    let len = tip.len().min(data.szTip.len());
    data.szTip[..len].copy_from_slice(&tip[..len]);
    Shell_NotifyIconW(message, &data);
}

unsafe fn show_menu(hwnd: Hwnd) {
    let menu = CreatePopupMenu();
    if menu == 0 {
        return;
    }
    let items = [(ID_SHOW, "显示窗口"), (ID_HIDE, "隐藏窗口")];
    for (id, text) in items {
        let text = wide(text);
        AppendMenuW(menu, MF_STRING, id, text.as_ptr());
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    let quit = wide("退出");
    AppendMenuW(menu, MF_STRING, ID_QUIT, quit.as_ptr());

    let mut point = POINT::default();
    GetCursorPos(&mut point);
    // 不把窗口设到前台的话，菜单点完后不会自动消失
    SetForegroundWindow(hwnd);
    let picked = TrackPopupMenu(
        menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, point.x, point.y, 0, hwnd, std::ptr::null(),
    );
    PostMessageW(hwnd, 0, 0, 0);
    DestroyMenu(menu);
    match picked as usize {
        ID_SHOW => { show_main_window(); }
        ID_HIDE => hide_main_window(),
        ID_QUIT => quit_main_window(),
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult {
    match msg {
        TRAY_CALLBACK => {
            match (lparam as u32) & 0xFFFF {
                WM_LBUTTONUP => toggle_main_window(),
                WM_RBUTTONUP => show_menu(hwnd),
                _ => {}
            }
            0
        }
        TRAY_ACTIVATE => {
            show_main_window();
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn run(rx: Receiver<Cmd>, ready: Sender<bool>, done: Arc<AtomicBool>) {
    let class = wide(TRAY_CLASS);
    let instance = GetModuleHandleW(std::ptr::null());
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: 0,
        hCursor: LoadCursorW(0, 32512 as *const u16),
        hbrBackground: 0,
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
        hIconSm: 0,
    };
    RegisterClassExW(&wc);
    let hwnd = CreateWindowExW(
        0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0,
        HWND_MESSAGE, 0, instance, std::ptr::null_mut(),
    );
    if hwnd == 0 {
        let _ = ready.send(false);
        done.store(true, Ordering::SeqCst);
        return;
    }
    TRAY_HWND.store(hwnd, Ordering::SeqCst);
    let _ = ready.send(true);

    let mut active: Option<bool> = None;
    let mut icon: Hicon = 0;
    let mut added = false;

    loop {
        // 先处理外部命令，再进消息循环（命令会通过 TRAY_WAKE 唤醒阻塞的 GetMessage）
        let mut shutdown = false;
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Cmd::SetActive(state) => {
                    if active == Some(state) {
                        continue;
                    }
                    active = Some(state);
                    let new_icon = make_icon(32, state);
                    let tip = if state { "GitHub 加速助手 · 加速已开启" } else { "GitHub 加速助手 · 加速未开启" };
                    if added {
                        notify(hwnd, NIM_MODIFY, new_icon, tip);
                        DestroyIcon(icon);
                    } else {
                        notify(hwnd, NIM_ADD, new_icon, tip);
                        added = true;
                    }
                    icon = new_icon;
                }
                Cmd::Shutdown => shutdown = true,
            }
        }
        if shutdown {
            break;
        }

        let mut msg: MSG = std::mem::zeroed();
        let got = GetMessageW(&mut msg, 0, 0, 0);
        if got <= 0 {
            break;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    if added {
        notify(hwnd, NIM_DELETE, 0, "");
    }
    DestroyIcon(icon);
    TRAY_HWND.store(0, Ordering::SeqCst);
    done.store(true, Ordering::SeqCst);
}
