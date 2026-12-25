//! 单个应用详情（同页二级视图）：总时长、占比、首次见到、最长连续专注、每日柱、24 小时分布。

use std::collections::HashMap;

use echo_core::convert::format_duration;
use echo_core::daytime::{DayStart, TimeZone};
use echo_core::model::{AppId, FocusSpan, TimeRange};
use echo_core::stats::app_detail;
use time::Date;

use super::charts::{SimpleBar, short_duration};
use super::period::{Mode, month_day, weekday_name};
use super::view::{app_name, clock, hours_from_start, percent};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DetailView {
    pub app_id: AppId,
    pub name: String,
    pub total: String,
    pub share: String,
    pub first_seen: String,
    pub first_seen_sub: String,
    pub longest: String,
    pub longest_sub: String,
    pub daily_title: String,
    pub daily: Vec<SimpleBar>,
    pub hourly: Vec<SimpleBar>,
    pub has_data: bool,
}

pub struct DetailInputs<'a> {
    pub app_id: AppId,
    /// 当前期间的视图模式（日视图的每日柱改看所在那一周）
    pub mode: Mode,
    pub today: Date,
    pub day_start: DayStart,
    pub tz: &'a dyn TimeZone,
    /// 期间内所有应用的区间（找连续专注时要知道中间有没有切走）
    pub spans: &'a [FocusSpan],
    /// 期间内所有应用的总秒数
    pub period_total: i64,
    /// 每日柱：（日期，这个应用当天的秒数）
    pub daily: &'a [(Date, i64)],
    pub first_seen: Option<i64>,
    pub names: &'a HashMap<AppId, String>,
}

pub fn build(i: &DetailInputs) -> DetailView {
    let mine: Vec<FocusSpan> = i
        .spans
        .iter()
        .filter(|s| s.app_id == i.app_id)
        .copied()
        .collect();
    let total: i64 = mine.iter().map(|s| s.end_ts - s.start_ts).sum();
    let share = if i.period_total > 0 {
        total as f64 / i.period_total as f64
    } else {
        0.0
    };

    let (first_seen, first_seen_sub) = match i.first_seen {
        Some(ts) => {
            let d = echo_core::daytime::logical_day(ts, i.day_start, i.tz);
            let days = echo_core::daytime::days_diff(d, i.today).max(0);
            (
                month_day(d, i.today.year()),
                if days == 0 {
                    "今天第一次见到".to_string()
                } else {
                    format!("已经认识 {days} 天")
                },
            )
        }
        None => ("—".to_string(), String::new()),
    };

    let streak =
        app_detail::longest_streak(i.spans, Some(i.app_id), app_detail::FOCUS_STREAK_GAP_SECS);
    let (longest, longest_sub) = match streak {
        Some(s) => {
            let d = echo_core::daytime::logical_day(s.start, i.day_start, i.tz);
            let when = if i.mode == Mode::Day {
                format!("{} – {}", clock(s.start, i.tz), clock(s.end, i.tz))
            } else {
                format!(
                    "{} {} 开始",
                    month_day(d, i.today.year()),
                    clock(s.start, i.tz)
                )
            };
            (format_duration(s.secs()), when)
        }
        None => ("—".to_string(), String::new()),
    };

    let max_day = i.daily.iter().map(|d| d.1).max().unwrap_or(0).max(1);
    let daily = i
        .daily
        .iter()
        .enumerate()
        .map(|(k, &(d, secs))| SimpleBar {
            value: secs as f32 / max_day as f32,
            label: if i.daily.len() <= 7 {
                weekday_name(d).to_string()
            } else if k == 0 || (d.day() - 1) % 5 == 0 {
                d.day().to_string()
            } else {
                String::new()
            },
            tip: format!(
                "{} {} · {}",
                month_day(d, i.today.year()),
                weekday_name(d),
                short_duration(secs)
            ),
            highlight: d == i.today,
            future: d > i.today,
        })
        .collect();

    let hours = hours_from_start(&mine, i.day_start, i.tz);
    let max_h = hours.iter().copied().max().unwrap_or(0).max(1);
    let hourly = hours
        .iter()
        .enumerate()
        .map(|(k, &secs)| {
            let h = (usize::from(i.day_start.hour) + k) % 24;
            SimpleBar {
                value: secs as f32 / max_h as f32,
                label: if k % 6 == 0 {
                    format!("{h}:00")
                } else {
                    String::new()
                },
                tip: format!("{h}:00 – {}:00 · {}", (h + 1) % 24, short_duration(secs)),
                highlight: false,
                future: false,
            }
        })
        .collect();

    DetailView {
        app_id: i.app_id,
        name: app_name(i.names, i.app_id),
        total: format_duration(total),
        share: percent(share),
        first_seen,
        first_seen_sub,
        longest,
        longest_sub,
        daily_title: if i.mode == Mode::Month {
            "每天".to_string()
        } else {
            "这一周每天".to_string()
        },
        daily,
        hourly,
        has_data: total > 0,
    }
}

/// 每日柱的范围：日视图看所在那一周，周 / 月视图看期间本身。
pub fn daily_range(mode: Mode, first: Date, last: Date) -> (Date, Date) {
    if mode == Mode::Day {
        let p = super::period::Period::containing(Mode::Week, first);
        (p.first, p.last)
    } else {
        (first, last)
    }
}

/// 区间里某个应用每天的秒数。
pub fn per_day(spans: &[FocusSpan], app_id: AppId, days: &[(Date, TimeRange)]) -> Vec<(Date, i64)> {
    let mine: Vec<FocusSpan> = spans
        .iter()
        .filter(|s| s.app_id == app_id)
        .copied()
        .collect();
    echo_core::stats::period::split_by_days(&mine, days)
        .iter()
        .zip(days.iter())
        .map(|(m, (d, _))| (*d, m.get(&app_id).copied().unwrap_or(0)))
        .collect()
}
