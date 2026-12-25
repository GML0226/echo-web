//! 主页和日视图共用的时间色带。时间段按起点有序且互不重叠，来自 stats::build_timeline。

use echo_core::model::AppId;
use slint::{
    Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel,
};

use crate::{AppWindow, Timeline, TimelineSegment, theme};

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// 逻辑日内的位置（0–1）。
    pub start: f32,
    pub end: f32,
    pub app_id: AppId,
    pub tip: String,
}

/// 一份模型对应一张色带，数据变化时整体替换，触发 Slint 重新求值。
pub fn model(segments: &[Segment]) -> ModelRc<TimelineSegment> {
    ModelRc::new(VecModel::from(
        segments
            .iter()
            .map(|s| TimelineSegment {
                start: s.start,
                end: s.end,
                app_id: i32::try_from(s.app_id).unwrap_or(i32::MAX),
                tip: s.tip.as_str().into(),
            })
            .collect::<Vec<_>>(),
    ))
}

pub fn setup(ui: &AppWindow) {
    let timeline = ui.global::<Timeline>();
    timeline.on_draw(|segments, colors, width, scale| {
        if width <= 0 || segments.row_count() == 0 {
            return Image::default();
        }
        Image::from_rgba8(strip(&segments, &colors, width as u32, scale))
    });
    timeline.on_hit_test(|segments, at, radius| hit(&segments, at, radius).unwrap_or_default());
}

fn strip(
    segments: &ModelRc<TimelineSegment>,
    colors: &ModelRc<Color>,
    width: u32,
    scale: f32,
) -> SharedPixelBuffer<Rgba8Pixel> {
    let palette: Vec<_> = colors
        .iter()
        .map(|c| Rgba8Pixel::new(c.red(), c.green(), c.blue(), c.alpha()))
        .collect();
    let mut buf = SharedPixelBuffer::new(width, 1);
    let pixels = buf.make_mut_slice();
    for s in segments.iter() {
        let Some(&color) = palette.get(theme::data_color_index(i64::from(s.app_id))) else {
            continue;
        };
        // 对齐相邻边界，保留原先最小 1 个逻辑像素的细段。未使用的时段保持透明。
        let start = (s.start * width as f32).round() as usize;
        let end = (s.end * width as f32).round() as usize;
        let end = end
            .max(start.saturating_add(scale.round() as usize))
            .min(pixels.len());
        if start < end {
            pixels[start..end].fill(color);
        }
    }
    buf
}

/// 优先命中实际时间段，只在空隙里扩大小于 6px 的目标，避免密集处后面的提示盖住前面的。
fn hit(segments: &ModelRc<TimelineSegment>, at: f32, radius: f32) -> Option<TimelineSegment> {
    let (mut lo, mut hi) = (0, segments.row_count());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if segments.row_data(mid)?.start <= at {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let left = lo.checked_sub(1).and_then(|i| segments.row_data(i));
    if left.as_ref().is_some_and(|s| at < s.end) {
        return left;
    }
    let distance = |s: &TimelineSegment| ((s.start + s.end) * 0.5 - at).abs();
    left.into_iter()
        .chain(segments.row_data(lo))
        .filter(|s| distance(s) <= radius)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segments() -> ModelRc<TimelineSegment> {
        model(
            &[(0.1, 0.4), (0.4, 0.41), (0.8, 0.81)]
                .into_iter()
                .enumerate()
                .map(|(i, (start, end))| Segment {
                    start,
                    end,
                    app_id: i as i64,
                    tip: i.to_string(),
                })
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn hit_prefers_actual_time_then_nearest_small_target() {
        let segments = segments();
        let at = |x| hit(&segments, x, 0.03).map(|s| s.app_id);
        assert_eq!(at(0.), None);
        assert_eq!(at(0.39), Some(0));
        assert_eq!(at(0.4), Some(1));
        assert_eq!(at(0.42), Some(1));
        assert_eq!(at(0.5), None);
        assert_eq!(at(0.79), Some(2));
        assert_eq!(at(1.), None);
        assert!(hit(&ModelRc::default(), 0.5, 0.03).is_none());
    }

    #[test]
    fn strip_preserves_gaps_and_thin_segments_at_high_dpi() {
        let colors = VecModel::from_slice(&[
            Color::from_rgb_u8(1, 2, 3),
            Color::from_rgb_u8(4, 5, 6),
            Color::from_rgb_u8(7, 8, 9),
        ]);
        let buf = strip(&segments(), &colors, 100, 2.);
        let px = buf.as_slice();
        assert_eq!(px[9].a, 0);
        assert_eq!(px[39].r, 1);
        assert_eq!(px[40].r, 4);
        assert_eq!(px[41].r, 4);
        assert_eq!(px[42].a, 0);
        assert_eq!(px[80].r, 7);
        assert_eq!(px[99].a, 0);
    }
}
