//! [`view::Card`] → Slint 的 `ReportCardData`（界面和离屏出图共用）。

use std::rc::Rc;

use echo_core::model::AppId;
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use super::long::Long;
use super::view::{self, Bar, Card, Kind, Pose};
use crate::{
    BoboPose, LongApp, LongKey, LongPart, LongRecord, LongTile, ReportBar, ReportCardData,
    ReportCardKind, ReportLongData, ReportRow,
};

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(items)))
}

fn kind(k: Kind) -> ReportCardKind {
    match k {
        Kind::Cover => ReportCardKind::Cover,
        Kind::Highlights => ReportCardKind::Highlights,
        Kind::Total => ReportCardKind::Total,
        Kind::Apps => ReportCardKind::Apps,
        Kind::Busiest => ReportCardKind::Busiest,
        Kind::Latest => ReportCardKind::Latest,
        Kind::Keyboard => ReportCardKind::Keyboard,
        Kind::Mouse => ReportCardKind::Mouse,
        Kind::Summary => ReportCardKind::Summary,
    }
}

fn pose(p: Pose) -> BoboPose {
    match p {
        Pose::Glasses => BoboPose::Glasses,
        Pose::Wave => BoboPose::Wave,
        Pose::Celebrate => BoboPose::Celebrate,
    }
}

fn row(r: view::Row) -> ReportRow {
    ReportRow {
        label: r.label.into(),
        value: r.value.into(),
        sub: r.sub.into(),
        color_id: r.color_id,
        initial: r.initial.into(),
        share: r.share,
        keys: model(r.keys.into_iter().map(SharedString::from).collect()),
    }
}

fn bars(v: Vec<Bar>) -> ModelRc<ReportBar> {
    model(
        v.into_iter()
            .map(|b| ReportBar {
                value: b.value,
                label: b.label.into(),
                highlight: b.highlight,
            })
            .collect(),
    )
}

fn icon(png: &[u8]) -> Option<Image> {
    let (w, h, rgba) = crate::pages::home::png::decode_rgba(png)?;
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
    Some(Image::from_rgba8(buf))
}

/// 长图版 → Slint（在界面线程或出图子进程里调用：要解码图标）。
pub fn long_to_slint(l: Long, icons: &[(AppId, Vec<u8>)]) -> ReportLongData {
    let t = l.total;
    ReportLongData {
        kind_title: l.kind_title.into(),
        period: l.period.into(),
        together: l.together.into(),
        total_lead: l.total_lead.into(),
        n1: t.n1,
        u1: t.u1.into(),
        show_n2: t.show_n2,
        n2: t.n2,
        u2: t.u2.into(),
        compare: l.compare.into(),
        total_note: l.total_note.into(),
        tiles: model(
            l.tiles
                .into_iter()
                .map(|t| LongTile {
                    icon: t.icon,
                    label: t.label.into(),
                    value: t.value.into(),
                    unit: t.unit.into(),
                    sub: t.sub.into(),
                })
                .collect(),
        ),
        daily_title: l.daily_title.into(),
        daily_caption: l.daily_caption.into(),
        daily: bars(l.daily),
        daily_avg: l.daily_avg,
        daily_avg_label: l.daily_avg_label.into(),
        weekday: bars(l.weekday),
        weekday_caption: l.weekday_caption.into(),
        hourly: bars(l.hourly),
        hourly_caption: l.hourly_caption.into(),
        persona: l.persona.into(),
        parts: model(
            l.parts
                .into_iter()
                .map(|p| LongPart {
                    label: p.label.into(),
                    hours: p.hours.into(),
                    percent: p.percent.into(),
                    share: p.share,
                    start: p.start,
                })
                .collect(),
        ),
        apps_caption: l.apps_caption.into(),
        apps: model(
            l.apps
                .into_iter()
                .map(|a| {
                    let img = icons
                        .iter()
                        .find(|(id, _)| *id == a.app_id)
                        .and_then(|(_, png)| icon(png));
                    LongApp {
                        rank: a.rank,
                        name: a.name.into(),
                        has_icon: img.is_some(),
                        icon: img.unwrap_or_default(),
                        initial: a.initial.into(),
                        color_id: a.color_id,
                        duration: a.duration.into(),
                        percent: a.percent.into(),
                        share: a.share,
                    }
                })
                .collect(),
        ),
        records: model(
            l.records
                .into_iter()
                .map(|r| LongRecord {
                    icon: r.icon,
                    label: r.label.into(),
                    value: r.value.into(),
                    sub: r.sub.into(),
                })
                .collect(),
        ),
        keys: l.keys,
        keys_note: l.keys_note.into(),
        top_keys: model(
            l.top_keys
                .into_iter()
                .map(|k| LongKey {
                    key: k.key.into(),
                    count: k.count.into(),
                    share: k.share,
                })
                .collect(),
        ),
        shortcuts: model(l.shortcuts.into_iter().map(row).collect()),
        mouse: l.mouse,
        mouse_decimals: l.mouse_decimals,
        mouse_unit: l.mouse_unit.into(),
        mouse_rows: model(l.mouse_rows.into_iter().map(row).collect()),
        summary: l.summary.into(),
        signoff: l.signoff.into(),
        bobo: pose(l.bobo),
        footer: l.footer.into(),
    }
}

pub fn to_slint(c: Card) -> ReportCardData {
    ReportCardData {
        kind: kind(c.kind),
        eyebrow: c.eyebrow.into(),
        index: c.index.into(),
        lead: c.lead.into(),
        hero_text: c.hero_text.into(),
        n1: c.n1,
        n1_decimals: c.n1_decimals,
        u1: c.u1.into(),
        show_n2: c.show_n2,
        n2: c.n2,
        u2: c.u2.into(),
        detail: c.detail.into(),
        chip: c.chip.into(),
        note: c.note.into(),
        rows: model(c.rows.into_iter().map(row).collect()),
        bars: bars(c.bars),
        marker: c.marker,
        ticks: model(c.ticks.into_iter().map(SharedString::from).collect()),
        bobo: pose(c.bobo),
        footer: c.footer.into(),
    }
}
