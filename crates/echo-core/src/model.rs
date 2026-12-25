//! 数据结构：批量写入用的 [`FlushBatch`]，以及各种查询结果。
//!
//! 隐私红线：这里所有和键盘有关的结构都只有「计数」（按分钟、按小时 × 键码、按天 × 白名单快捷键），
//! 没有任何能还原输入内容或按键顺序的字段。

use serde::{Deserialize, Serialize};
use time::Date;

pub type AppId = i64;

/// 半开区间 `[start, end)`，unix 秒。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: i64,
    pub end: i64,
}

impl TimeRange {
    pub fn new(start: i64, end: i64) -> Self {
        TimeRange { start, end }
    }

    pub fn len(&self) -> i64 {
        (self.end - self.start).max(0)
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn contains(&self, ts: i64) -> bool {
        self.start <= ts && ts < self.end
    }

    /// `[s, e)` 与本区间的交集，没有交集返回 `None`。
    pub fn clip(&self, s: i64, e: i64) -> Option<(i64, i64)> {
        let a = s.max(self.start);
        let b = e.min(self.end);
        (b > a).then_some((a, b))
    }

    /// `[s, e)` 与本区间重叠的秒数。
    pub fn overlap(&self, s: i64, e: i64) -> i64 {
        self.clip(s, e).map_or(0, |(a, b)| b - a)
    }
}

impl From<(i64, i64)> for TimeRange {
    fn from((start, end): (i64, i64)) -> Self {
        TimeRange { start, end }
    }
}

// ---------------------------------------------------------------- 应用

/// 第一次见到某个应用时登记（[`crate::Db::ensure_app`]）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewApp {
    /// 完整 exe 路径（大小写不敏感，作为唯一键）
    pub exe_path: String,
    /// 例如 `Code.exe`
    pub exe_name: String,
    /// 文件版本信息里的 FileDescription
    pub display_name: Option<String>,
    /// 32px PNG
    pub icon: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub id: AppId,
    pub exe_path: String,
    pub exe_name: String,
    pub display_name: Option<String>,
    pub excluded: bool,
    pub first_seen: i64,
}

impl AppInfo {
    /// 界面上显示的名字：优先 FileDescription，其次 exe 名（去掉 `.exe`）。
    pub fn label(&self) -> &str {
        match self.display_name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name,
            _ => self
                .exe_name
                .strip_suffix(".exe")
                .or_else(|| self.exe_name.strip_suffix(".EXE"))
                .unwrap_or(&self.exe_name),
        }
    }
}

// ---------------------------------------------------------------- 写入

/// 前台区间。相邻（间隔 ≤ [`crate::db::FOCUS_MERGE_GAP_SECS`]）且同一应用的区间写入时会合并。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusSpan {
    pub app_id: AppId,
    pub start_ts: i64,
    pub end_ts: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i64)]
pub enum PresenceState {
    Away = 0,
    Active = 1,
}

impl PresenceState {
    pub fn from_i64(v: i64) -> Self {
        if v == 1 {
            PresenceState::Active
        } else {
            PresenceState::Away
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceSpan {
    pub start_ts: i64,
    pub end_ts: i64,
    pub state: PresenceState,
}

/// 键鼠计数。只有次数，没有内容和顺序。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputCounts {
    pub keys: i64,
    pub lclick: i64,
    pub rclick: i64,
    pub mclick: i64,
    /// 滚轮格数
    pub scroll: i64,
    /// 鼠标移动距离（毫米）
    pub mouse_mm: i64,
}

impl InputCounts {
    pub fn add(&mut self, o: &InputCounts) {
        self.keys += o.keys;
        self.lclick += o.lclick;
        self.rclick += o.rclick;
        self.mclick += o.mclick;
        self.scroll += o.scroll;
        self.mouse_mm += o.mouse_mm;
    }

    pub fn clicks(&self) -> i64 {
        self.lclick + self.rclick + self.mclick
    }

    pub fn is_zero(&self) -> bool {
        *self == InputCounts::default()
    }
}

/// `input_minute` 的一行：某分钟 × 某应用的键鼠计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputMinute {
    /// 分钟起点（unix 秒，见 [`crate::daytime::minute_floor`]）
    pub minute_ts: i64,
    pub app_id: AppId,
    pub counts: InputCounts,
}

/// `key_hour` 的一行：某小时 × 某虚拟键码的按下次数（无顺序，无法还原输入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyHourCount {
    /// 本地整点（unix 秒，见 [`crate::daytime::local_hour_floor`]）
    pub hour_ts: i64,
    pub vk: u16,
    pub count: i64,
}

