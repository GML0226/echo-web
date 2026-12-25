//! 测试共用的小工具（只在 `cfg(test)` 下编译）。

use time::PrimitiveDateTime;

use crate::Db;
use crate::daytime::FixedOffset;
use crate::model::*;

pub const TZ: FixedOffset = FixedOffset(8 * 3600);

/// 东八区本地时间 → unix 秒。
pub fn local(dt: PrimitiveDateTime) -> i64 {
    dt.assume_offset(time::UtcOffset::from_hms(8, 0, 0).unwrap())
        .unix_timestamp()
}

pub fn mk_app(db: &Db, name: &str) -> AppId {
    db.ensure_app(
        &NewApp {
            exe_path: format!("C:\\{name}"),
            exe_name: name.into(),
            display_name: None,
            icon: None,
        },
        0,
    )
    .unwrap()
}

pub fn focus(app_id: AppId, s: PrimitiveDateTime, e: PrimitiveDateTime) -> FocusSpan {
    FocusSpan {
        app_id,
        start_ts: local(s),
        end_ts: local(e),
    }
}

pub fn input(app_id: AppId, at: PrimitiveDateTime, counts: InputCounts) -> InputMinute {
    InputMinute {
        minute_ts: local(at),
        app_id,
        counts,
    }
}

pub fn write(db: &mut Db, batch: FlushBatch) {
    db.write_batch(&batch).unwrap();
}
