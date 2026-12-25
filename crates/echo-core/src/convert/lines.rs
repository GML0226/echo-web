//! 波波说的话：问候语、「今日一句」、报告总结句。
//!
//! 语气（DESIGN 第 10 节）：口语、简短、有画面感；每句最多一个语气词（啦 / ～ / 呀）；不评判，
//! 只说「今天用了 9 小时」，不说「用太久了」。

use time::Date;

use super::{format_amount, format_duration, pick_fun, stable_index};
use crate::daytime::{TimeZone, local_hour};
use crate::model::InputCounts;

/// 一天里的时段，决定问候语和波波的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TimeOfDay {
    /// 5:00–11:00
    Morning,
    /// 11:00–13:00
    Noon,
    /// 13:00–18:00
    Afternoon,
    /// 18:00–23:00
    Evening,
    /// 23:00–5:00
    LateNight,
}

impl TimeOfDay {
    pub fn from_hour(hour: u8) -> Self {
        match hour {
            5..=10 => TimeOfDay::Morning,
            11..=12 => TimeOfDay::Noon,
            13..=17 => TimeOfDay::Afternoon,
            18..=22 => TimeOfDay::Evening,
            _ => TimeOfDay::LateNight,
        }
    }

    pub fn at(ts: i64, tz: &dyn TimeZone) -> Self {
        Self::from_hour(local_hour(ts, tz))
    }

    /// 主页标题的问候语。
    pub fn greeting(self) -> &'static str {
        match self {
            TimeOfDay::Morning => "早上好",
            TimeOfDay::Noon => "中午好",
            TimeOfDay::Afternoon => "下午好",
            TimeOfDay::Evening => "晚上好",
            TimeOfDay::LateNight => "夜深了",
        }
    }

    /// 这个时段波波的插画（`assets/illustrations/<名字>.png`）。
    pub fn bobo_illustration(self) -> &'static str {
        match self {
            TimeOfDay::Morning => "bobo-tea",
            TimeOfDay::Noon | TimeOfDay::Afternoon => "bobo-wave",
            TimeOfDay::Evening => "bobo-idle",
            TimeOfDay::LateNight => "bobo-blanket",
        }
    }

    fn salt(self) -> u64 {
        self as u64 + 100
    }
}

/// 问候语（按本地时间）。
pub fn greeting(ts: i64, tz: &dyn TimeZone) -> &'static str {
    TimeOfDay::at(ts, tz).greeting()
}

/// 「今天是我们相处的第 N 天」。
pub fn days_together_line(days: i64) -> String {
    if days <= 1 {
        "今天是我们认识的第一天".to_string()
    } else {
        format!("今天是我们相处的第 {days} 天")
    }
}

/// 「今日一句」需要的当天数据。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DailyContext {
    /// 逻辑日（决定选哪一句）
    pub day: Option<Date>,
    pub screen_secs: i64,
    pub input: InputCounts,
    /// 最常用应用的名字
    pub top_app: Option<String>,
    pub days_together: i64,
}

const MORNING_EMPTY: &[&str] = &["新的一天开始啦", "早呀，今天也慢慢来", "泡杯茶，我们出发～"];
const NOON_LINES: &[&str] = &["记得好好吃午饭", "中午了，站起来伸个懒腰吧"];
const EVENING_LINES: &[&str] = &["今天辛苦了", "晚上的时间，留点给自己吧"];
const LATE_LINES: &[&str] = &["夜深了，我陪着你", "月亮都困了", "这么晚还在呀，记得早点睡"];

/// 波波的「今日一句」：先看时段，再看有没有数据，从候选里按「日期 + 时段」稳定地选一句。
pub fn bobo_daily_line(ctx: &DailyContext, tod: TimeOfDay) -> String {
    let day = ctx.day.unwrap_or(Date::MIN);
    let mut pool: Vec<String> = Vec::new();
    let has_data = ctx.screen_secs > 0 || !ctx.input.is_zero();
    match tod {
        TimeOfDay::LateNight => pool.extend(LATE_LINES.iter().map(|s| s.to_string())),
        TimeOfDay::Morning if !has_data => {
            pool.extend(MORNING_EMPTY.iter().map(|s| s.to_string()));
        }
        TimeOfDay::Noon => pool.extend(NOON_LINES.iter().map(|s| s.to_string())),
        TimeOfDay::Evening => pool.extend(EVENING_LINES.iter().map(|s| s.to_string())),
        _ => {}
    }
    if has_data {
        if let Some(fun) = pick_fun(&ctx.input, ctx.screen_secs, day) {
            pool.push(fun);
        }
        if let Some(app) = ctx.top_app.as_deref().filter(|a| !a.is_empty()) {
            pool.push(format!("今天和 {app} 待得最久"));
        }
        if ctx.screen_secs >= 60 {
            pool.push(format!(
                "今天我们已经见了 {}",
                format_duration(ctx.screen_secs)
            ));
        }
    }
    if ctx.days_together > 1 && ctx.days_together % 100 == 0 {
        // 整百天优先
        return format!("我们认识 {} 天啦", ctx.days_together);
    }
    if pool.is_empty() {
        pool.push("今天也在这里陪你".to_string());
    }
    let i = stable_index(day, tod.salt(), pool.len());
    pool.swap_remove(i)
}

/// 报告类型（周报 / 月报 / 年度回响）的称呼。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Period {
    Week,
    Month,
    Year,
}

impl Period {
    pub fn noun(self) -> &'static str {
        match self {
            Period::Week => "这一周",
            Period::Month => "这个月",
            Period::Year => "这一年",
        }
    }
}

/// 报告最后一张卡片上波波的总结。只陈述，不评判多少好坏。
pub fn report_summary_line(
    period: Period,
    total_secs: i64,
    input: &InputCounts,
    top_app: Option<&str>,
    seed_day: Date,
) -> String {
    let noun = period.noun();
    if total_secs <= 0 && input.is_zero() {
        return format!("{noun}我们没怎么见面，下次见");
    }
    let mut pool = vec![format!(
        "{noun}，我们一起度过了 {}",
        format_duration(total_secs)
    )];
    if let Some(app) = top_app.filter(|a| !a.is_empty()) {
        pool.push(format!("{noun}，{app} 是你最常打开的那扇窗"));
    }
    if input.keys > 0 {
        pool.push(format!(
            "{noun}敲下的字，够打完 {} 页《小王子》",
            format_amount(super::book_pages(input.keys))
        ));
    }
    if input.mouse_mm > 0 {
        pool.push(format!(
            "{noun}鼠标绕操场跑了 {} 圈，辛苦啦",
            format_amount(super::track_laps(input.mouse_mm))
        ));
    }
    let i = stable_index(seed_day, 200 + period as u64, pool.len());
    pool.swap_remove(i)
}
