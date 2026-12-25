//! 极简滚动文件日志：`logs\<name>.log`，超过 [`MAX_BYTES`] 时改名为 `<name>.old.log`（只保留 1 个旧文件）。
//!
//! 用法：启动时 `log::init(&paths::logs_dir()?, "daemon")`，之后用 `log_info!` / `log_warn!` / `log_error!`。
//! 未初始化时日志直接丢弃。日志里不要写任何按键内容。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

struct Sink {
    path: PathBuf,
    old: PathBuf,
    file: Option<File>,
    size: u64,
    max_bytes: u64,
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// 初始化日志，`name` 区分进程（daemon / ui），避免两个进程写同一个文件。
pub fn init(dir: &Path, name: &str) {
    init_with_limit(dir, name, MAX_BYTES);
}

fn init_with_limit(dir: &Path, name: &str, max_bytes: u64) {
    let _ = fs::create_dir_all(dir);
    let mut sink = Sink {
        path: dir.join(format!("{name}.log")),
        old: dir.join(format!("{name}.old.log")),
        file: None,
        size: 0,
        max_bytes,
    };
    sink.open();
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
}

impl Sink {
    fn open(&mut self) {
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
        self.size = self
            .file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map_or(0, |m| m.len());
    }

    fn rotate(&mut self) {
        self.file = None;
        let _ = fs::remove_file(&self.old);
        let _ = fs::rename(&self.path, &self.old);
        self.open();
    }
}

pub fn write(level: Level, args: std::fmt::Arguments<'_>) {
    let mut guard = SINK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sink) = guard.as_mut() else { return };
    if sink.size >= sink.max_bytes {
        sink.rotate();
    }
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let fmt = time::macros::format_description!(
        "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3]"
    );
    let ts = now.format(&fmt).unwrap_or_default();
    let line = format!("{ts} {:<5} {args}\n", level.as_str());
    if let Some(file) = sink.file.as_mut()
        && file.write_all(line.as_bytes()).is_ok()
    {
        sink.size += line.len() as u64;
    }
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::log::write($crate::log::Level::Info, format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::log::write($crate::log::Level::Warn, format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::log::write($crate::log::Level::Error, format_args!($($arg)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_and_keeps_one_old_file() {
        let dir = std::env::temp_dir().join(format!("echo-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        init_with_limit(&dir, "t", 200);
        for i in 0..40 {
            crate::log_info!("line {i}");
        }
        crate::log_warn!("last");
        let cur = fs::read_to_string(dir.join("t.log")).unwrap();
        let old = fs::read_to_string(dir.join("t.old.log")).unwrap();
        assert!(cur.contains("WARN  last"));
        assert!(!old.is_empty());
        assert!(fs::metadata(dir.join("t.log")).unwrap().len() < 400);
        let files = fs::read_dir(&dir).unwrap().count();
        assert_eq!(files, 2);
        *SINK.lock().unwrap() = None;
        let _ = fs::remove_dir_all(&dir);
    }
}
