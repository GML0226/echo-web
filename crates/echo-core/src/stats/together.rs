//! 「相处第 N 天」：以 `meta.installed_at` 为准，没有就用最早的一条记录。

use rusqlite::{Connection, OptionalExtension, params};
use time::Date;

use crate::daytime::{self, DayStart, TimeZone};
use crate::db::Result;

/// meta 里保存安装时间的键（unix 秒）。建库时自动写入，删除全部数据时保留。
pub const META_INSTALLED_AT: &str = "installed_at";

/// 写入安装时间（例如安装器或首次启动时调用，覆盖建库时的默认值）。
pub fn set_installed_at(conn: &Connection, ts: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![META_INSTALLED_AT, ts.to_string()],
    )?;
    Ok(())
}

/// 最早的一条记录（前台区间、系统事件、应用首次出现中最早的）。
pub fn earliest_record(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT MIN(t) FROM (
               SELECT MIN(start_ts) AS t FROM focus_span
               UNION ALL SELECT MIN(ts) FROM sys_event
               UNION ALL SELECT MIN(first_seen) FROM app)",
            [],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// 「认识」的起点：meta 的安装时间，没有就用最早记录。
pub fn together_since(conn: &Connection) -> Result<Option<i64>> {
    let installed: Option<i64> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [META_INSTALLED_AT],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| v.trim().parse().ok());
    match installed {
        Some(t) => Ok(Some(t)),
        None => earliest_record(conn),
    }
}

/// 从 `since` 到 `today` 是第几天（同一天是第 1 天）。
pub fn day_number(since_day: Date, today: Date) -> i64 {
    (daytime::days_diff(since_day, today) + 1).max(1)
}

/// 相处第 N 天（按逻辑日算；没有任何记录时返回 1）。
pub fn days_together(
    conn: &Connection,
    now: i64,
    start: DayStart,
    tz: &dyn TimeZone,
) -> Result<i64> {
    let today = daytime::logical_day(now, start, tz);
    Ok(match together_since(conn)? {
        Some(since) => day_number(daytime::logical_day(since, start, tz), today),
        None => 1,
    })
}
