//! 日 / 周 / 月视图：每日序列、应用占比、迷你趋势线、堆叠柱、日历热力图、环比、日均。
//!
//! 每日序列都只查一次前台区间，再在内存里按逻辑日切开（一年也只是一次查询）。

use std::collections::HashMap;

use rusqlite::Connection;
use time::Date;

use super::{app_usage, focus_spans, screen_secs};
use crate::daytime::{self, DayStart, TimeZone};
use crate::db::Result;
use crate::model::{AppId, AppUsage, DayTotal, FocusSpan, TimeRange};

/// 某应用的时长和占比（占全部应用总时长的比例，0–1）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppShare {
    pub app_id: AppId,
    pub secs: i64,
    pub share: f64,
}

/// 周视图的堆叠柱：`apps` 是整个区间的 Top N（颜色在每天之间保持一致），其余合进 `other`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackedDays {
    pub apps: Vec<AppId>,
    pub days: Vec<StackedDay>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackedDay {
    pub day: Date,
    pub range: TimeRange,
    pub total: i64,
    /// 与 [`StackedDays::apps`] 一一对应
    pub per_app: Vec<i64>,
    pub other: i64,
}

/// 日历热力图的一格。`level`：0 = 没有记录，1–4 按当月最长那天的比例分四档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeatDay {
    pub day: Date,
    pub secs: i64,
    pub level: u8,
}

/// 和上一个同长度区间的对比。只给差值，不做好坏判断。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeriodCompare {
    pub current_secs: i64,
    pub previous_secs: i64,
    pub previous_range: TimeRange,
    /// `current - previous`
    pub delta_secs: i64,
}

impl PeriodCompare {
    /// 变化比例（上一段为 0 时没有意义，返回 `None`）。
    pub fn ratio(&self) -> Option<f64> {
        (self.previous_secs > 0).then(|| self.delta_secs as f64 / self.previous_secs as f64)
    }
}

/// 屏幕使用页的汇总。
#[derive(Debug, Clone, PartialEq)]
pub struct PeriodSummary {
    pub first: Date,
    pub last: Date,
    pub range: TimeRange,
    pub total_secs: i64,
    pub daily: Vec<DayTotal>,
    pub daily_avg_secs: i64,
    pub compare: PeriodCompare,
    pub apps: Vec<AppShare>,
}

