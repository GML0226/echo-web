use super::*;
use crate::Db;
use crate::daytime::DayStart;
use crate::model::*;
use crate::testutil::*;
use time::macros::{date, datetime};

/// 12-07（周一）到 12-13 的一周数据。
fn setup() -> (Db, AppId, AppId) {
    let mut db = Db::open_in_memory().unwrap();
    let (a, b) = (mk_app(&db, "a.exe"), mk_app(&db, "b.exe"));
    let x = mk_app(&db, "x.exe");
    db.set_app_excluded(x, true).unwrap();
    let c = |keys, lclick, scroll, mm| InputCounts {
        keys,
        lclick,
        rclick: 1,
        mclick: 0,
        scroll,
        mouse_mm: mm,
    };
    write(
        &mut db,
        FlushBatch {
            focus: vec![
                // 上周日：用于环比
                focus(a, datetime!(2026-12-06 10:00), datetime!(2026-12-06 11:00)),
                focus(a, datetime!(2026-12-07 09:00), datetime!(2026-12-07 11:30)),
                focus(b, datetime!(2026-12-07 11:30), datetime!(2026-12-07 12:00)),
                focus(a, datetime!(2026-12-07 12:00), datetime!(2026-12-07 12:30)),
                // 跨午夜，仍属于 12-08
                focus(b, datetime!(2026-12-08 23:00), datetime!(2026-12-09 01:00)),
                // 跨 4:00 起点：前 1 小时属于 12-09，后 1 小时属于 12-10
                focus(a, datetime!(2026-12-10 03:00), datetime!(2026-12-10 05:00)),
                focus(x, datetime!(2026-12-10 06:00), datetime!(2026-12-10 09:00)),
            ],
            input: vec![
                input(a, datetime!(2026-12-07 09:10), c(100, 10, 5, 1000)),
                input(b, datetime!(2026-12-08 23:10), c(50, 5, 0, 500)),
                input(x, datetime!(2026-12-10 06:10), c(999, 99, 9, 9999)),
            ],
            key_hours: vec![
                KeyHourCount {
                    hour_ts: local(datetime!(2026-12-07 09:00)),
                    vk: 0x41,
                    count: 80,
                },
                KeyHourCount {
                    hour_ts: local(datetime!(2026-12-08 23:00)),
                    vk: 0x20,
                    count: 20,
                },
            ],
            shortcuts: vec![
                ShortcutCount {
                    day: "2026-12-07".into(),
                    combo: "Ctrl+S".into(),
                    count: 9,
                },
                ShortcutCount {
                    day: "2026-12-08".into(),
                    combo: "Ctrl+C".into(),
                    count: 3,
                },
            ],
            ..Default::default()
        },
    );
    (db, a, b)
}

const MON: Date = date!(2026 - 12 - 07);
const SUN: Date = date!(2026 - 12 - 13);

fn ds() -> DayStart {
    DayStart::default()
}

#[test]
fn daily_series_splits_by_logical_day() {
    let (db, ..) = setup();
    let d = daily_series(db.conn(), MON, SUN, ds(), &TZ).unwrap();
    let mins: Vec<i64> = d.iter().map(|x| x.secs / 60).collect();
    assert_eq!(mins, vec![210, 120, 60, 60, 0, 0, 0]);
    // 和逐日查询的结果一致
    let slow = daily_totals(db.conn(), &crate::daytime::week_days(MON), ds(), &TZ).unwrap();
    assert_eq!(d, slow);
}

#[test]
fn shares_trends_and_stacks() {
    let (db, a, b) = setup();
    let range: TimeRange = crate::daytime::days_range(MON, SUN, ds(), &TZ).into();
    let shares = app_shares(db.conn(), range).unwrap();
    assert_eq!(shares[0].app_id, a);
    assert_eq!(shares[0].secs, 300 * 60);
    assert!((shares[0].share + shares[1].share - 1.0).abs() < 1e-9);
    assert!((shares[1].share - 150.0 / 450.0).abs() < 1e-9);

    let s = app_daily_series(db.conn(), b, MON, SUN, ds(), &TZ).unwrap();
    assert_eq!(
        s.iter().map(|d| d.secs / 60).collect::<Vec<_>>(),
        vec![30, 120, 0, 0, 0, 0, 0]
    );

    let trends = app_trends(db.conn(), MON, SUN, ds(), &TZ).unwrap();
    assert_eq!(trends[&a][2], 3600);
    assert_eq!(trends[&a][3], 3600);
    assert_eq!(trends.len(), 2);

    let st = stacked_days(db.conn(), MON, SUN, 1, ds(), &TZ).unwrap();
    assert_eq!(st.apps, vec![a]);
    assert_eq!(st.days[0].per_app, vec![180 * 60]);
    assert_eq!(st.days[0].other, 30 * 60);
    assert_eq!(st.days[1].total, 120 * 60);
}

