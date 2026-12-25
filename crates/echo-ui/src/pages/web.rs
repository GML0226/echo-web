//! 网站统计页：今天 / 本周 / 本月的网站总时长、域名排行、时间分布与页面明细。
//!
//! 数据流：进入页面、切换期间或每 5 秒定时刷新时，直接从只读数据库查询 `web_span`，
//! 由 `echo_core::web::summary` 聚合后在界面线程写入 `WebData`。网页时长是浏览器应用时长的子集，
//! 不参与屏幕总时长统计，避免重复计数。

use std::cell::Cell;
use std::rc::Rc;

use echo_core::daytime::{self, ConfiguredTz, DayStart, TimeZone};
use echo_core::model::TimeRange;
use echo_core::web;
use slint::{ComponentHandle, ModelRc, VecModel};
use time::Date;

use super::screen::period::{Mode, Period, weekday_name};
use crate::app::AppCtx;
use crate::clock::now_unix;
use crate::{AppWindow, Page, Router, WebBar, WebData, WebPageRow, WebSiteRow, WebStat};

struct Bucket {
    range: TimeRange,
    /// 完整标签，用于 tooltip 和「最活跃」说明
    label: String,
    /// 坐标轴上的短标签
    axis: String,
    /// 最活跃统计的补充说明（周：月日；月：星期；日：空）
    detail: String,
    show_axis: bool,
}

struct WebState {
    ui: slint::Weak<AppWindow>,
    ctx: Rc<AppCtx>,
    mode: Cell<Mode>,
    timer: slint::Timer,
}

thread_local! {
    /// 页面状态需要活到进程结束；回调和定时器只持有 Weak，避免与 timer 形成引用环。
    static STATE: std::cell::RefCell<Option<Rc<WebState>>> = const { std::cell::RefCell::new(None) };
}

pub fn setup(ui: &AppWindow, ctx: &Rc<AppCtx>) {
    let state = Rc::new(WebState {
        ui: ui.as_weak(),
        ctx: ctx.clone(),
        mode: Cell::new(Mode::Week),
        timer: slint::Timer::default(),
    });
    STATE.with(|s| *s.borrow_mut() = Some(state.clone()));

    {
        let weak = Rc::downgrade(&state);
        ui.global::<WebData>().on_select_period(move |index| {
            if let Some(state) = weak.upgrade() {
                let mode = Mode::from_index(index);
                if state.mode.get() != mode {
                    state.mode.set(mode);
                    state.refresh();
                }
            }
        });
    }

    {
        let weak = Rc::downgrade(&state);
        ctx.on_page_shown(move |page| {
            if page == Page::Web
                && let Some(state) = weak.upgrade()
            {
                state.refresh();
            }
        });
    }

    let weak = Rc::downgrade(&state);
    state.timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_secs(5),
        move || {
            if let Some(state) = weak.upgrade()
                && let Some(ui) = state.ui.upgrade()
                && ui.global::<Router>().get_current() == Page::Web
                && super::home::window_visible()
            {
                state.refresh();
            }
        },
    );
}

impl WebState {
    fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let cfg = self.ctx.config().clone();
        let start = cfg.day_start();
        let tz = cfg.record.time_zone();
        let now = now_unix();
        let today = daytime::logical_day(now, start, &tz);
        let mode = self.mode.get();
        let period = Period::containing(mode, today);
        let range = TimeRange::from(daytime::days_range(period.first, period.last, start, &tz));
        let buckets = build_buckets(mode, &period, range, start, &tz);
        let summary_buckets: Vec<(String, TimeRange)> = buckets
            .iter()
            .map(|b| (b.label.clone(), b.range))
            .collect();
        let summary = self
            .ctx
            .with_db(|db| web::summary(db.conn(), range, &summary_buckets))
            .and_then(|result| result.ok());

        let d = ui.global::<WebData>();
        d.set_loading(false);
        d.set_enabled(cfg.web.enabled);
        d.set_period(mode.index());
        d.set_range_label(period.label(today).into());
        d.set_total_caption(
            match mode {
                Mode::Day => "今天的网站时间",
                Mode::Week => "本周的网站时间",
                Mode::Month => "本月的网站时间",
            }
            .into(),
        );
        d.set_series_caption(
            match mode {
                Mode::Day => "每根柱子是一小时，悬停查看具体时长",
                Mode::Week | Mode::Month => "每根柱子是一天，悬停查看具体时长",
            }
            .into(),
        );

        match summary {
            Some(s) if s.total_secs > 0 => apply_summary(&d, &s, mode, &buckets, today, start, &tz),
            _ => apply_empty(&d),
        }
    }
}

fn build_buckets(
    mode: Mode,
    period: &Period,
    range: TimeRange,
    start: DayStart,
    tz: &ConfiguredTz,
) -> Vec<Bucket> {
    let mut buckets = Vec::new();
    match mode {
        Mode::Day => {
            for i in 0..24i64 {
                let s = range.start + i * 3600;
                if s >= range.end {
                    break;
                }
                let e = (s + 3600).min(range.end);
                let label = clock_label(s, tz);
                buckets.push(Bucket {
                    range: TimeRange::new(s, e),
                    label: label.clone(),
                    axis: label,
                    detail: String::new(),
                    show_axis: i % 4 == 0 || s + 3600 >= range.end,
                });
            }
        }
        Mode::Week | Mode::Month => {
            let mut day = period.first;
            let mut index = 0usize;
            while day <= period.last {
                let (s, e) = daytime::day_range(day, start, tz);
                let (axis, detail, show_axis) = match mode {
                    Mode::Week => (
                        weekday_name(day).to_string(),
                        format!("{}月{}日", u8::from(day.month()), day.day()),
                        true,
                    ),
                    Mode::Month => (
                        format!("{}日", day.day()),
                        weekday_name(day).to_string(),
                        index % 5 == 0 || day == period.last,
                    ),
                    Mode::Day => unreachable!(),
                };
                buckets.push(Bucket {
                    range: TimeRange::new(s, e),
                    label: format!(
                        "{}月{}日 {}",
                        u8::from(day.month()),
                        day.day(),
                        weekday_name(day)
                    ),
                    axis,
                    detail,
                    show_axis,
                });
                index += 1;
                day = daytime::next_day(day);
            }
        }
    }
    buckets
}

