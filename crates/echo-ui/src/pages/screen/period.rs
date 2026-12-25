//! 日 / 周 / 月期间：计算起止日、前后翻页、标题文字。纯逻辑，可单元测试。

use echo_core::daytime;
use time::{Date, Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Day,
    Week,
    Month,
}

impl Mode {
    pub fn from_index(i: i32) -> Self {
        match i {
            0 => Mode::Day,
            2 => Mode::Month,
            _ => Mode::Week,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Mode::Day => 0,
            Mode::Week => 1,
            Mode::Month => 2,
        }
    }
}

/// 一段连续的逻辑日 `[first, last]`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    pub mode: Mode,
    pub first: Date,
    pub last: Date,
}

pub const WEEKDAYS: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

pub fn weekday_name(d: Date) -> &'static str {
    WEEKDAYS[usize::from(d.weekday().number_days_from_monday())]
}

/// `12月8日`，不在 `this_year` 时带年份。
pub fn month_day(d: Date, this_year: i32) -> String {
    if d.year() == this_year {
        format!("{}月{}日", u8::from(d.month()), d.day())
    } else {
        format!("{}年{}月{}日", d.year(), u8::from(d.month()), d.day())
    }
}

impl Period {
    /// 包含 `date` 的那一天 / 周（周一开头）/ 月。
    pub fn containing(mode: Mode, date: Date) -> Self {
        let (first, last) = match mode {
            Mode::Day => (date, date),
            Mode::Week => {
                let mon = daytime::week_monday(date);
                (mon, mon + Duration::days(6))
            }
            Mode::Month => daytime::month_bounds(date),
        };
        Period { mode, first, last }
    }

    pub fn contains(&self, d: Date) -> bool {
        self.first <= d && d <= self.last
    }

    pub fn prev(&self) -> Self {
        Period::containing(self.mode, daytime::prev_day(self.first))
    }

    pub fn next(&self) -> Self {
        Period::containing(self.mode, daytime::next_day(self.last))
    }

    /// 日期导航上的文字：`12月12日 周六` / `12月8日 – 12月14日` / `2026年12月`。
    pub fn label(&self, today: Date) -> String {
        let y = today.year();
        match self.mode {
            Mode::Day => format!("{} {}", month_day(self.first, y), weekday_name(self.first)),
            Mode::Week => {
                let first = month_day(self.first, y);
                // 同一年：年份最多在开头写一次；跨年：两头都写
                let last_year = if self.first.year() == self.last.year() {
                    self.last.year()
                } else {
                    self.last.year() + 1
                };
                format!("{first} – {}", month_day(self.last, last_year))
            }
            Mode::Month => format!("{}年{}月", self.first.year(), u8::from(self.first.month())),
        }
    }

    /// 环比的对象：当前期间按「同期」比（只比到同一时刻），过去的期间按整段比。
    pub fn compare_noun(&self, current: bool) -> &'static str {
        match (self.mode, current) {
            (Mode::Day, true) => "昨天同一时间",
            (Mode::Day, false) => "前一天",
            (Mode::Week, true) => "上周同期",
            (Mode::Week, false) => "上一周",
            (Mode::Month, true) => "上月同期",
            (Mode::Month, false) => "上个月",
        }
    }

    /// 总时长上方的说明。
    pub fn total_caption(&self, current: bool) -> &'static str {
        match (self.mode, current) {
            (Mode::Day, true) => "今天的屏幕时间",
            (Mode::Day, false) => "这一天的屏幕时间",
            (Mode::Week, true) => "本周的屏幕时间",
            (Mode::Week, false) => "这一周的屏幕时间",
            (Mode::Month, true) => "本月的屏幕时间",
            (Mode::Month, false) => "这个月的屏幕时间",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Month;

    fn d(y: i32, m: u8, day: u8) -> Date {
        Date::from_calendar_date(y, Month::try_from(m).unwrap(), day).unwrap()
    }

    #[test]
    fn week_starts_monday_and_pages() {
        let p = Period::containing(Mode::Week, d(2026, 12, 12));
        assert_eq!((p.first, p.last), (d(2026, 12, 7), d(2026, 12, 13)));
        assert_eq!(p.prev().first, d(2026, 11, 30));
        assert_eq!(p.next().first, d(2026, 12, 14));
        assert_eq!(p.label(d(2026, 12, 12)), "12月7日 – 12月13日");
    }

    #[test]
    fn labels_include_year_when_needed() {
        let today = d(2026, 12, 12);
        let p = Period::containing(Mode::Week, d(2025, 12, 30));
        assert_eq!(p.label(today), "2025年12月29日 – 2026年1月4日");
        let p = Period::containing(Mode::Week, d(2025, 6, 4));
        assert_eq!(p.label(today), "2025年6月2日 – 6月8日");
        let p = Period::containing(Mode::Day, today);
        assert_eq!(p.label(today), "12月12日 周六");
        let p = Period::containing(Mode::Month, d(2026, 2, 10));
        assert_eq!((p.first, p.last), (d(2026, 2, 1), d(2026, 2, 28)));
        assert_eq!(p.label(today), "2026年2月");
        assert_eq!(p.prev().first, d(2026, 1, 1));
    }
}