#[test]
fn heatmap_levels() {
    assert_eq!(heat_level(0, 100), 0);
    assert_eq!(heat_level(1, 100), 1);
    assert_eq!(heat_level(25, 100), 1);
    assert_eq!(heat_level(26, 100), 2);
    assert_eq!(heat_level(100, 100), 4);
    assert_eq!(heat_level(5, 0), 0);
    let (db, ..) = setup();
    let m = month_heatmap(db.conn(), date!(2026 - 12 - 20), ds(), &TZ).unwrap();
    assert_eq!(m.len(), 31);
    assert_eq!(m[6].level, 4); // 12-07 最长
    assert_eq!(m[7].level, 3); // 120 / 210
    assert_eq!(m[0].level, 0);
}

#[test]
fn compare_and_average() {
    let (db, ..) = setup();
    let today = date!(2026 - 12 - 10);
    let s = period_summary(db.conn(), MON, SUN, today, ds(), &TZ).unwrap();
    assert_eq!(s.total_secs, 450 * 60);
    assert_eq!(s.compare.previous_secs, 60 * 60);
    assert_eq!(s.compare.delta_secs, 390 * 60);
    assert!((s.compare.ratio().unwrap() - 6.5).abs() < 1e-9);
    // 只按 12-07 ~ 12-10 四天平均
    assert_eq!(s.daily_avg_secs, 450 * 60 / 4);
    assert_eq!(s.apps.len(), 2);
}

#[test]
fn app_detail_hourly_and_streak() {
    let (db, a, _) = setup();
    let d = app_detail(db.conn(), a, MON, SUN, ds(), &TZ).unwrap();
    assert_eq!(d.total_secs, 300 * 60);
    assert_eq!(d.hourly[9], 3600);
    assert_eq!(d.hourly[11], 1800);
    assert_eq!(d.hourly[12], 1800);
    assert_eq!(d.hourly[3] + d.hourly[4], 7200);
    assert_eq!(d.first_seen, Some(0));
    // 9:00–11:30 中间切到 b，所以最长是 2.5 小时那段，而不是 9:00–12:30
    let f = d.longest_focus.unwrap();
    assert_eq!(f.secs(), 150 * 60);
    let any = longest_focus(db.conn(), d.range, None).unwrap().unwrap();
    assert_eq!(any.secs(), 150 * 60);
}

#[test]
fn keyboard_and_mouse() {
    let (db, ..) = setup();
    let k = keyboard_summary(db.conn(), MON, SUN, ds(), &TZ).unwrap();
    assert_eq!(k.total_keys, 150); // 排除应用不算
    assert_eq!(k.keys[0].vk, 0x41);
    assert_eq!(k.keys[0].level, 4);
    assert!((k.keys[0].share - 0.8).abs() < 1e-9);
    assert_eq!(k.shortcuts[0], ("Ctrl+S".to_string(), 9));
    assert_eq!(k.hourly[9], 80);
    assert_eq!(k.hourly[23], 20);
    assert_eq!(k.mouse.lclick, 15);
    assert_eq!(k.mouse.clicks(), 17);
    assert_eq!(k.mouse.scroll, 5);
    assert!((k.mouse.meters() - 1.5).abs() < 1e-9);
    assert_eq!(top_shortcuts(db.conn(), MON, SUN, 1).unwrap().len(), 1);
    assert_eq!(vk_name(0x41), Some("A"));
    assert_eq!(vk_name(0x20), Some("空格"));
    assert_eq!(vk_name(0x07), None);
}

#[test]
fn days_together_uses_meta_then_earliest() {
    let (db, ..) = setup();
    let now = local(datetime!(2026-12-11 10:00));
    set_installed_at(db.conn(), local(datetime!(2026-12-01 12:00))).unwrap();
    assert_eq!(days_together(db.conn(), now, ds(), &TZ).unwrap(), 11);
    // 凌晨 2 点仍算 12-10
    let late = local(datetime!(2026-12-11 02:00));
    assert_eq!(days_together(db.conn(), late, ds(), &TZ).unwrap(), 10);
    db.conn()
        .execute("DELETE FROM meta WHERE key = 'installed_at'", [])
        .unwrap();
    // 最早记录：app.first_seen = 0（1970）—— 改成真实时间再测
    db.conn()
        .execute("UPDATE app SET first_seen = ?1", [now])
        .unwrap();
    assert_eq!(
        together_since(db.conn()).unwrap(),
        Some(local(datetime!(2026-12-06 10:00)))
    );
    assert_eq!(days_together(db.conn(), now, ds(), &TZ).unwrap(), 6);
    let empty = Db::open_in_memory().unwrap();
    empty
        .conn()
        .execute("DELETE FROM meta WHERE key = 'installed_at'", [])
        .unwrap();
    assert_eq!(days_together(empty.conn(), now, ds(), &TZ).unwrap(), 1);
}
