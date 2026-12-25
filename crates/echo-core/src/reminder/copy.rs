//! 提醒和仪式卡片的文案：波波的口吻，关心而不是命令（DESIGN 第 10 节）。
//!
//! 每类有几条备选，按日期稳定地选一条（同一天同一类提醒说法一致）。

use time::Date;

use super::ReminderKind;
use crate::convert::{format_duration, stable_index};

/// 一条提醒 / 卡片的文字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub body: String,
    /// 按钮文字（界面文案，中性）
    pub button: &'static str,
    /// 波波插画
    pub illustration: &'static str,
}

fn pick<'a>(options: &[&'a str], day: Date, salt: u64) -> &'a str {
    options[stable_index(day, salt, options.len())]
}

/// 提醒的文案。`day` 用来稳定地选句子。
pub fn reminder_message(kind: &ReminderKind, day: Date) -> Message {
    match kind {
        ReminderKind::Sedentary { minutes } => Message {
            title: pick(&["歇一会儿吧", "起来动一动", "伸个懒腰"], day, 300).to_string(),
            body: format!(
                "已经陪你坐了 {}，{}",
                format_duration(i64::from(*minutes) * 60),
                pick(
                    &[
                        "站起来走两步，我在这儿等你",
                        "喝口水，看看窗外",
                        "肩膀放松一下，会舒服一点"
                    ],
                    day,
                    301,
                )
            ),
            button: "好的",
            illustration: "bobo-tea",
        },
        ReminderKind::EyeCare => Message {
            title: "看看远处".to_string(),
            body: pick(
                &[
                    "找个 6 米外的地方，看 20 秒",
                    "让眼睛休息 20 秒，看看远一点的东西",
                ],
                day,
                302,
            )
            .to_string(),
            button: "好的",
            illustration: "bobo-glasses",
        },
        ReminderKind::LateNight { after } => Message {
            title: "夜深了".to_string(),
            body: format!(
                "已经过了 {after}，{}",
                pick(
                    &["记得早点休息", "我先裹上毯子陪你", "忙完这件就睡吧"],
                    day,
                    303
                )
            ),
            button: "知道了",
            illustration: "bobo-blanket",
        },
        ReminderKind::AppLimit {
            exe_name,
            limit_minutes,
            used_minutes,
            percent,
        } => {
            let app = exe_name
                .strip_suffix(".exe")
                .or_else(|| exe_name.strip_suffix(".EXE"))
                .unwrap_or(exe_name);
            let used = format_duration(i64::from(*used_minutes) * 60);
            if *percent >= 100 {
                Message {
                    title: format!("{app} 到今天的额度了"),
                    body: format!("今天已经用了 {used}，要不要换件事做做"),
                    button: "知道了",
                    illustration: "bobo-idle",
                }
            } else {
                let left = limit_minutes.saturating_sub(*used_minutes);
                Message {
                    title: format!("{app} 今天用了 {used}"),
                    body: format!("离你给自己定的额度还有 {left} 分钟"),
                    button: "知道了",
                    illustration: "bobo-idle",
                }
            }
        }
    }
}
