//! 「稍后提醒」：Toast 按钮 `echo://snooze/<kind>?minutes=N` → Echo.exe → 管道 `Request::Snooze`
//! → daemon 调用 [`ReminderState::snooze`]。
//!
//! - 到点后只在用户在场时弹出（离开期间先攒着）；
//! - 久坐 / 护眼：期间不会按原节奏再弹同一类（计时起点挪到到点时刻）；休息够了直接作废；
//! - 深夜：到点时已经不在深夜时段（天亮了）就作废。

use serde::{Deserialize, Serialize};

use super::{ReminderKind, ReminderState, in_late_window};
use crate::config::Config;
use crate::daytime::{self, TimeZone};

/// 没指定时长时的默认值（分钟）。
pub const DEFAULT_SNOOZE_MINUTES: u32 = 10;
/// 最长推迟（分钟）。
pub const MAX_SNOOZE_MINUTES: u32 = 240;

/// 可以「稍后提醒」的提醒类别（应用额度每档只提醒一次，不支持）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnoozeKind {
    Sedentary,
    Eye,
    LateNight,
}

impl SnoozeKind {
    /// URI / 管道里用的名字：`sedentary` / `eye` / `late_night`。
    pub fn as_str(self) -> &'static str {
        match self {
            SnoozeKind::Sedentary => "sedentary",
            SnoozeKind::Eye => "eye",
            SnoozeKind::LateNight => "late_night",
        }
    }

    /// 宽松解析（大小写、`-` / `_` 都接受，`eye_care` 也算护眼）。
    pub fn parse(s: &str) -> Option<Self> {
        let k = s.trim().to_ascii_lowercase().replace('-', "_");
        match k.as_str() {
            "sedentary" => Some(SnoozeKind::Sedentary),
            "eye" | "eye_care" | "eyecare" => Some(SnoozeKind::Eye),
            "late_night" | "latenight" => Some(SnoozeKind::LateNight),
            _ => None,
        }
    }

    /// 某条提醒对应的类别（应用额度返回 `None`）。
    pub fn of(kind: &ReminderKind) -> Option<Self> {
        match kind {
            ReminderKind::Sedentary { .. } => Some(SnoozeKind::Sedentary),
            ReminderKind::EyeCare => Some(SnoozeKind::Eye),
            ReminderKind::LateNight { .. } => Some(SnoozeKind::LateNight),
            ReminderKind::AppLimit { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snoozed {
    pub kind: SnoozeKind,
    pub due_at: i64,
}

impl ReminderState {
    /// `minutes` 分钟后再提醒一次（夹到 1..=[`MAX_SNOOZE_MINUTES`]；同一类只留最新的一次）。
    pub fn snooze(&mut self, kind: SnoozeKind, minutes: u32, now: i64) {
        let due = now + i64::from(minutes.clamp(1, MAX_SNOOZE_MINUTES)) * 60;
        self.snoozed.retain(|s| s.kind != kind);
        self.snoozed.push(Snoozed { kind, due_at: due });
        // 推迟期间不按原节奏再弹：计时起点挪到到点时刻（未来时间不会触发）
        match kind {
            SnoozeKind::Sedentary => self.sedentary_anchor = Some(due),
            SnoozeKind::Eye => self.eye_anchor = Some(due),
            SnoozeKind::LateNight => {}
        }
        // 已经在推迟队列（免打扰）里的同类提醒也不用再弹了
        self.pending
            .retain(|p| SnoozeKind::of(&p.kind) != Some(kind));
    }

    /// 取出到点的稍后提醒（调用方保证用户在场）。
    pub(super) fn take_due_snoozes(
        &mut self,
        now: i64,
        cfg: &Config,
        tz: &dyn TimeZone,
    ) -> Vec<ReminderKind> {
        let (due, keep): (Vec<Snoozed>, Vec<Snoozed>) =
            self.snoozed.iter().partition(|s| s.due_at <= now);
        self.snoozed = keep;
        let rem = &cfg.reminders;
        let mut out = Vec::new();
        for s in due {
            match s.kind {
                SnoozeKind::Sedentary if rem.sedentary.enabled => {
                    let since = self.active_since.unwrap_or(now);
                    out.push(ReminderKind::Sedentary {
                        minutes: ((now - since).max(0) / 60) as u32,
                    });
                    self.sedentary_anchor = Some(now);
                }
                SnoozeKind::Eye if rem.eye.enabled => {
                    out.push(ReminderKind::EyeCare);
                    self.eye_anchor = Some(now);
                }
                SnoozeKind::LateNight
                    if rem.late_night.enabled
                        && in_late_window(
                            daytime::local_secs_of_day(now, tz),
                            i64::from(rem.late_night.after.minutes_of_day()) * 60,
                            cfg.day_start().secs(),
                        ) =>
                {
                    out.push(ReminderKind::LateNight {
                        after: rem.late_night.after.to_string(),
                    });
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Decision, DndInput, Tick};
    use super::*;
    use crate::testutil::*;
    use time::macros::datetime;

    fn tick(st: &mut ReminderState, cfg: &Config, now: i64, active: bool) -> Vec<ReminderKind> {
        let t = Tick {
            now,
            active,
            away_since: None,
            dnd: DndInput::default(),
            app_usage_today: &[],
        };
        st.tick(&t, cfg, &TZ)
            .into_iter()
            .filter_map(|d| match d {
                Decision::Show(k) => Some(k),
                Decision::Defer(_) => None,
            })
            .collect()
    }

    #[test]
    fn parse_names() {
        for k in [
            SnoozeKind::Sedentary,
            SnoozeKind::Eye,
            SnoozeKind::LateNight,
        ] {
            assert_eq!(SnoozeKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(SnoozeKind::parse("Late-Night"), Some(SnoozeKind::LateNight));
        assert_eq!(SnoozeKind::parse("eye_care"), Some(SnoozeKind::Eye));
        assert_eq!(SnoozeKind::parse("limit"), None);
        assert_eq!(
            serde_json::to_string(&SnoozeKind::LateNight).unwrap(),
            "\"late_night\""
        );
    }

    #[test]
    fn sedentary_snooze_fires_once_after_delay() {
        let cfg = Config::default();
        let mut st = ReminderState::default();
        let t0 = local(datetime!(2026-12-11 12:00));
        let mut fired = Vec::new();
        for m in 0..=50 {
            fired.extend(tick(&mut st, &cfg, t0 + m * 60, true));
        }
        assert_eq!(fired, vec![ReminderKind::Sedentary { minutes: 50 }]);
        st.snooze(SnoozeKind::Sedentary, 10, t0 + 50 * 60);
        let mut later = Vec::new();
        for m in 51..=100 {
            let k = tick(&mut st, &cfg, t0 + m * 60, true);
            later.extend(k.into_iter().map(|k| (m, k)));
        }
        // 10 分钟后再提醒一次；下一次按 50 分钟节奏从那时算起
        assert_eq!(later, vec![(60, ReminderKind::Sedentary { minutes: 60 })]);
        assert!(st.snoozed.is_empty());
    }

    #[test]
    fn snooze_waits_while_away_and_break_cancels_it() {
        let cfg = Config::default();
        let mut st = ReminderState::default();
        let t0 = local(datetime!(2026-12-11 12:00));
        tick(&mut st, &cfg, t0, true);
        st.snooze(SnoozeKind::Sedentary, 3, t0);
        // 离开 2 分钟（不算休息），到点时不在场 → 回来再弹
        assert!(tick(&mut st, &cfg, t0 + 180, false).is_empty());
        assert!(tick(&mut st, &cfg, t0 + 240, false).is_empty());
        assert_eq!(
            tick(&mut st, &cfg, t0 + 300, true),
            vec![ReminderKind::Sedentary { minutes: 5 }]
        );
        // 休息够了：作废
        st.snooze(SnoozeKind::Sedentary, 3, t0 + 300);
        for m in 6..=12 {
            assert!(tick(&mut st, &cfg, t0 + m * 60, false).is_empty());
        }
        assert!(tick(&mut st, &cfg, t0 + 13 * 60, true).is_empty());
        assert!(st.snoozed.is_empty());
    }

    #[test]
    fn late_night_snooze_expires_after_day_start() {
        let mut cfg = Config::default();
        cfg.reminders.late_night.enabled = true;
        let mut st = ReminderState::default();
        let t = local(datetime!(2026-12-12 01:00));
        st.snooze(SnoozeKind::LateNight, 15, t);
        assert_eq!(tick(&mut st, &cfg, t + 15 * 60, true).len(), 1);
        // 推迟到天亮以后：作废
        let t = local(datetime!(2026-12-12 03:50));
        st.snooze(SnoozeKind::LateNight, 30, t);
        assert!(tick(&mut st, &cfg, t + 30 * 60, true).is_empty());
        assert!(st.snoozed.is_empty());
    }
}
