use super::*;
use crate::Db;
use crate::model::*;
use crate::testutil::*;
use time::macros::{date, datetime};

fn setup() -> (Db, AppId, AppId) {
    let mut db = Db::open_in_memory().unwrap();
    let a = mk_app(&db, "Code.exe");
    let b = mk_app(&db, "chrome.exe");
    db.set_app_display_name(b, Some("Google Chrome")).unwrap();
    write(
        &mut db,
        FlushBatch {
            focus: vec![
                // 上一周
                focus(a, datetime!(2026-12-01 10:00), datetime!(2026-12-01 11:00)),
                // 本周：12-08 最忙；12-09 凌晨 1:30 结束（最晚）
                focus(a, datetime!(2026-12-07 09:00), datetime!(2026-12-07 10:00)),
                focus(a, datetime!(2026-12-08 09:00), datetime!(2026-12-08 12:00)),
                focus(b, datetime!(2026-12-08 23:00), datetime!(2026-12-09 01:30)),
                focus(b, datetime!(2026-12-10 22:00), datetime!(2026-12-10 23:45)),
            ],
            input: vec![input(
                a,
                datetime!(2026-12-08 09:30),
                InputCounts {
                    keys: 7500,
                    mouse_mm: 1_200_000,
                    ..Default::default()
                },
            )],
            key_hours: vec![KeyHourCount {
                hour_ts: local(datetime!(2026-12-08 09:00)),
                vk: 0x20,
                count: 900,
            }],
            shortcuts: vec![ShortcutCount {
                day: "2026-12-08".into(),
                combo: "Ctrl+Z".into(),
                count: 33,
            }],
            ..Default::default()
        },
    );
    (db, a, b)
}

#[test]
fn weekly_report_has_every_card() {
    let (db, a, b) = setup();
    let r = weekly_report(db.conn(), date!(2026 - 12 - 10), DayStart::default(), &TZ).unwrap();
    assert_eq!(r.first, date!(2026 - 12 - 07));
    assert_eq!(r.last, date!(2026 - 12 - 13));
    assert_eq!(report_title(&r), "12 月 7 日 – 12 月 13 日");
    // 60 + 180 + 150 + 105
    assert_eq!(r.total_secs, 495 * 60);
    assert_eq!(r.compare.previous_secs, 60 * 60);
    assert_eq!(r.compare.delta_secs, 435 * 60);
    assert_eq!(r.active_days, 3);
    assert_eq!(r.top_apps[0].app_id, b);
    assert_eq!(r.top_apps[1].app_id, a);
    assert_eq!(r.top_app_names, vec!["Google Chrome", "Code"]);
    let busiest = r.busiest_day.unwrap();
    assert_eq!(busiest.day, date!(2026 - 12 - 08));
    assert_eq!(busiest.secs, 330 * 60);
    let latest = r.latest_use.unwrap();
    assert_eq!(latest.clock, ClockTime::new(1, 30));
    assert_eq!(latest.day, date!(2026 - 12 - 08));
    assert_eq!(r.keyboard.total_keys, 7500);
    assert_eq!(r.keyboard.top_key, Some((0x20, 900)));
    assert_eq!(r.keyboard.top_key_name, Some("空格"));
    assert_eq!(r.keyboard.top_shortcut, Some(("Ctrl+Z".to_string(), 33)));
    assert!(!r.mouse_line.is_empty());
    assert!(r.bobo_line.starts_with("这一周"));
    // 同一份报告生成两次，文案一样
    let again = weekly_report(db.conn(), date!(2026 - 12 - 07), DayStart::default(), &TZ).unwrap();
    assert_eq!(again.bobo_line, r.bobo_line);
}

#[test]
fn extras_for_long_report() {
    let (db, a, b) = setup();
    let r = weekly_report(db.conn(), date!(2026 - 12 - 10), DayStart::default(), &TZ).unwrap();
    let x = report_extras(db.conn(), &r, DayStart::default(), &TZ).unwrap();
    // 9–12 点 4 小时（12-07 一小时 + 12-08 三小时），23 点两段各一小时（12-08、12-10 的 23:00–23:45）
    assert_eq!(x.hourly[9], 2 * 3600);
    assert_eq!(x.hourly[23], 3600 + 45 * 60);
    assert_eq!(x.hourly[0], 3600);
    assert_eq!(x.hourly.iter().sum::<i64>(), r.total_secs);
    assert_eq!(x.ranking.len(), 2);
    assert_eq!(x.ranking[0].app_id, b);
    assert_eq!(x.ranking[0].name, "Google Chrome");
    assert_eq!(x.ranking[1].app_id, a);
    // 最长一次专注：12-08 09:00–12:00 的 Code
    let f = x.longest_focus.unwrap();
    assert_eq!((f.app_id, f.secs()), (a, 3 * 3600));
    assert_eq!(x.top_keys, vec![(0x20, "空格", 900)]);
    assert_eq!(x.top_shortcuts, vec![("Ctrl+Z".to_string(), 33)]);
    // 三天分别从 9:00、9:00、22:00 开始
    assert_eq!(x.first_use_avg, Some((9 * 3600 + 9 * 3600 + 22 * 3600) / 3));
}

#[test]
fn monthly_and_yearly() {
    let (db, ..) = setup();
    let m = monthly_report(db.conn(), 2026, Month::December, DayStart::default(), &TZ).unwrap();
    assert_eq!(m.daily.len(), 31);
    assert_eq!(m.total_secs, 555 * 60);
    assert_eq!(report_title(&m), "2026 年 12 月");
    assert!(m.bobo_line.starts_with("这个月"));
    let y = yearly_report(db.conn(), 2026, DayStart::default(), &TZ).unwrap();
    assert_eq!(y.daily.len(), 365);
    assert_eq!(y.total_secs, 555 * 60);
    assert_eq!(report_title(&y), "2026 年度回响");
    let empty = yearly_report(db.conn(), 2020, DayStart::default(), &TZ).unwrap();
    assert_eq!(empty.total_secs, 0);
    assert!(empty.busiest_day.is_none() && empty.latest_use.is_none());
    assert!(empty.top_apps.is_empty());
    assert!(empty.bobo_line.contains("没怎么见面"));
}

#[test]
fn availability_rules() {
    let a = availability(date!(2026 - 12 - 14));
    assert_eq!(a.last_week_monday, date!(2026 - 12 - 07));
    assert_eq!(a.last_month, (2026, 11));
    assert!(!a.year_open);
    let a = availability(date!(2027 - 01 - 01));
    assert_eq!(a.last_month, (2026, 12));
    assert!(availability(date!(2026 - 12 - 15)).year_open);
}
