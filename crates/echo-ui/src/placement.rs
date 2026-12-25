//! 窗口几何（S1）：缩放边框尺寸、默认位置、保存 / 恢复上次的位置。
//!
//! 约定：所有矩形都是**外框**（GetWindowRect 意义上的窗口矩形，含左右下三边不可见的缩放边框），
//! 屏幕坐标、物理像素。客户区 = 外框去掉左右各 `frame.x`、底部 `frame.y`；顶部没有非客户区
//! （WM_NCCALCSIZE 把标题栏并进了客户区）。

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromRect,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowPlacement, IsIconic, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME,
    SW_SHOWMAXIMIZED, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};

use crate::ui_state::WindowState;

/// 默认客户区尺寸（逻辑像素），DESIGN.md §5。
pub const DEFAULT_SIZE: (i32, i32) = (1200, 780);
/// 最小客户区尺寸（逻辑像素）。
pub const MIN_SIZE: (i32, i32) = (960, 640);
/// 标题栏高度与标题栏按钮宽度（逻辑像素），与 `Theme.titlebar-height` / `caption-button-width` 一致。
pub const CAPTION_HEIGHT: i32 = 40;
pub const CAPTION_BUTTON_WIDTH: i32 = 46;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn from_win(r: &RECT) -> Self {
        Rect {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        }
    }

    pub fn to_win(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    pub fn offset(self, dx: i32, dy: i32) -> Self {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    /// 左右各扩 `dx`，上扩 `top`，下扩 `bottom`。
    pub fn inflate(self, dx: i32, top: i32, bottom: i32) -> Self {
        Rect {
            x: self.x - dx,
            y: self.y - top,
            w: self.w + 2 * dx,
            h: self.h + top + bottom,
        }
    }
}

/// 不可见缩放边框的厚度（物理像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
}

/// 启动时要放置的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// 还原状态的外框
    pub normal: Rect,
    pub maximized: bool,
}

pub fn frame(dpi: u32) -> Frame {
    // SAFETY: 纯查询
    unsafe {
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        Frame {
            x: GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad,
            y: GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad,
        }
    }
}

/// 逻辑像素 → 物理像素（四舍五入）。
pub fn scale(v: i32, dpi: u32) -> i32 {
    ((i64::from(v) * i64::from(dpi) + 48) / 96) as i32
}

/// 客户区尺寸 → 外框尺寸。
pub fn outer_size(client: (i32, i32), f: Frame) -> (i32, i32) {
    (client.0 + 2 * f.x, client.1 + f.y)
}

/// 最小外框尺寸（物理像素）。
pub fn min_outer_size(dpi: u32) -> (i32, i32) {
    outer_size((scale(MIN_SIZE.0, dpi), scale(MIN_SIZE.1, dpi)), frame(dpi))
}

/// 把矩形放进区域：比区域大就缩小，越界就平移回来。
pub fn fit_into(r: Rect, area: Rect) -> Rect {
    let w = r.w.min(area.w);
    let h = r.h.min(area.h);
    Rect {
        x: r.x.clamp(area.x, area.x + area.w - w),
        y: r.y.clamp(area.y, area.y + area.h - h),
        w,
        h,
    }
}

/// 外框允许占据的区域：工作区，左右下三边再放宽不可见边框（贴边的窗口外框本来就会超出工作区）。
fn allowed_area(work: Rect, f: Frame) -> Rect {
    work.inflate(f.x, 0, f.y)
}

pub struct MonitorInfo {
    pub monitor: Rect,
    pub work: Rect,
    pub dpi: u32,
}

pub fn monitor_info(mon: HMONITOR) -> Option<MonitorInfo> {
    if mon.is_null() {
        return None;
    }
    // SAFETY: MONITORINFO 全零合法；cbSize 已设置
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return None;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) < 0 {
            dx = 96;
        }
        Some(MonitorInfo {
            monitor: Rect::from_win(&mi.rcMonitor),
            work: Rect::from_win(&mi.rcWork),
            dpi: dx.max(96),
        })
    }
}

/// 最大化时的外框：工作区四边各外扩缩放边框（和系统最大化的窗口矩形一致）。
pub fn maximized_rect(normal: Rect) -> Rect {
    // SAFETY: 纯查询
    let mon = unsafe { MonitorFromRect(&normal.to_win(), MONITOR_DEFAULTTONEAREST) };
    match monitor_info(mon) {
        Some(m) => {
            let f = frame(m.dpi);
            m.work.inflate(f.x, f.y, f.y)
        }
        None => normal,
    }
}

/// 决定启动位置：优先用上次保存的，失效（显示器已拔掉等）时用默认位置。
pub fn plan(saved: Option<WindowState>) -> Placement {
    saved
        .filter(WindowState::is_sane)
        .and_then(restore)
        .unwrap_or_else(default_placement)
}

