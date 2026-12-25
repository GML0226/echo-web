//! 单实例：命名 Mutex `Local\Echo.UI`。已有实例时激活它的窗口，然后本进程退出。

use std::ptr::null;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
};

use crate::window::{MAIN_CLASS_NAME, wide};

const MUTEX_NAME: &str = r"Local\Echo.UI";

/// 持有期间本进程是唯一实例。
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 句柄由 CreateMutexW 返回，只关闭一次
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// 成功返回守卫；已有实例在运行时返回 `None`。
pub fn acquire() -> Option<InstanceGuard> {
    acquire_named(MUTEX_NAME)
}

/// 主窗口是否已经打开（任何一个 Echo 主窗口）。
pub fn main_window_open() -> bool {
    let class = wide(MAIN_CLASS_NAME);
    // SAFETY: class 以 0 结尾
    !unsafe { FindWindowW(class.as_ptr(), null()) }.is_null()
}

/// 按名字（会加上实例后缀）取得一个命名 Mutex；已被占用时返回 `None`。
pub fn acquire_named(base: &str) -> Option<InstanceGuard> {
    let name = wide(&echo_core::paths::instance_name(base));
    // SAFETY: name 是以 0 结尾的 UTF-16 字符串
    let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    // SAFETY: 紧跟在 CreateMutexW 之后读取
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        if !handle.is_null() {
            // SAFETY: 同上
            unsafe { CloseHandle(handle) };
        }
        return None;
    }
    // 创建失败（极少见）时不阻止启动
    Some(InstanceGuard(handle))
}

/// 找到已运行实例的主窗口并激活。对方可能还在启动，最多等 2 秒。
pub fn activate_existing() {
    let class = wide(MAIN_CLASS_NAME);
    for _ in 0..20 {
        // SAFETY: class 以 0 结尾；窗口标题不限
        let hwnd = unsafe { FindWindowW(class.as_ptr(), null()) };
        if !hwnd.is_null() {
            // SAFETY: hwnd 是有效的顶层窗口句柄（可能已失效，失败无副作用）
            unsafe {
                ShowWindow(
                    hwnd,
                    if IsIconic(hwnd) != 0 {
                        SW_RESTORE
                    } else {
                        SW_SHOW
                    },
                );
                SetForegroundWindow(hwnd);
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    echo_core::log_warn!("另一个 Echo 实例正在运行，但没有找到它的窗口");
}
