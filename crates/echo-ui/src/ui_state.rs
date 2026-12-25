//! 界面自己的状态：`<data_dir>\ui-state.toml`（上次的窗口大小 / 位置 / 最大化）。
//!
//! 和用户设置（config.toml）分开：这里的内容不需要 daemon 知道，也不需要用户编辑。

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const UI_STATE_FILE: &str = "ui-state.toml";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub window: Option<WindowState>,
}

/// 窗口还原后的（非最大化）外框矩形，屏幕坐标、物理像素；`dpi` 是保存时所在显示器的 DPI。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub maximized: bool,
}

impl WindowState {
    pub fn is_sane(&self) -> bool {
        self.width >= 200 && self.height >= 150 && self.width < 100_000 && self.height < 100_000
    }
}

pub fn path() -> Option<PathBuf> {
    echo_core::paths::data_dir()
        .ok()
        .map(|d| d.join(UI_STATE_FILE))
}

impl UiState {
    /// 读取失败（不存在、格式错误）一律返回默认值。
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(s) => toml::from_str(&s).unwrap_or_else(|e| {
                echo_core::log_warn!("ui-state.toml 格式错误，忽略：{e}");
                UiState::default()
            }),
            Err(_) => UiState::default(),
        }
    }

    /// 临时文件 + 改名。
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("echo-ui-state-{}", std::process::id()));
        let p = dir.join(UI_STATE_FILE);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(UiState::load(&p), UiState::default());

        let s = UiState {
            window: Some(WindowState {
                x: -1200,
                y: 40,
                width: 1216,
                height: 788,
                dpi: 144,
                maximized: true,
            }),
        };
        s.save(&p).unwrap();
        assert_eq!(UiState::load(&p), s);

        std::fs::write(&p, "window = 3").unwrap();
        assert_eq!(UiState::load(&p), UiState::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanity() {
        let mut w = WindowState {
            x: 0,
            y: 0,
            width: 1200,
            height: 780,
            dpi: 96,
            maximized: false,
        };
        assert!(w.is_sane());
        w.width = 0;
        assert!(!w.is_sane());
    }
}