/// `[first, last]` 每个逻辑日的区间。
pub fn day_ranges(
    first: Date,
    last: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Vec<(Date, TimeRange)> {
    daytime::days_between(first, last)
        .into_iter()
        .map(|d| (d, TimeRange::from(daytime::day_range(d, start, tz))))
        .collect()
}

/// 把区间按逻辑日切开：第 i 个元素是第 i 天各应用的秒数。`days` 必须按时间顺序且首尾相接。
pub fn split_by_days(spans: &[FocusSpan], days: &[(Date, TimeRange)]) -> Vec<HashMap<AppId, i64>> {
    let mut out = vec![HashMap::new(); days.len()];
    for s in spans {
        let first = days.partition_point(|(_, r)| r.end <= s.start_ts);
        for (i, (_, r)) in days.iter().enumerate().skip(first) {
            if r.start >= s.end_ts {
                break;
            }
            let secs = r.overlap(s.start_ts, s.end_ts);
            if secs > 0 {
                *out[i].entry(s.app_id).or_insert(0) += secs;
            }
        }
    }
    out
}

fn per_day_apps(
    conn: &Connection,
    first: Date,
    last: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<DaySplit> {
    let days = day_ranges(first, last, start, tz);
    let Some(whole) = whole_range(&days) else {
        return Ok((days, Vec::new()));
    };
    let spans = focus_spans(conn, whole)?;
    let split = split_by_days(&spans, &days);
    Ok((days, split))
}

/// (每天的区间, 每天各应用的秒数)
type DaySplit = (Vec<(Date, TimeRange)>, Vec<HashMap<AppId, i64>>);

fn whole_range(days: &[(Date, TimeRange)]) -> Option<TimeRange> {
    Some(TimeRange::new(days.first()?.1.start, days.last()?.1.end))
}

/// `[first, last]` 每天的屏幕时长（一次查询）。
pub fn daily_series(
    conn: &Connection,
    first: Date,
    last: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<Vec<DayTotal>> {
    let (days, split) = per_day_apps(conn, first, last, start, tz)?;
    Ok(days
        .iter()
        .zip(split.iter())
        .map(|(&(day, range), m)| DayTotal {
            day,
            range,
            secs: m.values().sum(),
        })
        .collect())
}

/// 按应用汇总（时长 + 占比），按时长降序。
pub fn app_shares(conn: &Connection, range: TimeRange) -> Result<Vec<AppShare>> {
    Ok(to_shares(&app_usage(conn, range)?))
}

pub fn to_shares(apps: &[AppUsage]) -> Vec<AppShare> {
    let total: i64 = apps.iter().map(|a| a.secs).sum();
    apps.iter()
        .map(|a| AppShare {
            app_id: a.app_id,
            secs: a.secs,
            share: if total > 0 {
                a.secs as f64 / total as f64
            } else {
                0.0
            },
        })
        .collect()
}

/// 某个应用每天的时长（单个应用的迷你趋势线）。
pub fn app_daily_series(
    conn: &Connection,
    app_id: AppId,
    first: Date,
    last: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<Vec<DayTotal>> {
    let (days, split) = per_day_apps(conn, first, last, start, tz)?;
    Ok(days
        .iter()
        .zip(split.iter())
        .map(|(&(day, range), m)| DayTotal {
            day,
            range,
            secs: m.get(&app_id).copied().unwrap_or(0),
        })
        .collect())
}

/// 所有应用的迷你趋势线（应用表格一次拿全）：app_id → 每天的秒数（与 `[first, last]` 对齐）。
pub fn app_trends(
    conn: &Connection,
    first: Date,
    last: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<HashMap<AppId, Vec<i64>>> {
    let (days, split) = per_day_apps(conn, first, last, start, tz)?;
    let mut out: HashMap<AppId, Vec<i64>> = HashMap::new();
    for (i, m) in split.iter().enumerate() {
        for (&app, &secs) in m {
            out.entry(app).or_insert_with(|| vec![0; days.len()])[i] = secs;
        }
    }
    Ok(out)
}

/// 周视图的堆叠柱：每天一根，Top `top_n` 应用各一段，其余合并成「其他」。
pub fn stacked_days(
    conn: &Connection,
    first: Date,
    last: Date,
    top_n: usize,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<StackedDays> {
    let (days, split) = per_day_apps(conn, first, last, start, tz)?;
    let mut totals: HashMap<AppId, i64> = HashMap::new();
    for m in &split {
        for (&app, &secs) in m {
            *totals.entry(app).or_insert(0) += secs;
        }
    }
    let mut ranked: Vec<AppUsage> = totals
        .into_iter()
        .map(|(app_id, secs)| AppUsage { app_id, secs })
        .collect();
    super::sort_usage(&mut ranked);
    let apps: Vec<AppId> = ranked.iter().take(top_n).map(|a| a.app_id).collect();
    let days = days
        .iter()
        .zip(split.iter())
        .map(|(&(day, range), m)| {
            let per_app: Vec<i64> = apps
                .iter()
                .map(|a| m.get(a).copied().unwrap_or(0))
                .collect();
            let total: i64 = m.values().sum();
            StackedDay {
                day,
                range,
                total,
                other: total - per_app.iter().sum::<i64>(),
                per_app,
            }
        })
        .collect();
    Ok(StackedDays { apps, days })
}

/// 热力图分级：0 = 没有记录；其余按占最大值的比例分 1–4 档。
pub fn heat_level(secs: i64, max: i64) -> u8 {
    if secs <= 0 || max <= 0 {
        return 0;
    }
    let q = (secs.min(max) * 4 + max - 1) / max; // 向上取整到 1..=4
    q.clamp(1, 4) as u8
}

/// `date` 所在月份的日历热力图（每天时长 + 5 档分级）。
pub fn month_heatmap(
    conn: &Connection,
    date: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<Vec<HeatDay>> {
    let (first, last) = daytime::month_bounds(date);
    let daily = daily_series(conn, first, last, start, tz)?;
    let max = daily.iter().map(|d| d.secs).max().unwrap_or(0);
    Ok(daily
        .iter()
        .map(|d| HeatDay {
            day: d.day,
            secs: d.secs,
            level: heat_level(d.secs, max),
        })
        .collect())
}

/// 与紧挨着的上一个同长度区间对比。
pub fn compare_previous(conn: &Connection, range: TimeRange) -> Result<PeriodCompare> {
    let previous_range = TimeRange::new(range.start - range.len(), range.start);
    let current_secs = screen_secs(conn, range)?;
    let previous_secs = screen_secs(conn, previous_range)?;
    Ok(PeriodCompare {
        current_secs,
        previous_secs,
        previous_range,
        delta_secs: current_secs - previous_secs,
    })
}

/// 日均时长：只按已经开始的天数平均（本周还剩的几天不算进去），至少按 1 天。
pub fn daily_average(daily: &[DayTotal], today: Date) -> i64 {
    let elapsed: Vec<&DayTotal> = daily.iter().filter(|d| d.day <= today).collect();
    let total: i64 = elapsed.iter().map(|d| d.secs).sum();
    total / (elapsed.len().max(1) as i64)
}

/// 屏幕使用页头部 + 应用表格需要的一切。`today` 用于计算日均（未来的天数不算）。
pub fn period_summary(
    conn: &Connection,
    first: Date,
    last: Date,
    today: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<PeriodSummary> {
    let range = TimeRange::from(daytime::days_range(first, last, start, tz));
    let daily = daily_series(conn, first, last, start, tz)?;
    let compare = compare_previous(conn, range)?;
    Ok(PeriodSummary {
        first,
        last,
        range,
        total_secs: compare.current_secs,
        daily_avg_secs: daily_average(&daily, today),
        daily,
        compare,
        apps: app_shares(conn, range)?,
    })
}
