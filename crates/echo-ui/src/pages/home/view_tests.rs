use super::*;
use echo_core::daytime::{self, FixedOffset};
use echo_core::model::{AppUsage, DayTotal, InputCounts, TimeRange, TimelineSegment};

const TZ: FixedOffset = FixedOffset(8 * 3600);
/// 2026-12-11（周五）12:00，UTC+8
const NOON: i64 = 1_796_961_600;

fn summary() -> DaySummary {
    let start = DayStart::default();
    let day = daytime::logical_day(NOON, start, &TZ);
    let range = TimeRange::from(daytime::day_range(day, start, &TZ));
    let week = daytime::week_days(day)
        .iter()
        .map(|&d| DayTotal {
            day: d,
            range: TimeRange::from(daytime::day_range(d, start, &TZ)),
            secs: if d < day {
                7200
            } else if d == day {
                11_520
            } else {
                0
            },
        })
        .collect();
    DaySummary {
        day,
        range,
        screen_secs: 11_520, // 3 小时 12 分
        timeline: vec![
            TimelineSegment {
                app_id: 1,
                start: range.start + 6 * 3600, // 10:00
                end: range.start + 9 * 3600,
            },
            TimelineSegment {
                app_id: 2,
                start: range.start + 9 * 3600,
                end: range.start + 9 * 3600 + 720,
            },
        ],
        apps: vec![
            AppUsage {
                app_id: 1,
                secs: 10_800,
            },
            AppUsage {
                app_id: 2,
                secs: 720,
            },
        ],
        input: InputCounts {
            keys: 1200,
            lclick: 30,
            rclick: 2,
            mouse_mm: 1_234_567,
            ..Default::default()
        },
        week,
    }
}

fn view(s: &DaySummary, names: &HashMap<AppId, String>) -> HomeView {
    build(&Inputs {
        now: NOON,
        day_start: DayStart::default(),
        tz: &TZ,
        summary: s,
        yesterday_same_time: Some(10_000),
        days_together: 42,
        daemon_running: true,
        names,
        bobo_line: "你好".into(),
    })
}

#[test]
fn ticks_follow_day_start() {
    assert_eq!(
        ticks(DayStart::default()),
        ["4:00", "10:00", "16:00", "22:00", "4:00"]
    );
    assert_eq!(
        ticks(DayStart::new(0, 0)),
        ["0:00", "6:00", "12:00", "18:00", "24:00"]
    );
    assert_eq!(ticks(DayStart::new(5, 30))[1], "11:30");
}

#[test]
fn compare_is_neutral_text() {
    assert_eq!(compare_text(100, None), "");
    assert_eq!(compare_text(3630, Some(3600)), "和昨天这时差不多");
    assert_eq!(compare_text(4800, Some(3600)), "比昨天这时多 20 分钟");
    assert_eq!(compare_text(0, Some(3900)), "比昨天这时少 1 小时 5 分");
}

#[test]
fn builds_home_view() {
    let names = HashMap::from([(1, "Visual Studio Code".to_string())]);
    let v = view(&summary(), &names);
    assert_eq!(v.greeting, "中午好");
    assert_eq!(v.together, "今天是我们相处的第 42 天");
    assert!(v.has_data);
    assert_eq!((v.screen_hours, v.screen_minutes), (3, 12));
    assert_eq!(v.compare, "比昨天这时多 25 分钟");

    assert_eq!(v.timeline.len(), 2);
    assert!((v.timeline[0].start - 0.25).abs() < 1e-6);
    assert!((v.timeline[0].end - 0.375).abs() < 1e-6);
    assert_eq!(
        v.timeline[0].tip,
        "Visual Studio Code · 10:00–13:00 · 3 小时"
    );
    assert!(v.timeline[1].tip.starts_with("应用 #2 · "));

    assert_eq!(v.apps.len(), 2);
    assert_eq!(v.apps[0].percent, "94%");
    assert_eq!(v.apps[1].duration, "12 分钟");

    assert_eq!((v.keys, v.clicks), (1200, 32));
    assert_eq!(v.mileage_unit, "km");
    assert_eq!(v.mileage_decimals, 1);
    assert!((v.mileage - 1.234_567).abs() < 1e-4);

    assert_eq!(v.week.len(), 7);
    assert_eq!(v.week[0].label, "一");
    assert!(v.week[4].today && !v.week[4].future);
    assert!((v.week[4].value - 1.0).abs() < 1e-6);
    assert!(v.week[5].future && v.week[5].tip.is_empty());
    assert_eq!(v.week[4].tip, "今天 · 3 小时 12 分");
    assert_eq!(v.week[0].tip, "12月7日 周一 · 2 小时");
    // (2h × 4 + 3h12m) / 5
    assert_eq!(v.week_caption, "日均 2 小时 14 分");
}

#[test]
fn empty_day_has_no_data() {
    let mut s = summary();
    s.screen_secs = 0;
    s.timeline.clear();
    s.apps.clear();
    s.input = InputCounts::default();
    let v = view(&s, &HashMap::new());
    assert!(!v.has_data);
    assert!(v.compare.is_empty());
    assert_eq!((v.mileage, v.mileage_unit), (0.0, "m"));
}
