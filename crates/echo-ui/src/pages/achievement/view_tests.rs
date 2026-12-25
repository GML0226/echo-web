use echo_core::achievements::{ACHIEVEMENTS, AchievementStatus, find};
use echo_core::daytime::FixedOffset;

use super::*;

const TZ: FixedOffset = FixedOffset(8 * 3600);
/// 2026-12-12 12:00（东八区）
const NOW: i64 = 1_797_048_000;

fn status(id: &str, progress: i64, unlocked_at: Option<i64>) -> AchievementStatus {
    let def = find(id).unwrap();
    AchievementStatus {
        def,
        progress: progress.min(def.target),
        unlocked_at,
    }
}

fn all_locked() -> Vec<AchievementStatus> {
    ACHIEVEMENTS
        .iter()
        .map(|def| AchievementStatus {
            def,
            progress: 0,
            unlocked_at: None,
        })
        .collect()
}

fn set(list: &mut [AchievementStatus], s: AchievementStatus) {
    let slot = list.iter_mut().find(|x| x.def.id == s.def.id).unwrap();
    *slot = s;
}

#[test]
fn every_achievement_has_its_own_icon() {
    let mut seen = std::collections::HashSet::new();
    for def in ACHIEVEMENTS {
        let i = icon_index(def.id);
        assert!(i > 0, "{} 用了兜底图标", def.id);
        assert!(seen.insert(i), "{} 的图标重复", def.id);
    }
    assert_eq!(icon_index("unknown"), 0);
}

#[test]
fn badge_texts() {
    let b = badge(&status("keys_1m", 720_000, None), NOW, &TZ);
    assert!(!b.unlocked && !b.masked);
    assert_eq!(b.progress_text, "720,000 / 100 万 次");
    assert!((b.progress - 0.72).abs() < 1e-6);

    let b = badge(&status("night_owl", 0, None), NOW, &TZ);
    assert_eq!(b.progress_text, "还没遇到这一刻");

    let b = badge(&status("first_echo", 1, Some(NOW - 9 * 86_400)), NOW, &TZ);
    assert!(b.unlocked);
    assert_eq!(b.unlocked_text, "12 月 3 日解锁");
    let b = badge(&status("first_echo", 1, Some(NOW - 365 * 86_400)), NOW, &TZ);
    assert_eq!(b.unlocked_text, "2025 年 12 月 12 日解锁");
}

#[test]
fn hidden_badges_are_masked_until_unlocked() {
    let b = badge(&status("time_travel", 50, None), NOW, &TZ);
    assert!(b.masked);
    assert_eq!(b.name, "???");
    assert_eq!(b.progress, 0.0, "隐藏成就不透露进度");
    assert!(b.progress_text.is_empty());

    let b = badge(&status("time_travel", 100, Some(NOW)), NOW, &TZ);
    assert!(!b.masked);
    assert_eq!(b.name, "时光倒流");
}

#[test]
fn groups_in_fixed_order() {
    let mut list = all_locked();
    set(&mut list, status("first_echo", 1, Some(NOW)));
    let g = groups(&list, NOW, &TZ);
    let titles: Vec<&str> = g.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, ["累计", "时刻", "习惯", "隐藏"]);
    assert_eq!(
        g.iter().map(|g| g.items.len()).sum::<usize>(),
        ACHIEVEMENTS.len()
    );
    assert!(g[1].caption.starts_with("已解锁 1 / "));
}

#[test]
fn entry_prefers_fresh_unlock_then_closest() {
    let mut list = all_locked();
    assert_eq!(home_entry(&list, NOW, &TZ), None);

    set(&mut list, status("first_echo", 1, Some(NOW - 86_400)));
    set(&mut list, status("keys_1m", 726_000, None));
    let (title, text) = home_entry(&list, NOW, &TZ).unwrap();
    assert_eq!(title, "新成就 · 初次回响");
    assert!(text.contains("已解锁 1 / "), "{text}");

    // 一周以前解锁的不再报喜，改为显示最接近的进度
    set(&mut list, status("first_echo", 1, Some(NOW - 10 * 86_400)));
    let (title, text) = home_entry(&list, NOW, &TZ).unwrap();
    assert_eq!(title, "千锤百炼 · 72%");
    assert_eq!(text, "累计按键 100 万次");

    // 隐藏成就的进度不拿来当入口
    let mut list = all_locked();
    set(&mut list, status("first_echo", 1, Some(NOW - 10 * 86_400)));
    set(&mut list, status("time_travel", 99, None));
    let (title, _) = home_entry(&list, NOW, &TZ).unwrap();
    assert_eq!(title, "成就 · 初次回响");
}

#[test]
fn percent_never_shows_100_before_unlock() {
    assert_eq!(percent(&status("keys_1m", 999_999, None)), 99);
    assert_eq!(percent(&status("keys_1m", 1_000_000, Some(NOW))), 100);
}

#[test]
fn default_selection_order() {
    let mut list = all_locked();
    assert_eq!(
        default_selection(&list).as_deref(),
        Some(ACHIEVEMENTS[0].id)
    );
    set(&mut list, status("marathon", 20_000, None));
    assert_eq!(default_selection(&list).as_deref(), Some("marathon"));
    set(&mut list, status("early_bird", 1, Some(NOW)));
    assert_eq!(default_selection(&list).as_deref(), Some("early_bird"));
}
