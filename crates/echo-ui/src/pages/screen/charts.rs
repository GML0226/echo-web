//! 图表数据：日视图时间轴 + 每小时柱、周视图堆叠柱 + 纵轴刻度、月视图日历热力图、迷你趋势线。

use std::collections::HashMap;
use std::fmt::Write as _;

use echo_core::convert::format_duration;
use echo_core::daytime::{DayStart, TimeZone};
use echo_core::model::{AppId, FocusSpan, TimeRange};
use echo_core::stats::{self, period::heat_level};
use time::Date;

use super::period::{month_day, weekday_name};
use super::view::{app_name, clock};

pub use crate::pages::timeline::Segment;

/// 坐标轴刻度：`at` 是 0–1 的位置。
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    pub at: f32,
    pub label: String,
}

/// 单系列柱（每小时 / 每天）。`value` 是相对最大值的比例 0–1。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SimpleBar {
    pub value: f32,
    pub label: String,
    pub tip: String,
    pub highlight: bool,
    pub future: bool,
}

/// 堆叠柱里的一段：`base` / `size` 是相对纵轴最大值的比例。
#[derive(Debug, Clone, PartialEq)]
pub struct BarSeg {
    pub base: f32,
    pub size: f32,
    pub app_id: AppId,
    pub other: bool,
    /// 最上面一段（顶部圆角）
    pub top: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub label: String,
    pub sub: String,
    pub tip: String,
    pub today: bool,
    pub future: bool,
    pub segs: Vec<BarSeg>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HeatCell {
    /// 几号；0 表示月初 / 月末补齐的空格
    pub day: i32,
    pub level: i32,
    pub tip: String,
    pub today: bool,
    pub future: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LegendItem {
    pub app_id: AppId,
    pub name: String,
    pub other: bool,
}

pub fn timeline(
    spans: &[FocusSpan],
    range: TimeRange,
    names: &HashMap<AppId, String>,
    tz: &dyn TimeZone,
) -> Vec<Segment> {
    let len = range.len().max(1) as f32;
    stats::build_timeline(spans, stats::TIMELINE_MERGE_GAP_SECS)
        .into_iter()
        .filter_map(|t| {
            let (s, e) = range.clip(t.start, t.end)?;
            Some(Segment {
                start: (s - range.start) as f32 / len,
                end: (e - range.start) as f32 / len,
                app_id: t.app_id,
                tip: format!(
                    "{}\n{} – {} · {}",
                    app_name(names, t.app_id),
                    clock(s, tz),
                    clock(e, tz),
                    format_duration(e - s)
                ),
            })
        })
        .collect()
}

/// 时间轴下方的刻度：从一天的起点开始每 3 小时一个（共 9 个，首尾同一时刻）。
pub fn hour_ticks(start: DayStart) -> Vec<Tick> {
    (0..=8)
        .map(|i| Tick {
            at: i as f32 / 8.0,
            label: format!(
                "{}:{:02}",
                (u32::from(start.hour) + i * 3) % 24,
                start.minute
            ),
        })
        .collect()
}

/// 每小时的柱（输入已按一天的起点排好）。
pub fn hourly_bars(hours: &[i64; 24], start: DayStart) -> Vec<SimpleBar> {
    let max = hours.iter().copied().max().unwrap_or(0).max(1);
    hours
        .iter()
        .enumerate()
        .map(|(i, &secs)| {
            let h = (usize::from(start.hour) + i) % 24;
            SimpleBar {
                value: secs as f32 / max as f32,
                label: String::new(),
                tip: format!("{h}:00 – {}:00 · {}", (h + 1) % 24, short_duration(secs)),
                highlight: false,
                future: false,
            }
        })
        .collect()
}

/// 柱子 tooltip 用的时长（0 时写「没有使用」）。
pub fn short_duration(secs: i64) -> String {
    if secs <= 0 {
        "没有使用".to_string()
    } else {
        format_duration(secs)
    }
}

/// 纵轴：取一个好读的步长，让最高的柱子落在 3–4 格之内。返回（纵轴最大秒数，刻度）。
pub fn nice_axis(max_secs: i64) -> (i64, Vec<Tick>) {
    const STEPS: [i64; 12] = [
        300, 600, 900, 1200, 1800, 3600, 7200, 10800, 14400, 21600, 28800, 43200,
    ];
    let max = max_secs.max(1);
    let step = STEPS
        .iter()
        .copied()
        .find(|s| max <= s * 4)
        .unwrap_or(43200);
    let n = ((max + step - 1) / step).max(1);
    let axis = step * n;
    let ticks = (0..=n)
        .map(|k| {
            let v = k * step;
            Tick {
                at: v as f32 / axis as f32,
                label: axis_label(v),
            }
        })
        .collect();
    (axis, ticks)
}

fn axis_label(secs: i64) -> String {
    match secs {
        0 => "0".to_string(),
        s if s % 3600 == 0 => format!("{}h", s / 3600),
        s if s >= 3600 => format!("{}h{}m", s / 3600, s % 3600 / 60),
        s => format!("{}m", s / 60),
    }
}

/// 周视图：每天一根，Top 应用各一段（从下往上按排名），其余合并为「其他」放在最上面。
pub fn stacked_bars(
    days: &[(Date, TimeRange)],
    split: &[HashMap<AppId, i64>],
    top: &[AppId],
    today: Date,
    names: &HashMap<AppId, String>,
) -> (Vec<Bar>, Vec<Tick>) {
    let totals: Vec<i64> = split.iter().map(|m| m.values().sum()).collect();
    let (axis, ticks) = nice_axis(totals.iter().copied().max().unwrap_or(0));
    let axis = axis as f32;
    let bars = days
        .iter()
        .zip(split.iter())
        .zip(totals.iter())
        .map(|(((day, _), m), &total)| {
            let mut parts: Vec<(AppId, bool, i64)> = top
                .iter()
                .map(|id| (*id, false, m.get(id).copied().unwrap_or(0)))
                .collect();
            let other = total - parts.iter().map(|p| p.2).sum::<i64>();
            parts.push((0, true, other));
            parts.retain(|p| p.2 > 0);
            let mut base = 0.0;
            let count = parts.len();
            let segs = parts
                .iter()
                .enumerate()
                .map(|(k, &(app_id, other, secs))| {
                    let size = secs as f32 / axis;
                    let seg = BarSeg {
                        base,
                        size,
                        app_id,
                        other,
                        top: k + 1 == count,
                    };
                    base += size;
                    seg
                })
                .collect();
            let mut tip = format!(
                "{} {} · {}",
                month_day(*day, today.year()),
                weekday_name(*day),
                short_duration(total)
            );
            let mut ranked: Vec<(AppId, i64)> = m.iter().map(|(a, s)| (*a, *s)).collect();
            ranked.sort_by_key(|&(a, s)| (-s, a));
            for (a, s) in ranked.iter().take(3) {
                let _ = write!(tip, "\n{}  {}", app_name(names, *a), format_duration(*s));
            }
            Bar {
                label: weekday_name(*day).to_string(),
                sub: format!("{}/{}", u8::from(day.month()), day.day()),
                tip,
                today: *day == today,
                future: *day > today,
                segs,
            }
        })
        .collect();
    (bars, ticks)
}

/// 月视图日历热力图：周一开头，前后补空格到整周。返回（格子，每格对应的日期）。
pub fn heatmap(days: &[(Date, i64)], today: Date) -> (Vec<HeatCell>, Vec<Option<Date>>) {
    let Some(&(first, _)) = days.first() else {
        return (Vec::new(), Vec::new());
    };
    let max = days.iter().map(|d| d.1).max().unwrap_or(0);
    let lead = usize::from(first.weekday().number_days_from_monday());
    let blank = || HeatCell {
        day: 0,
        level: 0,
        tip: String::new(),
        today: false,
        future: false,
    };
    let mut cells: Vec<HeatCell> = (0..lead).map(|_| blank()).collect();
    let mut dates: Vec<Option<Date>> = vec![None; lead];
    for &(d, secs) in days {
        let future = d > today;
        let what = if future {
            "还没到".to_string()
        } else if secs > 0 {
            format_duration(secs)
        } else {
            "没有记录".to_string()
        };
        cells.push(HeatCell {
            day: i32::from(d.day()),
            level: i32::from(heat_level(secs, max)),
            tip: format!(
                "{} {} · {what}",
                month_day(d, today.year()),
                weekday_name(d)
            ),
            today: d == today,
            future,
        });
        dates.push(Some(d));
    }
    while !cells.len().is_multiple_of(7) {
        cells.push(blank());
        dates.push(None);
    }
    (cells, dates)
}

/// 迷你趋势线：`values` 依次排在 `slots` 个等距位置上（未来的天不画），视口 100 × 24。
/// 少于两个点时返回空字符串。
pub fn trend_path(values: &[i64], slots: usize) -> String {
    if values.len() < 2 || slots < 2 {
        return String::new();
    }
    let max = values.iter().copied().max().unwrap_or(0).max(1) as f32;
    let mut out = String::new();
    for (k, &v) in values.iter().enumerate() {
        let x = k as f32 * 100.0 / (slots - 1) as f32;
        // 上下各留 2，线宽不会被裁掉
        let y = 22.0 - v as f32 / max * 20.0;
        let cmd = if k == 0 { 'M' } else { 'L' };
        let _ = write!(out, "{cmd} {x:.1} {y:.1} ");
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_steps_are_readable() {
        let (axis, ticks) = nice_axis(5 * 3600 + 100);
        assert_eq!(axis, 6 * 3600);
        let labels: Vec<&str> = ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["0", "2h", "4h", "6h"]);
        let (axis, _) = nice_axis(40 * 60);
        assert_eq!(axis, 40 * 60);
        assert_eq!(nice_axis(0).0, 300);
    }

    #[test]
    fn trend_path_spans_viewbox() {
        assert_eq!(trend_path(&[0, 10], 2), "M 0.0 22.0 L 100.0 2.0");
        assert_eq!(trend_path(&[5], 7), "");
        // 未来的天不画：两个点只占前 1/3
        assert_eq!(trend_path(&[1, 1], 4), "M 0.0 2.0 L 33.3 2.0");
    }
}
