//! 单个应用详情：总时长、每日序列、24 小时分布、首次见到时间、最长连续专注。

use rusqlite::{Connection, OptionalExtension, params};
use time::Date;

use super::{build_timeline, focus_spans, period::app_daily_series};
use crate::daytime::{self, DayStart, TimeZone};
use crate::db::Result;
use crate::model::{AppId, DayTotal, FocusSpan, TimeRange};

/// 「连续专注」允许的最大空隙：同一应用两段之间不超过 60 秒、中间没有切到别的应用，就算一次。
pub const FOCUS_STREAK_GAP_SECS: i64 = 60;

/// 一次连续专注。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusStreak {
    pub app_id: AppId,
    pub start: i64,
    pub end: i64,
}

impl FocusStreak {
    pub fn secs(&self) -> i64 {
        self.end - self.start
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDetail {
    pub app_id: AppId,
    pub range: TimeRange,
    pub total_secs: i64,
    pub daily: Vec<DayTotal>,
    /// 按本地小时（0–23）的秒数
    pub hourly: [i64; 24],
    /// 第一次见到这个应用的时间（`app.first_seen`）
    pub first_seen: Option<i64>,
    /// 区间内最长的一次连续专注
    pub longest_focus: Option<FocusStreak>,
}

/// 把区间按本地整点切开，累加到 0–23 时。
pub fn hourly_secs(spans: &[FocusSpan], tz: &dyn TimeZone) -> [i64; 24] {
    let mut out = [0i64; 24];
    for s in spans {
        let mut t = s.start_ts;
        while t < s.end_ts {
            let next = (daytime::local_hour_floor(t, tz) + 3600).min(s.end_ts);
            out[usize::from(daytime::local_hour(t, tz))] += next - t;
            t = next.max(t + 1);
        }
    }
    out
}

/// 从（所有应用的）区间里找最长的连续专注；`app` 为 `Some` 时只看这个应用。
pub fn longest_streak(spans: &[FocusSpan], app: Option<AppId>, gap: i64) -> Option<FocusStreak> {
    build_timeline(spans, gap)
        .into_iter()
        .filter(|t| app.is_none_or(|a| a == t.app_id))
        .map(|t| FocusStreak {
            app_id: t.app_id,
            start: t.start,
            end: t.end,
        })
        .max_by_key(|s| (s.secs(), -s.start))
}

/// 区间内最长的连续专注。
pub fn longest_focus(
    conn: &Connection,
    range: TimeRange,
    app: Option<AppId>,
) -> Result<Option<FocusStreak>> {
    Ok(longest_streak(
        &focus_spans(conn, range)?,
        app,
        FOCUS_STREAK_GAP_SECS,
    ))
}

/// 单个应用详情（`[first, last]` 逻辑日）。
pub fn app_detail(
    conn: &Connection,
    app_id: AppId,
    first: Date,
    last: Date,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<AppDetail> {
    let range = TimeRange::from(daytime::days_range(first, last, start, tz));
    let all = focus_spans(conn, range)?;
    let mine: Vec<FocusSpan> = all.iter().filter(|s| s.app_id == app_id).copied().collect();
    let first_seen: Option<i64> = conn
        .query_row(
            "SELECT first_seen FROM app WHERE id = ?1",
            params![app_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(AppDetail {
        app_id,
        range,
        total_secs: mine.iter().map(|s| s.end_ts - s.start_ts).sum(),
        daily: app_daily_series(conn, app_id, first, last, start, tz)?,
        hourly: hourly_secs(&mine, tz),
        first_seen,
        longest_focus: longest_streak(&all, Some(app_id), FOCUS_STREAK_GAP_SECS),
    })
}
