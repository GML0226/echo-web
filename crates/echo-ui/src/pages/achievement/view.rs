//! 成就墙 / 主页入口要显示的文字（纯函数，不碰 Slint，方便单测）。

use echo_core::achievements::{AchievementKind, AchievementStatus};
use echo_core::convert::format_count;
use echo_core::daytime::{SECS_PER_DAY, TimeZone, local_date};

/// 徽章图标，顺序必须和 ui/components/achievement-icons.slint 的 `list` 一致（0 是兜底）。
pub const ICONS: [&str; 21] = [
    "trophy",
    "audio-lines",
    "hammer",
    "flag",
    "undo-2",
    "copy",
    "moon",
    "sunrise",
    "hourglass",
    "leaf",
    "heart",
    "code-xml",
    "keyboard",
    "route",
    "calendar",
    "waves",
    "mouse-pointer-click",
    "save",
    "calendar-check",
    "history",
    "gift",
];

/// 成就 id → 图标名（Lucide）。
fn icon_name(id: &str) -> &'static str {
    match id {
        "first_echo" => "audio-lines",
        "keys_1m" => "hammer",
        "marathon" => "flag",
        "undo_master" => "undo-2",
        "copy_paste" => "copy",
        "night_owl" => "moon",
        "early_bird" => "sunrise",
        "flow" => "hourglass",
        "digital_detox" => "leaf",
        "old_friend" => "heart",
        "programmer_day" => "code-xml",
        "keys_10k" => "keyboard",
        "first_lap" => "route",
        "hundred_days" => "calendar",
        "scroll_100k" => "waves",
        "clicks_100k" => "mouse-pointer-click",
        "save_often" => "save",
        "week_streak" => "calendar-check",
        "time_travel" => "history",
        "new_year" => "gift",
        _ => "trophy",
    }
}

pub fn icon_index(id: &str) -> i32 {
    let name = icon_name(id);
    ICONS.iter().position(|n| *n == name).unwrap_or(0) as i32
}

#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: i32,
    pub unlocked: bool,
    pub masked: bool,
    pub progress: f32,
    pub progress_text: String,
    pub unlocked_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub title: String,
    pub caption: String,
    pub items: Vec<Badge>,
}

/// 「12 月 3 日」；不是今年时带上年份。
fn date_text(ts: i64, now: i64, tz: &dyn TimeZone) -> String {
    let d = local_date(ts, tz);
    let this_year = local_date(now, tz).year();
    if d.year() == this_year {
        format!("{} 月 {} 日", d.month() as u8, d.day())
    } else {
        format!("{} 年 {} 月 {} 日", d.year(), d.month() as u8, d.day())
    }
}

/// 进度百分比（向下取整，没解锁的不会显示成 100%）。
pub fn percent(s: &AchievementStatus) -> i64 {
    if s.is_unlocked() {
        return 100;
    }
    ((s.fraction() * 100.0).floor() as i64).min(99)
}

pub fn badge(s: &AchievementStatus, now: i64, tz: &dyn TimeZone) -> Badge {
    let masked = s.shown_name() == "???";
    let progress_text = if masked || s.is_unlocked() {
        String::new()
    } else if s.def.target > 1 {
        format!(
            "{} / {} {}",
            format_count(s.progress),
            format_count(s.def.target),
            s.def.unit
        )
    } else {
        "还没遇到这一刻".to_string()
    };
    Badge {
        id: s.def.id.to_string(),
        name: s.shown_name().to_string(),
        description: s.shown_description().to_string(),
        icon: icon_index(s.def.id),
        unlocked: s.is_unlocked(),
        masked,
        progress: if masked { 0.0 } else { s.fraction() as f32 },
        progress_text,
        unlocked_text: s
            .unlocked_at
            .map(|t| format!("{}解锁", date_text(t, now, tz)))
            .unwrap_or_default(),
    }
}

/// 按「累计 / 时刻 / 习惯 / 隐藏」分组（组内保持静态表顺序），空组不显示。
pub fn groups(list: &[AchievementStatus], now: i64, tz: &dyn TimeZone) -> Vec<Group> {
    [
        AchievementKind::Cumulative,
        AchievementKind::Moment,
        AchievementKind::Habit,
        AchievementKind::Hidden,
    ]
    .into_iter()
    .filter_map(|kind| {
        let items: Vec<&AchievementStatus> = list.iter().filter(|s| s.def.kind == kind).collect();
        if items.is_empty() {
            return None;
        }
        let unlocked = items.iter().filter(|s| s.is_unlocked()).count();
        Some(Group {
            title: kind.label().to_string(),
            caption: format!("已解锁 {unlocked} / {}", items.len()),
            items: items.into_iter().map(|s| badge(s, now, tz)).collect(),
        })
    })
    .collect()
}

/// 最接近解锁的一个（未解锁、不是隐藏的、已经有进度），按进度比例排。
fn closest(list: &[AchievementStatus]) -> Option<&AchievementStatus> {
    list.iter()
        .filter(|s| !s.is_unlocked() && s.def.kind != AchievementKind::Hidden && s.progress > 0)
        .max_by(|a, b| a.fraction().total_cmp(&b.fraction()))
}

fn latest(list: &[AchievementStatus]) -> Option<&AchievementStatus> {
    list.iter()
        .filter(|s| s.is_unlocked())
        .max_by_key(|s| s.unlocked_at)
}

/// 进入成就墙时默认选中：最近解锁的，没有就选最接近解锁的，再没有就第一个。
pub fn default_selection(list: &[AchievementStatus]) -> Option<String> {
    latest(list)
        .or_else(|| closest(list))
        .or_else(|| list.first())
        .map(|s| s.def.id.to_string())
}

/// 主页底部入口：(标题, 说明)。
///
/// 7 天内有新解锁的就报喜；否则显示最接近解锁的进度（「千锤百炼 · 72%」）；
/// 都没有时显示最近解锁的那个；一个都没有返回 `None`（不显示入口）。
pub fn home_entry(
    list: &[AchievementStatus],
    now: i64,
    tz: &dyn TimeZone,
) -> Option<(String, String)> {
    let total = list.len();
    let unlocked = list.iter().filter(|s| s.is_unlocked()).count();
    let count = format!("已解锁 {unlocked} / {total}");
    let recent = latest(list).filter(|s| s.unlocked_at.is_some_and(|t| now - t < 7 * SECS_PER_DAY));
    if let Some(s) = recent {
        let when = date_text(s.unlocked_at.unwrap_or(now), now, tz);
        return Some((
            format!("新成就 · {}", s.def.name),
            format!("{when}解锁 · {count}"),
        ));
    }
    if let Some(s) = closest(list).filter(|s| percent(s) >= 1) {
        return Some((
            format!("{} · {}%", s.def.name, percent(s)),
            s.def.description.to_string(),
        ));
    }
    latest(list).map(|s| (format!("成就 · {}", s.def.name), count))
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