/// `shortcut_day` 的一行：某逻辑日 × 白名单快捷键（如 `Ctrl+C`）的次数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutCount {
    /// 逻辑日 `YYYY-MM-DD`（见 [`crate::daytime::day_key`]）
    pub day: String,
    pub combo: String,
    pub count: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i64)]
pub enum SysEventKind {
    Boot = 1,
    Unlock = 2,
    Lock = 3,
    Sleep = 4,
    Wake = 5,
    Shutdown = 6,
    DaemonStart = 7,
    DaemonStop = 8,
}

impl SysEventKind {
    pub fn from_i64(v: i64) -> Option<Self> {
        use SysEventKind::*;
        Some(match v {
            1 => Boot,
            2 => Unlock,
            3 => Lock,
            4 => Sleep,
            5 => Wake,
            6 => Shutdown,
            7 => DaemonStart,
            8 => DaemonStop,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SysEvent {
    pub ts: i64,
    pub kind: SysEventKind,
}

/// daemon 每次落盘（每 60 秒、锁屏、睡眠、退出）交给 [`crate::Db::write_batch`] 的数据，一个事务写完。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlushBatch {
    pub focus: Vec<FocusSpan>,
    pub presence: Vec<PresenceSpan>,
    /// 同一 (minute_ts, app_id) 可以出现多次，写入时累加
    pub input: Vec<InputMinute>,
    pub key_hours: Vec<KeyHourCount>,
    pub shortcuts: Vec<ShortcutCount>,
    pub sys_events: Vec<SysEvent>,
}

impl FlushBatch {
    pub fn is_empty(&self) -> bool {
        self.focus.is_empty()
            && self.presence.is_empty()
            && self.input.is_empty()
            && self.key_hours.is_empty()
            && self.shortcuts.is_empty()
            && self.sys_events.is_empty()
    }

    pub fn clear(&mut self) {
        self.focus.clear();
        self.presence.clear();
        self.input.clear();
        self.key_hours.clear();
        self.shortcuts.clear();
        self.sys_events.clear();
    }
}

// ---------------------------------------------------------------- 查询结果

/// 时间色带上的一段：某个应用在 `[start, end)` 前台。段与段之间的空白就是离开 / 没有记录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineSegment {
    pub app_id: AppId,
    pub start: i64,
    pub end: i64,
}

/// 某应用在区间内的前台时长。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppUsage {
    pub app_id: AppId,
    pub secs: i64,
}

/// 某个逻辑日的屏幕时长。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayTotal {
    pub day: Date,
    pub range: TimeRange,
    pub secs: i64,
}

/// 某个逻辑日的汇总（主页用）。由 [`crate::stats::day_summary`] 生成，
/// 再用 [`crate::ipc::LiveDelta::merge_into`] 合并 daemon 内存里还没落盘的数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaySummary {
    pub day: Date,
    pub range: TimeRange,
    /// 屏幕时长（秒）
    pub screen_secs: i64,
    /// 时间色带（按时间排序）
    pub timeline: Vec<TimelineSegment>,
    /// 全部应用按时长降序，取前 N 个就是 Top N
    pub apps: Vec<AppUsage>,
    pub input: InputCounts,
    /// 所在周（周一到周日）每天的时长
    pub week: Vec<DayTotal>,
}

impl DaySummary {
    pub fn top_apps(&self, n: usize) -> &[AppUsage] {
        &self.apps[..n.min(self.apps.len())]
    }
}
