//! 仪式卡片小窗的命令行约定（daemon 启动、Echo.exe 解析），以及「安装后第一次运行」的判定。
//!
//! ```text
//! Echo.exe --card morning [--recap 2026-12-11] [--weekly 2026-12-07]
//! Echo.exe --card wrapup --day 2026-12-11
//! Echo.exe --card milestone --achievement hundred_days
//! Echo.exe --card welcome
//! ```
//! - `--recap`：昨天没触发收工，早安卡片里补这一天的回顾；
//! - `--weekly`：周一早安附带的上周周报（那一周的周一）。

use crate::Db;
use crate::db::Result;

/// 卡片种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CardKind {
    Morning,
    WrapUp,
    Milestone,
    Welcome,
}

impl CardKind {
    pub const ALL: [CardKind; 4] = [
        CardKind::Morning,
        CardKind::WrapUp,
        CardKind::Milestone,
        CardKind::Welcome,
    ];

    /// `--card` 后面的参数。
    pub fn as_arg(self) -> &'static str {
        match self {
            CardKind::Morning => "morning",
            CardKind::WrapUp => "wrapup",
            CardKind::Milestone => "milestone",
            CardKind::Welcome => "welcome",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        match s.as_str() {
            "wrap_up" | "wrap-up" => Some(CardKind::WrapUp),
            _ => Self::ALL.into_iter().find(|k| k.as_arg() == s),
        }
    }
}

/// meta：欢迎卡片已经出现过的时间（删除全部数据时保留，见 `export::KEPT_META_KEYS`）。
pub const META_WELCOME: &str = "welcome_at";

/// 新装判定的窗口：建库后这么久之内第一次运行才算「刚安装」。
/// 从没有欢迎卡片的旧版本升级上来的用户不会突然看到欢迎卡片。
pub const WELCOME_WINDOW_SECS: i64 = 2 * 86_400;

/// 安装后第一次运行：还没出现过欢迎卡片、且数据库是刚建的。
/// 无论结果如何都会写入 [`META_WELCOME`]，之后永远返回 `false`。
pub fn take_first_run(db: &Db, now: i64) -> Result<bool> {
    if db.meta_get(META_WELCOME)?.is_some() {
        return Ok(false);
    }
    let fresh = db
        .installed_at()?
        .is_none_or(|t| (now - t).abs() <= WELCOME_WINDOW_SECS);
    db.meta_set(META_WELCOME, &now.to_string())?;
    Ok(fresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_args_roundtrip() {
        for k in CardKind::ALL {
            assert_eq!(CardKind::parse(k.as_arg()), Some(k));
        }
        assert_eq!(CardKind::parse("Wrap_Up"), Some(CardKind::WrapUp));
        assert_eq!(CardKind::parse("nope"), None);
    }

    #[test]
    fn first_run_only_once_and_survives_delete() {
        let db = Db::open_in_memory().unwrap();
        let installed = db.installed_at().unwrap().unwrap();
        assert!(take_first_run(&db, installed + 10).unwrap());
        assert!(!take_first_run(&db, installed + 20).unwrap());
        crate::export::delete_all_data(&db).unwrap();
        assert!(!take_first_run(&db, installed + 30).unwrap());
    }

    #[test]
    fn upgrade_from_old_install_skips_welcome() {
        let db = Db::open_in_memory().unwrap();
        let installed = db.installed_at().unwrap().unwrap();
        assert!(!take_first_run(&db, installed + 30 * 86_400).unwrap());
        assert!(db.meta_get(META_WELCOME).unwrap().is_some());
    }
}