fn restore(s: WindowState) -> Option<Placement> {
    let r = Rect {
        x: s.x,
        y: s.y,
        w: s.width,
        h: s.height,
    };
    // SAFETY: 纯查询
    let mon = unsafe { MonitorFromRect(&r.to_win(), MONITOR_DEFAULTTONULL) };
    let m = monitor_info(mon)?;
    let (mut w, mut h) = (r.w, r.h);
    if s.dpi >= 48 && s.dpi != m.dpi {
        // 显示器缩放变了：保持相同的逻辑尺寸
        w = (i64::from(w) * i64::from(m.dpi) / i64::from(s.dpi)) as i32;
        h = (i64::from(h) * i64::from(m.dpi) / i64::from(s.dpi)) as i32;
    }
    let min = min_outer_size(m.dpi);
    let r = Rect {
        x: r.x,
        y: r.y,
        w: w.max(min.0),
        h: h.max(min.1),
    };
    let normal = fit_into(r, allowed_area(m.work, frame(m.dpi)));
    Some(Placement {
        normal,
        maximized: s.maximized,
    })
}

/// 默认位置：鼠标所在显示器的工作区居中，1200×780（逻辑像素）。
pub fn default_placement() -> Placement {
    // SAFETY: 纯查询
    let mon = unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY)
    };
    let Some(m) = monitor_info(mon) else {
        let (w, h) = outer_size(DEFAULT_SIZE, frame(96));
        return Placement {
            normal: Rect {
                x: 100,
                y: 100,
                w,
                h,
            },
            maximized: false,
        };
    };
    let f = frame(m.dpi);
    let (w, h) = outer_size(
        (scale(DEFAULT_SIZE.0, m.dpi), scale(DEFAULT_SIZE.1, m.dpi)),
        f,
    );
    let r = Rect {
        x: m.work.x + (m.work.w - w) / 2,
        y: m.work.y + (m.work.h - h) / 2,
        w,
        h,
    };
    Placement {
        normal: fit_into(r, allowed_area(m.work, f)),
        maximized: false,
    }
}

/// GetWindowPlacement 的 rcNormalPosition 是「工作区坐标」，返回 (dx, dy)：屏幕坐标 = 工作区坐标 + (dx, dy)。
pub fn workspace_offset(screen_rect: Rect) -> (i32, i32) {
    // SAFETY: 纯查询
    let mon = unsafe { MonitorFromRect(&screen_rect.to_win(), MONITOR_DEFAULTTONEAREST) };
    monitor_info(mon).map_or((0, 0), |m| (m.work.x - m.monitor.x, m.work.y - m.monitor.y))
}

/// 读出窗口当前的还原位置与最大化状态，用于写 ui-state.toml。
pub fn capture(hwnd: HWND) -> Option<WindowState> {
    // SAFETY: WINDOWPLACEMENT 全零合法；length 已设置；hwnd 失效时调用失败返回 None
    unsafe {
        let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
        wp.length = size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd, &mut wp) == 0 {
            return None;
        }
        let ws = Rect::from_win(&wp.rcNormalPosition);
        let (dx, dy) = workspace_offset(ws);
        let r = ws.offset(dx, dy);
        let mon = MonitorFromRect(&r.to_win(), MONITOR_DEFAULTTONEAREST);
        let dpi = monitor_info(mon).map_or(96, |m| m.dpi);
        let maximized = if IsIconic(hwnd) != 0 {
            wp.flags & WPF_RESTORETOMAXIMIZED != 0
        } else {
            i64::from(wp.showCmd) == i64::from(SW_SHOWMAXIMIZED)
        };
        Some(WindowState {
            x: r.x,
            y: r.y,
            width: r.w,
            height: r.h,
            dpi,
            maximized,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_rounds() {
        assert_eq!(scale(1200, 96), 1200);
        assert_eq!(scale(1200, 144), 1800);
        assert_eq!(scale(46, 120), 58); // 57.5 → 58
        assert_eq!(scale(40, 192), 80);
    }

    #[test]
    fn fit_moves_and_shrinks() {
        let area = Rect {
            x: 0,
            y: 0,
            w: 1000,
            h: 800,
        };
        let r = fit_into(
            Rect {
                x: 900,
                y: -50,
                w: 400,
                h: 300,
            },
            area,
        );
        assert_eq!(
            r,
            Rect {
                x: 600,
                y: 0,
                w: 400,
                h: 300
            }
        );
        let r = fit_into(
            Rect {
                x: -10,
                y: 10,
                w: 2000,
                h: 900,
            },
            area,
        );
        assert_eq!(
            r,
            Rect {
                x: 0,
                y: 0,
                w: 1000,
                h: 800
            }
        );
        let inside = Rect {
            x: 10,
            y: 10,
            w: 100,
            h: 100,
        };
        assert_eq!(fit_into(inside, area), inside);
    }

    #[test]
    fn rect_roundtrip_and_inflate() {
        let r = Rect {
            x: -1920,
            y: 8,
            w: 1216,
            h: 788,
        };
        assert_eq!(Rect::from_win(&r.to_win()), r);
        assert_eq!(
            r.inflate(8, 0, 8),
            Rect {
                x: -1928,
                y: 8,
                w: 1232,
                h: 796
            }
        );
        assert_eq!(outer_size((1200, 780), Frame { x: 8, y: 8 }), (1216, 788));
    }
}
