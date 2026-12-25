//! 把一次查询结果（[`DaySummary`] + 昨天同一时间 + 相处天数）整理成主页要显示的文字和数值。
//!
//! 纯函数、不碰 Slint，在后台线程里调用；界面线程只负责把结果写进 `HomeData`。
//! 文案和换算统一来自 `echo_core::convert`。

use std::collections::HashMap;

use echo_core::convert::{self, lines::TimeOfDay};
use echo_core::daytime::{DayStart, SECS_PER_DAY, TimeZone};
use echo_core::model::{AppId, DaySummary};

/// 主页「最常用应用」显示几个。
pub const TOP_N: usize = 5;

const WEEKDAYS: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];

pub use crate::pages::timeline::Segment;

#[derive(Debug, Clone, PartialEq)]
pub struct AppRow {
    pub app_id: AppId,
    pub name: String,
    pub duration: String,
    pub percent: String,
    /// 占今日屏幕时间的比例（0–1）
    pub share: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeekDay {
    pub label: &'static str,
    /// 相对本周最大值（0–1）
    pub value: f32,
    pub tip: String,
    pub today: bool,
    pub future: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HomeView {
    pub greeting: String,
    pub together: String,
    pub time_of_day: TimeOfDay,
    pub bobo_line: String,
    pub has_data: bool,
    pub daemon_running: bool,
    pub screen_hours: i32,
    pub screen_minutes: i32,
    /// 中性环比（「比昨天这时多 20 分钟」），没有可比数据时为空
    pub compare: String,
    pub timeline: Vec<Segment>,
    pub ticks: Vec<String>,
    pub keys: i64,
    pub clicks: i64,
    pub mileage: f32,
    pub mileage_decimals: i32,
    pub mileage_unit: &'static str,
    pub key_hint: String,
    pub click_hint: String,
    pub mileage_hint: String,
    pub apps: Vec<AppRow>,
    pub week: Vec<WeekDay>,
    pub week_caption: String,
}

/// 构建主页需要的全部输入。
pub struct Inputs<'a> {
    pub now: i64,
    pub day_start: DayStart,
    pub tz: &'a dyn TimeZone,
    pub summary: &'a DaySummary,
    /// 昨天从起点到「现在这个钟点」的屏幕时长；昨天没有记录时为 `None`
    pub yesterday_same_time: Option<i64>,
    pub days_together: i64,
    pub daemon_running: bool,
    pub names: &'a HashMap<AppId, String>,
    pub bobo_line: String,
}

pub fn app_name(names: &HashMap<AppId, String>, id: AppId) -> String {
    names
        .get(&id)
        .cloned()
        .unwrap_or_else(|| format!("应用 #{id}"))
}

/// 本地钟点 `9:05`。
fn clock(ts: i64, tz: &dyn TimeZone) -> String {
    let secs = (ts + i64::from(tz.offset_at(ts))).rem_euclid(SECS_PER_DAY);
    format!("{}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// 色带下方的 5 个刻度：从一天的起点开始每 6 小时一个（起点 0:00 时最后一个写成 24:00）。
pub fn ticks(start: DayStart) -> Vec<String> {
    let base = u32::from(start.hour) * 60 + u32::from(start.minute);
    (0..=4)
        .map(|k| {
            let t = base + k * 360;
            let (h, m) = ((t / 60) % 24, t % 60);
            if k == 4 && h == 0 && m == 0 {
                "24:00".to_string()
            } else {
                format!("{h}:{m:02}")
            }
        })
        .collect()
}

pub fn compare_text(today: i64, yesterday: Option<i64>) -> String {
    let Some(y) = yesterday else {
        return String::new();
    };
    let diff = today - y;
    if diff.abs() < 60 {
        "和昨天这时差不多".to_string()
    } else if diff > 0 {
        format!("比昨天这时多 {}", convert::format_duration(diff))
    } else {
        format!("比昨天这时少 {}", convert::format_duration(-diff))
    }
}

/// 鼠标里程：< 1 km 用米（整数），否则公里（一位小数）。
fn mileage(mm: i64) -> (f32, i32, &'static str) {
    let m = mm.max(0) as f64 / 1000.0;
    if m < 1000.0 {
        (m.floor() as f32, 0, "m")
    } else {
        ((m / 1000.0) as f32, 1, "km")
    }
}

fn percent(share: f64) -> String {
    let p = (share * 100.0).round();
    if p < 1.0 {
        "<1%".to_string()
    } else {
        format!("{p}%")
    }
}

pub fn build(inp: &Inputs<'_>) -> HomeView {
    let s = inp.summary;
    let tod = TimeOfDay::at(inp.now, inp.tz);
    let mins = s.screen_secs.max(0) / 60;
    let has_data = s.screen_secs > 0 || !s.input.is_zero();

    let len = s.range.len().max(1) as f64;
    let timeline = s
        .timeline
        .iter()
        .filter(|t| t.end > t.start)
        .map(|t| Segment {
            start: ((t.start - s.range.start) as f64 / len) as f32,
            end: ((t.end - s.range.start) as f64 / len) as f32,
            app_id: t.app_id,
            tip: format!(
                "{} · {}–{} · {}",
                app_name(inp.names, t.app_id),
                clock(t.start, inp.tz),
                clock(t.end, inp.tz),
                convert::format_duration(t.end - t.start)
            ),
        })
        .collect();

    let total = s.screen_secs.max(1) as f64;
    let apps = s
        .top_apps(TOP_N)
        .iter()
        .map(|a| {
            let share = (a.secs as f64 / total).clamp(0.0, 1.0);
            AppRow {
                app_id: a.app_id,
                name: app_name(inp.names, a.app_id),
                duration: convert::format_duration(a.secs),
                percent: percent(share),
                share: share as f32,
            }
        })
        .collect();

    let max = s.week.iter().map(|d| d.secs).max().unwrap_or(0).max(60) as f64;
    let week = s
        .week
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let (today, future) = (d.day == s.day, d.day > s.day);
            let label = WEEKDAYS[i.min(6)];
            let when = if today {
                "今天".to_string()
            } else {
                format!("{}月{}日 周{label}", u8::from(d.day.month()), d.day.day())
            };
            let amount = if d.secs > 0 {
                convert::format_duration(d.secs)
            } else {
                "没有记录".to_string()
            };
            WeekDay {
                label,
                value: if future {
                    0.0
                } else {
                    (d.secs as f64 / max) as f32
                },
                tip: if future {
                    String::new()
                } else {
                    format!("{when} · {amount}")
                },
                today,
                future,
            }
        })
        .collect();
    let recorded: Vec<i64> = s
        .week
        .iter()
        .filter(|d| d.day <= s.day && d.secs > 0)
        .map(|d| d.secs)
        .collect();
    let week_caption = if recorded.is_empty() {
        String::new()
    } else {
        let avg = recorded.iter().sum::<i64>() / recorded.len() as i64;
        format!("日均 {}", convert::format_duration(avg))
    };

    let (mileage, mileage_decimals, mileage_unit) = mileage(s.input.mouse_mm);
    HomeView {
        greeting: tod.greeting().to_string(),
        together: convert::lines::days_together_line(inp.days_together),
        time_of_day: tod,
        bobo_line: inp.bobo_line.clone(),
        has_data,
        daemon_running: inp.daemon_running,
        screen_hours: (mins / 60) as i32,
        screen_minutes: (mins % 60) as i32,
        compare: if has_data {
            compare_text(s.screen_secs, inp.yesterday_same_time)
        } else {
            String::new()
        },
        timeline,
        ticks: ticks(inp.day_start),
        keys: s.input.keys,
        clicks: s.input.clicks(),
        mileage,
        mileage_decimals,
        mileage_unit,
        key_hint: convert::pick_keys(s.input.keys, s.day),
        click_hint: convert::pick_clicks(s.input.clicks(), s.day),
        mileage_hint: convert::pick_mouse(s.input.mouse_mm, s.day),
        apps,
        week,
        week_caption,
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
