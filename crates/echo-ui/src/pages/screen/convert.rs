//! 纯数据（[`view`] / [`detail`] / [`charts`]）→ Slint 结构体。只在界面线程用。

use slint::{Image, ModelRc, SharedString, VecModel};

use super::charts::{Bar, HeatCell, LegendItem, SimpleBar, Tick};
use super::detail::DetailView;
use super::view::{self, ScreenView};
use crate::{
    ScreenAppRow, ScreenBar, ScreenBarSeg, ScreenData, ScreenDetail, ScreenHeatCell,
    ScreenLegendItem, ScreenSimpleBar, ScreenStat, ScreenTick,
};

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn id(app_id: i64) -> i32 {
    i32::try_from(app_id).unwrap_or(i32::MAX)
}

/// 没有图标时显示的首字。
fn initial(name: &str) -> SharedString {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_default()
        .into()
}

pub fn app_row(r: &view::AppRow, icon: Option<Image>) -> ScreenAppRow {
    ScreenAppRow {
        app_id: id(r.app_id),
        name: r.name.as_str().into(),
        has_icon: icon.is_some(),
        icon: icon.unwrap_or_default(),
        initial: initial(&r.name),
        duration: r.duration.as_str().into(),
        percent: r.percent.as_str().into(),
        share: r.share,
        trend: r.trend.as_str().into(),
    }
}

fn simple(v: &[SimpleBar]) -> ModelRc<ScreenSimpleBar> {
    model(
        v.iter()
            .map(|b| ScreenSimpleBar {
                value: b.value,
                label: b.label.as_str().into(),
                tip: b.tip.as_str().into(),
                highlight: b.highlight,
                future: b.future,
            })
            .collect(),
    )
}

fn ticks(v: &[Tick]) -> ModelRc<ScreenTick> {
    model(
        v.iter()
            .map(|t| ScreenTick {
                at: t.at,
                label: t.label.as_str().into(),
            })
            .collect(),
    )
}

fn bars(v: &[Bar]) -> ModelRc<ScreenBar> {
    model(
        v.iter()
            .map(|b| ScreenBar {
                label: b.label.as_str().into(),
                sub: b.sub.as_str().into(),
                tip: b.tip.as_str().into(),
                today: b.today,
                future: b.future,
                segs: model(
                    b.segs
                        .iter()
                        .map(|s| ScreenBarSeg {
                            base: s.base,
                            size: s.size,
                            app_id: id(s.app_id),
                            other: s.other,
                            top: s.top,
                        })
                        .collect(),
                ),
            })
            .collect(),
    )
}

fn heat(v: &[HeatCell]) -> ModelRc<ScreenHeatCell> {
    model(
        v.iter()
            .map(|c| ScreenHeatCell {
                day: c.day,
                level: c.level,
                tip: c.tip.as_str().into(),
                today: c.today,
                future: c.future,
            })
            .collect(),
    )
}

fn legend(v: &[LegendItem]) -> ModelRc<ScreenLegendItem> {
    model(
        v.iter()
            .map(|l| ScreenLegendItem {
                app_id: id(l.app_id),
                name: l.name.as_str().into(),
                other: l.other,
            })
            .collect(),
    )
}

fn stat(s: &view::Stat) -> ScreenStat {
    ScreenStat {
        label: s.label.as_str().into(),
        value: s.value.as_str().into(),
        sub: s.sub.as_str().into(),
    }
}

pub fn apply_view(d: &ScreenData, v: &ScreenView, old: &ScreenView) {
    d.set_has_data(v.has_data);
    d.set_total_caption(v.total_caption.as_str().into());
    let mins = v.total_secs.max(0) / 60;
    d.set_total_hours((mins / 60) as i32);
    d.set_total_minutes((mins % 60) as i32);
    d.set_compare(v.compare.as_str().into());
    d.set_stat_a(stat(&v.stat_a));
    d.set_stat_b(stat(&v.stat_b));
    d.set_now_at(v.now_at);

    // ModelRc 按身份比较。时钟走动或切回页面时，不要连未改变的图表一起重建。
    if v.timeline != old.timeline {
        d.set_timeline(crate::pages::timeline::model(&v.timeline));
    }
    if v.hour_ticks != old.hour_ticks {
        d.set_hour_ticks(ticks(&v.hour_ticks));
    }
    if v.hourly != old.hourly {
        d.set_hourly(simple(&v.hourly));
    }
    if v.bars != old.bars {
        d.set_bars(bars(&v.bars));
    }
    if v.y_ticks != old.y_ticks {
        d.set_y_ticks(ticks(&v.y_ticks));
    }
    if v.heat != old.heat {
        d.set_heat(heat(&v.heat));
    }
    if v.legend != old.legend {
        d.set_legend(legend(&v.legend));
    }
}

pub fn detail(v: &DetailView, icon: Option<Image>) -> ScreenDetail {
    ScreenDetail {
        app: app_row(
            &view::AppRow {
                app_id: v.app_id,
                name: v.name.clone(),
                ..Default::default()
            },
            icon,
        ),
        loading: false,
        has_data: v.has_data,
        total: v.total.as_str().into(),
        share: v.share.as_str().into(),
        first_seen: v.first_seen.as_str().into(),
        first_seen_sub: v.first_seen_sub.as_str().into(),
        longest: v.longest.as_str().into(),
        longest_sub: v.longest_sub.as_str().into(),
        daily_title: v.daily_title.as_str().into(),
        daily: simple(&v.daily),
        hourly: simple(&v.hourly),
    }
}
