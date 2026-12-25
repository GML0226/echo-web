//! 仪式卡片小窗的 Win32 部分（复用 S1 的做法：CBT 钩子在创建时子类化）。
//!
//! - 保留 winit 的标准边框样式（WS_CAPTION），`WM_NCCALCSIZE` 把非客户区全部去掉：这样 DWM 照常画
//!   阴影，Win11 上再用 `DWMWCP_ROUND` 得到系统圆角（DWM 圆角半径固定约 8px，见 spikes.md S6）；
//! - `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`：不在任务栏 / Alt+Tab 出现，点击也不抢焦点；
//!   `WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`，所有 `SetWindowPos` 都加 `SWP_NOACTIVATE`；
//! - 尺寸 / 位置由我们决定（主显示器工作区右下角，按该显示器 DPI 换算），在 `WM_WINDOWPOSCHANGING` 里强制；
//! - 淡入上移 / 淡出：`WS_EX_LAYERED` + `SetLayeredWindowAttributes(LWA_ALPHA)`，配合移动窗口位置。
//! - 悬停：`WM_MOUSEMOVE` + `TrackMouseEvent(TME_LEAVE)` / `WM_MOUSELEAVE`（与 Slint 的命中无关，最可靠）。

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::Rc;

use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
use slint::winit_030::winit::window::WindowAttributes;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CARD_CLASS_NAME: &str = "Echo.UI.Card";
const SUBCLASS_ID: usize = 0x4543_4344; // "ECCD"
/// windows-sys 把它放在没有开启的 Controls feature 里
const WM_MOUSELEAVE: u32 = 0x02A3;
/// 卡片的逻辑尺寸（DESIGN 11.6）
pub const CARD_W: i32 = 360;
pub const CARD_H: i32 = 420;
/// 距工作区边缘的逻辑像素
const MARGIN: i32 = 20;
/// 淡入时从下方多少逻辑像素上移
const RISE: i32 = 16;

type HoverFn = Rc<dyn Fn(bool)>;

struct State {
    hwnd: Cell<HWND>,
    hook: Cell<HHOOK>,
    /// 目标矩形（物理像素）：x, y, w, h
    rect: Cell<(i32, i32, i32, i32)>,
    /// 当前垂直偏移（动画用，物理像素）
    offset: Cell<i32>,
    scale: Cell<f64>,
    hovered: Cell<bool>,
    border: Cell<u32>,
    on_hover: RefCell<Option<HoverFn>>,
    /// 上一帧的 (alpha, offset)，没变化就不调用 Win32
    last: Cell<(u8, i32)>,
}

thread_local! {
    static STATE: State = State {
        hwnd: Cell::new(null_mut()),
        hook: Cell::new(null_mut()),
        rect: Cell::new((0, 0, CARD_W, CARD_H)),
        offset: Cell::new(0),
        scale: Cell::new(1.0),
        hovered: Cell::new(false),
        border: Cell::new(u32::MAX),
        on_hover: RefCell::new(None),
        last: Cell::new((0, i32::MIN)),
    };
}

/// 主显示器工作区右下角的目标矩形（物理像素）和缩放比例。
fn plan() -> ((i32, i32, i32, i32), f64) {
    // SAFETY: 只读查询；失败时用默认值
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let work = if GetMonitorInfoW(mon, &mut mi) != 0 {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 720,
            }
        };
        let (mut dx, mut dy) = (96u32, 96u32);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) != 0 {
            dx = 96;
        }
        let s = f64::from(dx.max(96)) / 96.0;
        let px = |v: i32| (f64::from(v) * s).round() as i32;
        let (w, h, m) = (px(CARD_W), px(CARD_H), px(MARGIN));
        ((work.right - m - w, work.bottom - m - h, w, h), s)
    }
}

/// 在创建窗口前调用：算好位置、装 CBT 钩子。返回给 `BackendSelector` 的属性钩子。
pub fn prepare() -> impl Fn(WindowAttributes) -> WindowAttributes + 'static {
    let (rect, scale) = plan();
    STATE.with(|s| {
        s.rect.set(rect);
        s.scale.set(scale);
        s.offset.set(rise_px());
        // SAFETY: 线程级钩子，回调在本线程执行
        let hook =
            unsafe { SetWindowsHookExW(WH_CBT, Some(cbt_proc), null_mut(), GetCurrentThreadId()) };
        s.hook.set(hook);
    });
    move |attrs| {
        attrs
            .with_class_name(CARD_CLASS_NAME)
            .with_skip_taskbar(true)
            .with_active(false)
            .with_resizable(false)
            .with_position(PhysicalPosition::new(rect.0, rect.1 + rise_px()))
    }
}

fn rise_px() -> i32 {
    STATE.with(|s| (f64::from(RISE) * s.scale.get()).round() as i32)
}

/// 鼠标进入 / 离开卡片时回调。
pub fn on_hover(f: impl Fn(bool) + 'static) {
    STATE.with(|s| *s.on_hover.borrow_mut() = Some(Rc::new(f)));
}

