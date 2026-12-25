//! `echo://` 协议激活（Toast 按钮）。安装包把 `HKCU\Software\Classes\echo` 注册成
//! `"{app}\Echo.exe" "%1"`，所以点按钮时 Echo.exe 会收到一个参数，例如：
//!
//! ```text
//! echo://open/home                    打开主窗口某一页（home / screen / keyboard / notifications / settings / report/weekly …）
//! echo://snooze/sedentary?minutes=10  稍后提醒（Echo.exe 转发成 Request::Snooze 给 daemon，然后直接退出）
//! ```
//!
//! 浏览器 / Shell 可能在末尾补 `/`，大小写也可能被改，解析时都容忍。

use super::Request;
use crate::reminder::{DEFAULT_SNOOZE_MINUTES, SnoozeKind};

pub const SCHEME: &str = "echo://";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EchoUri {
    /// 打开主窗口的某一页（空路径 = `home`）
    Open {
        page: String,
    },
    Snooze {
        kind: SnoozeKind,
        minutes: u32,
    },
}

impl EchoUri {
    /// 解析命令行参数；不是 `echo://` 或无法识别时返回 `None`。
    pub fn parse(arg: &str) -> Option<Self> {
        let arg = arg.trim().trim_matches('"');
        let head = arg.get(..SCHEME.len())?;
        if !head.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        let rest = &arg[SCHEME.len()..];
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let path = path.trim_matches('/');
        let (action, sub) = path.split_once('/').unwrap_or((path, ""));
        match action.to_ascii_lowercase().as_str() {
            "open" => {
                let page = sub.trim_matches('/').to_ascii_lowercase();
                Some(EchoUri::Open {
                    page: if page.is_empty() { "home".into() } else { page },
                })
            }
            "snooze" => {
                let kind = SnoozeKind::parse(sub.trim_matches('/'))?;
                let minutes = query
                    .split('&')
                    .filter_map(|kv| kv.split_once('='))
                    .find(|(k, _)| k.eq_ignore_ascii_case("minutes"))
                    .and_then(|(_, v)| v.trim_matches('/').parse().ok())
                    .unwrap_or(DEFAULT_SNOOZE_MINUTES);
                Some(EchoUri::Snooze { kind, minutes })
            }
            _ => None,
        }
    }

    /// 生成 URI（Toast XML 里用）。
    pub fn to_uri(&self) -> String {
        match self {
            EchoUri::Open { page } => format!("{SCHEME}open/{page}"),
            EchoUri::Snooze { kind, minutes } => {
                format!("{SCHEME}snooze/{}?minutes={minutes}", kind.as_str())
            }
        }
    }

    /// 需要转发给 daemon 的请求（`Open` 由 UI 自己处理，返回 `None`）。
    pub fn to_request(&self) -> Option<Request> {
        match *self {
            EchoUri::Open { .. } => None,
            EchoUri::Snooze { kind, minutes } => Some(Request::Snooze { kind, minutes }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_open() {
        let home = EchoUri::Open {
            page: "home".into(),
        };
        assert_eq!(EchoUri::parse("echo://open/home"), Some(home.clone()));
        assert_eq!(EchoUri::parse("echo://open"), Some(home.clone()));
        assert_eq!(EchoUri::parse("\"ECHO://Open/Home/\""), Some(home));
        assert_eq!(
            EchoUri::parse("echo://open/report/weekly"),
            Some(EchoUri::Open {
                page: "report/weekly".into()
            })
        );
    }

    #[test]
    fn parse_snooze() {
        assert_eq!(
            EchoUri::parse("echo://snooze/sedentary?minutes=15"),
            Some(EchoUri::Snooze {
                kind: SnoozeKind::Sedentary,
                minutes: 15
            })
        );
        assert_eq!(
            EchoUri::parse("echo://snooze/eye/"),
            Some(EchoUri::Snooze {
                kind: SnoozeKind::Eye,
                minutes: DEFAULT_SNOOZE_MINUTES
            })
        );
        assert_eq!(EchoUri::parse("echo://snooze/app_limit"), None);
    }

    #[test]
    fn rejects_other_input() {
        assert_eq!(EchoUri::parse("--card"), None);
        assert_eq!(EchoUri::parse("http://open/home"), None);
        assert_eq!(EchoUri::parse("echo://delete/all"), None);
        assert_eq!(EchoUri::parse(""), None);
    }

    #[test]
    fn roundtrip_and_request() {
        for u in [
            EchoUri::Open {
                page: "screen".into(),
            },
            EchoUri::Snooze {
                kind: SnoozeKind::LateNight,
                minutes: 30,
            },
        ] {
            assert_eq!(EchoUri::parse(&u.to_uri()), Some(u));
        }
        assert_eq!(
            EchoUri::parse("echo://snooze/eye?minutes=5")
                .unwrap()
                .to_request(),
            Some(Request::Snooze {
                kind: SnoozeKind::Eye,
                minutes: 5
            })
        );
    }
}
