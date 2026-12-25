//! 界面进程里的「现在」。
//!
//! 开发者模式可以把日期整天地往前 / 往后拨（「模拟今天」），用来提前验收年度回响、节日彩蛋、
//! 周报 / 月报翻页等和日期有关的功能。只影响本进程（和它启动的出图子进程）的计算：
//! 不改系统时间、不告诉 daemon、不写配置，退出 Echo 即恢复。
//!
//! 跟日期有关的计算都调 [`now_unix`]；倒计时这类必须按真实时间走的用 [`real_now`]。

use std::sync::atomic::{AtomicI64, Ordering};

/// 出图子进程通过这个环境变量继承偏移（秒）。
pub const ENV: &str = "ECHO_CLOCK_OFFSET";

static OFFSET: AtomicI64 = AtomicI64::new(0);

/// 启动时读取 [`ENV`]（出图子进程用）。
pub fn init_from_env() {
    if let Some(secs) = std::env::var(ENV).ok().and_then(|v| v.parse::<i64>().ok()) {
        OFFSET.store(secs, Ordering::Relaxed);
    }
}

pub fn real_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// 界面用的当前时间（unix 秒），含模拟偏移。
pub fn now_unix() -> i64 {
    real_now() + offset()
}

pub fn offset() -> i64 {
    OFFSET.load(Ordering::Relaxed)
}

pub fn set_offset_days(days: i64) {
    OFFSET.store(days * 86_400, Ordering::Relaxed);
}

/// 是否在模拟日期。模拟时页面不再用 daemon 的实时时间顶替「现在」。
pub fn simulated() -> bool {
    offset() != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_shifts_now_by_whole_days() {
        set_offset_days(3);
        assert!(simulated());
        let d = now_unix() - real_now();
        assert!((3 * 86_400 - 1..=3 * 86_400).contains(&d));
        set_offset_days(-2);
        assert_eq!(offset(), -2 * 86_400);
        set_offset_days(0);
        assert!(!simulated());
    }
}