/// DWM 边框颜色（Win11；COLORREF = 0x00BBGGRR）。窗口创建后也可以调用。
pub fn set_border_color(rgb: (u8, u8, u8)) {
    let c = u32::from(rgb.0) | (u32::from(rgb.1) << 8) | (u32::from(rgb.2) << 16);
    STATE.with(|s| s.border.set(c));
    if let Some(h) = hwnd() {
        // SAFETY: 4 字节 COLORREF；Win10 不支持时返回错误，忽略
        unsafe { apply_border(h, c) };
    }
}

fn hwnd() -> Option<HWND> {
    let h = STATE.with(|s| s.hwnd.get());
    (!h.is_null()).then_some(h)
}

/// 动画的一帧：`alpha` 0–1，`rise` 0–1（1 = 位于下方 RISE 处）。
pub fn set_frame(alpha: f64, rise: f64) {
    let Some(h) = hwnd() else { return };
    let off = (f64::from(rise_px()) * rise.clamp(0.0, 1.0)).round() as i32;
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    if STATE.with(|s| s.last.replace((a, off))) == (a, off) {
        return;
    }
    STATE.with(|s| s.offset.set(off));
    let (x, y, _, _) = STATE.with(|s| s.rect.get());
    // SAFETY: 本线程的窗口
    unsafe {
        SetLayeredWindowAttributes(h, 0, a, LWA_ALPHA);
        SetWindowPos(
            h,
            HWND_TOPMOST,
            x,
            y + off,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

unsafe fn apply_border(h: HWND, c: u32) {
    if c == u32::MAX {
        return;
    }
    // SAFETY: 见调用方
    unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR as u32,
            (&raw const c).cast::<c_void>(),
            4,
        );
    }
}

fn unhook() {
    STATE.with(|s| {
        let hook = s.hook.replace(null_mut());
        if !hook.is_null() {
            // SAFETY: 钩子由本线程安装
            unsafe { UnhookWindowsHookEx(hook) };
        }
    });
}

unsafe extern "system" fn cbt_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: 按钩子约定转发
    let next = unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) };
    if i64::from(code) == i64::from(HCBT_CREATEWND) {
        let h = wparam as HWND;
        let mut buf = [0u16; 64];
        // SAFETY: 缓冲区长度正确
        let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
        if String::from_utf16_lossy(&buf[..n.max(0) as usize]) == CARD_CLASS_NAME
            && hwnd().is_none()
        {
            STATE.with(|s| s.hwnd.set(h));
            // SAFETY: 窗口正在本线程创建
            unsafe { SetWindowSubclass(h, Some(subclass_proc), SUBCLASS_ID, 0) };
            unhook();
        }
    }
    next
}

unsafe fn on_created(h: HWND) {
    // SAFETY: 本线程的窗口；DWM 属性在旧系统上失败无副作用
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let add = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST) as isize;
        SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | add) & !(WS_EX_APPWINDOW as isize));
        // 先完全透明，由淡入动画显示
        SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast::<c_void>(),
            4,
        );
        apply_border(h, STATE.with(|s| s.border.get()));
    }
}

fn set_hover(v: bool) {
    let changed = STATE.with(|s| s.hovered.replace(v) != v);
    if !changed {
        return;
    }
    if let Some(f) = STATE.with(|s| s.on_hover.borrow().clone()) {
        // 不在窗口过程里重入 Slint
        slint::Timer::single_shot(std::time::Duration::ZERO, move || f(v));
    }
}

unsafe extern "system" fn subclass_proc(
    h: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: 窗口过程；各消息的 lparam 含义由系统保证
    unsafe {
        match msg {
            // 整个窗口都是客户区（阴影和圆角由 DWM 画）
            WM_NCCALCSIZE if wparam != 0 => return 0,
            WM_NCHITTEST => return HTCLIENT as LRESULT,
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_NCACTIVATE => return DefSubclassProc(h, msg, wparam, -1),
            WM_MOUSEMOVE => {
                if !STATE.with(|s| s.hovered.get()) {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: h,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                }
                set_hover(true);
            }
            WM_MOUSELEAVE => set_hover(false),
            WM_WINDOWPOSCHANGING => {
                let wp = &mut *(lparam as *mut WINDOWPOS);
                let (x, y, w, hh) = STATE.with(|s| s.rect.get());
                let off = STATE.with(|s| s.offset.get());
                wp.x = x;
                wp.y = y + off;
                wp.cx = w;
                wp.cy = hh;
                wp.flags &= !(SWP_NOMOVE | SWP_NOSIZE);
                wp.flags |= SWP_NOACTIVATE;
            }
            // 卡片固定在主显示器上，不跟随 DPI 建议矩形（WINDOWPOSCHANGING 会改回目标尺寸）
            WM_CREATE => {
                let r = DefSubclassProc(h, msg, wparam, lparam);
                on_created(h);
                return r;
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(h, Some(subclass_proc), SUBCLASS_ID);
                STATE.with(|s| s.hwnd.set(null_mut()));
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wparam, lparam)
    }
}
