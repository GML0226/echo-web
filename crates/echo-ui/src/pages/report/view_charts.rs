//! 带图的两张卡：最忙的一天（每日 / 每月柱状图）、最晚的一次（一天的时间轨道）。

use echo_core::config::ClockTime;
use echo_core::daytime::DayStart;
use echo_core::report::{Report, ReportKind};

use super::view::{Bar, Card, Kind, compare_text_daily, day_label};

const WEEKDAY_SHORT: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];

/// 柱子：周报 7 根（周几）、月报每天一根（标 1 / 10 / 20 / 月末）、年度每月一根（标 1 / 4 / 7 / 10 月）。
pub fn bars(r: &Report) -> Vec<Bar> {
    let values: Vec<(i64, String, bool)> = match r.kind {
        ReportKind::Year => {
            let mut months = [0i64; 12];
            for d in &r.daily {
                months[usize::from(u8::from(d.day.month())) - 1] += d.secs.max(0);
            }
            let top = months.iter().copied().max().unwrap_or(0);
            months
                .iter()
                .enumerate()
                .map(|(m, &v)| {
                    let label = if m % 3 == 0 {
                        format!("{} 月", m + 1)
                    } else {
                        String::new()
                    };
                    (v, label, top > 0 && v == top)
                })
                .collect()
        }
        kind => {
            let busiest = r.busiest_day.map(|d| d.day);
            let n = r.daily.len();
            r.daily
                .iter()
                .enumerate()
                .map(|(k, d)| {
                    let label = match kind {
                        ReportKind::Week => WEEKDAY_SHORT[k % 7].to_string(),
                        _ if k == 0 || d.day.day() % 10 == 0 || k + 1 == n => {
                            d.day.day().to_string()
                        }
                        _ => String::new(),
                    };
                    (d.secs.max(0), label, Some(d.day) == busiest)
                })
                .collect()
        }
    };
    let max = values.iter().map(|v| v.0).max().unwrap_or(0).max(1) as f32;
    values
        .into_iter()
        .map(|(v, label, highlight)| Bar {
            value: v as f32 / max,
            label,
            highlight,
        })
        .collect()
}

pub fn busiest(r: &Report) -> Card {
    let mut c = Card::new(Kind::Busiest, "最忙的一天");
    c.lead = format!("{}最忙的是", r.kind.noun());
    match r.busiest_day {
        Some(d) => {
            c.detail = day_label(d.day);
            c.set_duration(d.secs);
            c.chip = compare_text_daily(d.secs, r.daily_avg_secs);
        }
        None => {
            c.detail = "这段时间还没有记录".into();
            c.hero_text = "—".into();
        }
    }
    c.bars = bars(r);
    c.note = match r.kind {
        ReportKind::Year => "每个月的屏幕时间".into(),
        _ => "每天的屏幕时间".into(),
    };
    c
}

/// 轨道刻度：一天起点、中点、次日起点。
pub fn ticks(start: DayStart) -> Vec<String> {
    let clock = |secs: i64| {
        let s = secs.rem_euclid(86_400);
        format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
    };
    vec![
        clock(start.secs()),
        clock(start.secs() + 12 * 3600),
        format!("次日 {}", clock(start.secs())),
    ]
}

/// 「那天…」：过了午夜（但还在同一个逻辑日）时说「忙到了第二天」，其余只说时刻。
pub fn latest_note(clock: ClockTime, start: DayStart) -> String {
    let secs = i64::from(clock.hour) * 3600 + i64::from(clock.minute) * 60;
    if secs < start.secs() {
        "那天忙到了第二天，辛苦啦".to_string()
    } else {
        format!("那天 {clock} 之后，电脑就去休息了")
    }
}

pub fn latest(r: &Report, pos: Option<f64>, start: DayStart) -> Card {
    let mut c = Card::new(Kind::Latest, "最晚的一次");
    c.lead = format!("{}最晚和屏幕说晚安，是在", r.kind.noun());
    match r.latest_use {
        Some(l) => {
            c.hero_text = l.clock.to_string();
            c.detail = day_label(l.day);
            c.marker = pos.unwrap_or(-1.0).clamp(-1.0, 1.0) as f32;
            c.ticks = ticks(start);
            c.note = latest_note(l.clock, start);
        }
        None => {
            c.hero_text = "—".into();
            c.detail = "这段时间还没有记录".into();
        }
    }
    c
}
