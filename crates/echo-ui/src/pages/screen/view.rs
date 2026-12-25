//! 把一段期间的前台区间整理成屏幕使用页要显示的东西（纯计算，不碰数据库和界面）。
//!
//! 图表部分见 [`super::charts`]，单个应用详情见 [`super::detail`]。

use std::collections::HashMap;

use echo_core::convert::format_duration;
use echo_core::daytime::{self, DayStart, TimeZone};
use echo_core::model::{AppId, AppUsage, FocusSpan, TimeRange};
use echo_core::stats::{self, app_detail, period as sp};
use time::Date;

use super::charts::{self, Bar, HeatCell, LegendItem, Segment, SimpleBar, Tick};
use super::period::{Mode, Period};

/// 周视图堆叠柱里单独着色的应用数，其余合并为「其他」。
pub const STACK_TOP_N: usize = 5;
/// 日视图图例最多列出的应用数。
pub const LEGEND_TOP_N: usize = 6;

pub struct Inputs<'a> {
    pub period: Period,
    pub today: Date,
    pub now: i64,
    pub day_start: DayStart,
    pub tz: &'a dyn TimeZone,
    /// 已裁剪到期间内、按开始时间排序的前台区间（含 daemon 未落盘的部分）
    pub spans: &'a [FocusSpan],
    /// 对比期间的秒数（当前期间只比到同一时刻）
    pub prev_secs: i64,
    /// 最早一条记录的时间（日均不算在它之前的天）
    pub earliest: Option<i64>,
    pub names: &'a HashMap<AppId, String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stat {
    pub label: String,
    pub value: String,
    pub sub: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppRow {
    pub app_id: AppId,
    pub name: String,
    pub secs: i64,
    pub duration: String,
    pub percent: String,
    pub share: f32,
    /// 迷你趋势线（Path 命令，视口 100 × 24）
    pub trend: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenView {
    pub has_data: bool,
    pub current: bool,
    pub total_caption: String,
    pub total_secs: i64,
    pub compare: String,
    pub stat_a: Stat,
    pub stat_b: Stat,
    // 日视图
    pub timeline: Vec<Segment>,
    pub hour_ticks: Vec<Tick>,
    pub hourly: Vec<SimpleBar>,
    /// 现在在时间轴上的位置（0–1），不是今天时为 -1
    pub now_at: f32,
    // 周视图
    pub bars: Vec<Bar>,
    pub y_ticks: Vec<Tick>,
    // 月视图
    pub heat: Vec<HeatCell>,
    pub heat_days: Vec<Option<Date>>,
    pub legend: Vec<LegendItem>,
    pub apps: Vec<AppRow>,
}

pub fn app_name(names: &HashMap<AppId, String>, id: AppId) -> String {
    names
        .get(&id)
        .cloned()
        .unwrap_or_else(|| format!("应用 #{id}"))
}

/// `9:05`
pub fn clock(ts: i64, tz: &dyn TimeZone) -> String {
    let s = daytime::local_secs_of_day(ts, tz);
    format!("{}:{:02}", s / 3600, s % 3600 / 60)
}

/// 占比文字：`32%`、`<1%`。
pub fn percent(share: f64) -> String {
    let p = share * 100.0;
    if p > 0.0 && p < 1.0 {
        "<1%".to_string()
    } else {
        format!("{}%", p.round() as i64)
    }
}

pub fn compare_text(period: &Period, current: bool, cur: i64, prev: i64) -> String {
    let noun = period.compare_noun(current);
    if prev <= 0 {
        return if cur > 0 {
            format!("{noun}没有记录")
        } else {
            String::new()
        };
    }
    let delta = cur - prev;
    if delta.abs() < 60 {
        format!("与{noun}持平")
    } else if delta > 0 {
        format!("比{noun}多 {}", format_duration(delta))
    } else {
        format!("比{noun}少 {}", format_duration(-delta))
    }
}

/// 每个逻辑日的区间。
pub fn day_ranges(p: &Period, start: DayStart, tz: &dyn TimeZone) -> Vec<(Date, TimeRange)> {
    sp::day_ranges(p.first, p.last, start, tz)
}

/// 各应用合计，按时长降序。
pub fn usage(spans: &[FocusSpan]) -> Vec<AppUsage> {
    let mut m: HashMap<AppId, i64> = HashMap::new();
    for s in spans {
        *m.entry(s.app_id).or_insert(0) += s.end_ts - s.start_ts;
    }
    let mut v: Vec<AppUsage> = m
        .into_iter()
        .map(|(app_id, secs)| AppUsage { app_id, secs })
        .collect();
    stats::sort_usage(&mut v);
    v
}

/// 本地 0–23 时的秒数，按「一天的起点」重新排序（第 0 个是起点那个小时）。
pub fn hours_from_start(spans: &[FocusSpan], start: DayStart, tz: &dyn TimeZone) -> [i64; 24] {
    let raw = app_detail::hourly_secs(spans, tz);
    let mut out = [0; 24];
    for (i, v) in out.iter_mut().enumerate() {
        *v = raw[(usize::from(start.hour) + i) % 24];
    }
    out
}

pub fn build(i: &Inputs) -> ScreenView {
    let p = &i.period;
    let current = p.contains(i.today);
    let days = day_ranges(p, i.day_start, i.tz);
    let split = sp::split_by_days(i.spans, &days);
    let apps = usage(i.spans);
    let total: i64 = apps.iter().map(|a| a.secs).sum();
    let shares = sp::to_shares(&apps);

    let mut v = ScreenView {
        has_data: total > 0,
        current,
        total_caption: p.total_caption(current).to_string(),
        total_secs: total,
        compare: compare_text(p, current, total, i.prev_secs),
        now_at: -1.0,
        ..Default::default()
    };

    // 汇总的两个小数字
    v.stat_b = match shares.first() {
        Some(top) => Stat {
            label: "最常用".into(),
            value: app_name(i.names, top.app_id),
            sub: format!("{} · {}", format_duration(top.secs), percent(top.share)),
        },
        None => Stat::default(),
    };
    v.stat_a = if p.mode == Mode::Day {
        let streak = app_detail::longest_streak(i.spans, None, app_detail::FOCUS_STREAK_GAP_SECS);
        match streak {
            Some(s) => Stat {
                label: "最长连续专注".into(),
                value: format_duration(s.secs()),
                sub: format!(
                    "{} · {} 开始",
                    app_name(i.names, s.app_id),
                    clock(s.start, i.tz)
                ),
            },
            None => Stat::default(),
        }
    } else {
        // 只按已经开始、且在第一条记录之后的天数平均
        let counted: Vec<i64> = days
            .iter()
            .zip(split.iter())
            .filter(|((d, r), _)| *d <= i.today && i.earliest.is_none_or(|e| r.end > e))
            .map(|(_, m)| m.values().sum())
            .collect();
        let n = counted.len().max(1) as i64;
        Stat {
            label: "日均".into(),
            value: format_duration(counted.iter().sum::<i64>() / n),
            sub: format!("按 {n} 天计算"),
        }
    };

    match p.mode {
        Mode::Day => {
            let range = days[0].1;
            v.timeline = charts::timeline(i.spans, range, i.names, i.tz);
            v.hour_ticks = charts::hour_ticks(i.day_start);
            v.hourly =
                charts::hourly_bars(&hours_from_start(i.spans, i.day_start, i.tz), i.day_start);
            if range.contains(i.now) {
                v.now_at = (i.now - range.start) as f32 / range.len().max(1) as f32;
            }
            v.legend = apps
                .iter()
                .take(LEGEND_TOP_N)
                .map(|a| LegendItem {
                    app_id: a.app_id,
                    name: app_name(i.names, a.app_id),
                    other: false,
                })
                .collect();
        }
        Mode::Week => {
            let top: Vec<AppId> = apps.iter().take(STACK_TOP_N).map(|a| a.app_id).collect();
            let (bars, ticks) = charts::stacked_bars(&days, &split, &top, i.today, i.names);
            v.bars = bars;
            v.y_ticks = ticks;
            v.legend = top
                .iter()
                .map(|&id| LegendItem {
                    app_id: id,
                    name: app_name(i.names, id),
                    other: false,
                })
                .collect();
            if apps.len() > top.len() {
                v.legend.push(LegendItem {
                    app_id: 0,
                    name: "其他".into(),
                    other: true,
                });
            }
        }
        Mode::Month => {
            let secs: Vec<(Date, i64)> = days
                .iter()
                .zip(split.iter())
                .map(|((d, _), m)| (*d, m.values().sum()))
                .collect();
            let (cells, dates) = charts::heatmap(&secs, i.today);
            v.heat = cells;
            v.heat_days = dates;
        }
    }

    v.apps = shares
        .iter()
        .map(|s| {
            let series: Vec<i64> = if p.mode == Mode::Day {
                let mine: Vec<FocusSpan> = i
                    .spans
                    .iter()
                    .filter(|f| f.app_id == s.app_id)
                    .copied()
                    .collect();
                hours_from_start(&mine, i.day_start, i.tz).to_vec()
            } else {
                days.iter()
                    .zip(split.iter())
                    .filter(|((d, _), _)| *d <= i.today)
                    .map(|(_, m)| m.get(&s.app_id).copied().unwrap_or(0))
                    .collect()
            };
            let slots = if p.mode == Mode::Day { 24 } else { days.len() };
            AppRow {
                app_id: s.app_id,
                name: app_name(i.names, s.app_id),
                secs: s.secs,
                duration: format_duration(s.secs),
                percent: percent(s.share),
                share: s.share as f32,
                trend: charts::trend_path(&series, slots),
            }
        })
        .collect();
    v
}