fn apply_summary(
    d: &WebData,
    s: &web::WebSummary,
    mode: Mode,
    buckets: &[Bucket],
    today: Date,
    start: DayStart,
    tz: &ConfiguredTz,
) {
    let total = s.total_secs.max(0);
    d.set_has_data(true);
    d.set_total_hours((total / 3600) as i32);
    d.set_total_minutes(((total % 3600) / 60) as i32);
    d.set_subminute(total > 0 && total < 60);
    d.set_total_detail(
        format!(
            "来自 {} 个网站 · {} 条记录片段",
            s.site_count, s.event_count
        )
        .into(),
    );

    let site_rows: Vec<WebSiteRow> = s
        .sites
        .iter()
        .take(12)
        .map(|site| WebSiteRow {
            domain: site.domain.clone().into(),
            duration: format_duration(site.secs).into(),
            share: if total > 0 {
                site.secs as f32 / total as f32
            } else {
                0.0
            },
            pages: site.pages as i32,
        })
        .collect();
    d.set_sites(ModelRc::new(VecModel::from(site_rows)));
    d.set_sites_note(
        if s.sites.len() > 12 {
            format!("显示前 12 个，共 {} 个网站", s.site_count)
        } else {
            String::new()
        }
        .into(),
    );

    let page_rows: Vec<WebPageRow> = s
        .pages
        .iter()
        .take(10)
        .map(|page| WebPageRow {
            title: page.title.clone().into(),
            url_line: page
                .url
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .to_string()
                .into(),
            duration: format_duration(page.secs).into(),
            last_seen: format_last_seen(page.last_seen, today, start, tz).into(),
        })
        .collect();
    d.set_pages(ModelRc::new(VecModel::from(page_rows)));

    let max_secs = s.series.iter().map(|b| b.secs).max().unwrap_or(0);
    let bars: Vec<WebBar> = buckets
        .iter()
        .zip(s.series.iter())
        .map(|(bucket, series)| WebBar {
            value: if max_secs > 0 {
                series.secs.max(0) as f32 / max_secs as f32
            } else {
                0.0
            },
            label: bucket.axis.clone().into(),
            tip: format!("{} · {}", bucket.label, format_duration(series.secs)).into(),
            show_label: bucket.show_axis,
        })
        .collect();
    d.set_series(ModelRc::new(VecModel::from(bars)));

    let stat_a = match s.sites.first() {
        Some(site) => WebStat {
            label: "最常停留".into(),
            value: site.domain.clone().into(),
            sub: format_duration(site.secs).into(),
        },
        None => WebStat {
            label: "最常停留".into(),
            value: "—".into(),
            sub: "".into(),
        },
    };
    let stat_b = match s
        .series
        .iter()
        .enumerate()
        .max_by_key(|(_, bucket)| bucket.secs)
    {
        Some((index, bucket)) if bucket.secs > 0 => {
            let b = &buckets[index];
            let label = match mode {
                Mode::Day => "最活跃时段",
                Mode::Week | Mode::Month => "最活跃",
            };
            let sub = if b.detail.is_empty() {
                format_duration(bucket.secs)
            } else {
                format!("{} · {}", b.detail, format_duration(bucket.secs))
            };
            WebStat {
                label: label.into(),
                value: b.axis.clone().into(),
                sub: sub.into(),
            }
        }
        _ => WebStat {
            label: "最活跃".into(),
            value: "—".into(),
            sub: "".into(),
        },
    };
    d.set_stat_a(stat_a);
    d.set_stat_b(stat_b);
}

fn apply_empty(d: &WebData) {
    d.set_has_data(false);
    d.set_total_hours(0);
    d.set_total_minutes(0);
    d.set_subminute(false);
    d.set_total_detail("".into());
    d.set_sites(ModelRc::default());
    d.set_sites_note("".into());
    d.set_pages(ModelRc::default());
    d.set_series(ModelRc::default());
    d.set_stat_a(WebStat {
        label: "最常停留".into(),
        value: "—".into(),
        sub: "".into(),
    });
    d.set_stat_b(WebStat {
        label: "最活跃".into(),
        value: "—".into(),
        sub: "".into(),
    });
}

fn clock_label(ts: i64, tz: &dyn TimeZone) -> String {
    let local = ts + i64::from(tz.offset_at(ts));
    let hour = local.rem_euclid(86_400) / 3600;
    let minute = local.rem_euclid(3600) / 60;
    format!("{hour:02}:{minute:02}")
}

fn format_last_seen(ts: i64, today: Date, start: DayStart, tz: &ConfiguredTz) -> String {
    let day = daytime::logical_day(ts, start, tz);
    let clock = clock_label(ts, tz);
    if day == today {
        format!("今天 {clock}")
    } else {
        format!("{}月{}日 {clock}", u8::from(day.month()), day.day())
    }
}

fn format_duration(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        return format!("{secs} 秒");
    }
    let minutes = secs / 60;
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours > 0 {
        if rest > 0 {
            format!("{hours} 小时 {rest} 分")
        } else {
            format!("{hours} 小时")
        }
    } else {
        format!("{rest} 分钟")
    }
}
