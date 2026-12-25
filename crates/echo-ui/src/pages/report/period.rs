//! 报告的期间：哪一周 / 哪个月 / 哪一年，以及能不能看、能不能往前往后翻。
//!
//! 「已生成」的规则与 `echo_core::report::availability` 一致：周报在下周一之后、月报在下月 1 日之后、
//! 年度回响从 12 月 15 日开放；过去的年份始终可看。

use echo_core::daytime;
use echo_core::report::{self, ReportKind};
use time::{Date, Month};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportPeriod {
    /// 那一周的周一
    Week(Date),
    Month(i32, Month),
    Year(i32),
}

impl ReportPeriod {
    /// 最近一份已经生成的报告（年度回响：今年，可能还没开放）。`kind`：0 周 / 1 月 / 2 年。
    pub fn latest(kind: i32, today: Date) -> Self {
        let a = report::availability(today);
        match kind {
            0 => ReportPeriod::Week(a.last_week_monday),
            1 => {
                let (y, m) = a.last_month;
                ReportPeriod::Month(y, Month::try_from(m).unwrap_or(Month::January))
            }
            _ => ReportPeriod::Year(today.year()),
        }
    }

    pub fn kind(self) -> ReportKind {
        match self {
            ReportPeriod::Week(_) => ReportKind::Week,
            ReportPeriod::Month(..) => ReportKind::Month,
            ReportPeriod::Year(_) => ReportKind::Year,
        }
    }

    pub fn kind_index(self) -> i32 {
        match self {
            ReportPeriod::Week(_) => 0,
            ReportPeriod::Month(..) => 1,
            ReportPeriod::Year(_) => 2,
        }
    }

    pub fn first(self) -> Date {
        match self {
            ReportPeriod::Week(monday) => monday,
            ReportPeriod::Month(y, m) => Date::from_calendar_date(y, m, 1).unwrap_or(Date::MIN),
            ReportPeriod::Year(y) => {
                Date::from_calendar_date(y, Month::January, 1).unwrap_or(Date::MIN)
            }
        }
    }

    pub fn last(self) -> Date {
        match self {
            ReportPeriod::Week(monday) => monday + time::Duration::days(6),
            ReportPeriod::Month(..) => daytime::month_bounds(self.first()).1,
            ReportPeriod::Year(y) => {
                Date::from_calendar_date(y, Month::December, 31).unwrap_or(Date::MAX)
            }
        }
    }

    pub fn prev(self) -> Self {
        match self {
            ReportPeriod::Week(monday) => ReportPeriod::Week(monday - time::Duration::days(7)),
            ReportPeriod::Month(..) => {
                let p = daytime::prev_day(self.first());
                ReportPeriod::Month(p.year(), p.month())
            }
            ReportPeriod::Year(y) => ReportPeriod::Year(y - 1),
        }
    }

    pub fn next(self) -> Self {
        match self {
            ReportPeriod::Week(monday) => ReportPeriod::Week(monday + time::Duration::days(7)),
            ReportPeriod::Month(..) => {
                let n = daytime::next_day(self.last());
                ReportPeriod::Month(n.year(), n.month())
            }
            ReportPeriod::Year(y) => ReportPeriod::Year(y + 1),
        }
    }

    /// 这一期已经生成（年度回响：过去的年份，或今年 12 月 15 日之后）。
    pub fn is_open(self, today: Date) -> bool {
        let a = report::availability(today);
        match self {
            ReportPeriod::Week(monday) => monday <= a.last_week_monday,
            ReportPeriod::Month(..) => self.last() < daytime::month_bounds(today).0,
            ReportPeriod::Year(y) => y < today.year() || (y == today.year() && a.year_open),
        }
    }

    /// 还没开放、但可以显示「12 月 15 日开放」空状态的那一期（只有今年的年度回响）。
    pub fn is_locked(self, today: Date) -> bool {
        matches!(self, ReportPeriod::Year(y) if y == today.year()) && !self.is_open(today)
    }

    /// 能翻到下一期：下一期已经生成，或者是今年还没开放的年度回响（显示低调的空状态）。
    pub fn can_next(self, today: Date) -> bool {
        let n = self.next();
        n.is_open(today) || n.is_locked(today)
    }

    /// 能翻到上一期：上一期结束时已经有记录（`since` 是最早记录的逻辑日）。
    pub fn can_prev(self, since: Option<Date>) -> bool {
        since.is_some_and(|s| self.prev().last() >= s)
    }

    pub fn title(self) -> &'static str {
        match self {
            ReportPeriod::Week(_) => "周报",
            ReportPeriod::Month(..) => "月报",
            ReportPeriod::Year(_) => "年度回响",
        }
    }

    /// 「11 月 30 日 – 12 月 6 日」（跨年或不是今年时带年份）、「2026 年 11 月」、「2026 年」。
    pub fn label(self, today: Date) -> String {
        match self {
            ReportPeriod::Week(_) => {
                let (a, b) = (self.first(), self.last());
                let md = |d: Date| format!("{} 月 {} 日", u8::from(d.month()), d.day());
                if a.year() == b.year() && a.year() == today.year() {
                    format!("{} – {}", md(a), md(b))
                } else if a.year() == b.year() {
                    format!("{} 年 {} – {}", a.year(), md(a), md(b))
                } else {
                    format!("{} 年 {} – {} 年 {}", a.year(), md(a), b.year(), md(b))
                }
            }
            ReportPeriod::Month(y, m) => format!("{y} 年 {} 月", u8::from(m)),
            ReportPeriod::Year(y) => format!("{y} 年"),
        }
    }

    /// 命令行参数：`week` / `month` / `year`。
    pub fn kind_arg(self) -> &'static str {
        match self {
            ReportPeriod::Week(_) => "week",
            ReportPeriod::Month(..) => "month",
            ReportPeriod::Year(_) => "year",
        }
    }

    /// 命令行参数：`2026-11-30` / `2026-11` / `2026`。
    pub fn arg(self) -> String {
        match self {
            ReportPeriod::Week(monday) => daytime::day_key(monday),
            ReportPeriod::Month(y, m) => format!("{y:04}-{:02}", u8::from(m)),
            ReportPeriod::Year(y) => format!("{y:04}"),
        }
    }

    /// 解析命令行参数（周报传任意一天都会对齐到周一）。
    pub fn parse(kind: &str, s: &str) -> Option<Self> {
        match kind {
            "week" => {
                daytime::parse_day_key(s).map(|d| ReportPeriod::Week(daytime::week_monday(d)))
            }
            "month" => {
                let (y, m) = s.split_once('-')?;
                let m = Month::try_from(m.parse::<u8>().ok()?).ok()?;
                Some(ReportPeriod::Month(y.parse().ok()?, m))
            }
            "year" => s.parse().ok().map(ReportPeriod::Year),
            _ => None,
        }
    }

    /// 保存对话框里的默认文件名（不含扩展名）。
    pub fn file_stem(self) -> String {
        format!("Echo {} {}", self.title(), self.arg())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn latest_reports() {
        let today = date!(2026 - 12 - 12); // 周六
        assert_eq!(
            ReportPeriod::latest(0, today),
            ReportPeriod::Week(date!(2026 - 11 - 30))
        );
        assert_eq!(
            ReportPeriod::latest(1, today),
            ReportPeriod::Month(2026, Month::November)
        );
        assert_eq!(ReportPeriod::latest(2, today), ReportPeriod::Year(2026));
    }

    #[test]
    fn navigation_never_reaches_the_future() {
        let today = date!(2026 - 12 - 12);
        let w = ReportPeriod::latest(0, today);
        assert!(w.is_open(today));
        assert!(!w.can_next(today));
        assert!(w.prev().can_next(today));

        let m = ReportPeriod::latest(1, today);
        assert!(m.is_open(today));
        assert!(!m.can_next(today));
        assert_eq!(m.prev(), ReportPeriod::Month(2026, Month::October));
        assert_eq!(
            ReportPeriod::Month(2026, Month::January).prev(),
            ReportPeriod::Month(2025, Month::December)
        );
        assert_eq!(
            ReportPeriod::Month(2025, Month::December).next(),
            ReportPeriod::Month(2026, Month::January)
        );

        // 年度回响：12 月 15 日之前今年是锁着的，去年可看；可以从去年翻到今年（看到「开放」提示）
        let y = ReportPeriod::latest(2, today);
        assert!(y.is_locked(today));
        assert!(!y.is_open(today));
        assert!(!y.can_next(today));
        assert!(y.prev().is_open(today));
        assert!(y.prev().can_next(today));
        let later = date!(2026 - 12 - 15);
        assert!(y.is_open(later));
        assert!(!y.is_locked(later));
    }

    #[test]
    fn prev_needs_records() {
        let w = ReportPeriod::Week(date!(2026 - 11 - 30));
        assert!(!w.can_prev(None));
        assert!(w.can_prev(Some(date!(2026 - 11 - 29))));
        assert!(w.can_prev(Some(date!(2026 - 11 - 23))));
        assert!(!w.can_prev(Some(date!(2026 - 11 - 30))));
    }

    #[test]
    fn labels() {
        let today = date!(2026 - 12 - 12);
        assert_eq!(
            ReportPeriod::Week(date!(2026 - 11 - 30)).label(today),
            "11 月 30 日 – 12 月 6 日"
        );
        assert_eq!(
            ReportPeriod::Week(date!(2025 - 12 - 29)).label(today),
            "2025 年 12 月 29 日 – 2026 年 1 月 4 日"
        );
        assert_eq!(
            ReportPeriod::Month(2026, Month::November).label(today),
            "2026 年 11 月"
        );
        assert_eq!(ReportPeriod::Year(2025).label(today), "2025 年");
    }

    #[test]
    fn args_roundtrip() {
        for p in [
            ReportPeriod::Week(date!(2026 - 11 - 30)),
            ReportPeriod::Month(2026, Month::February),
            ReportPeriod::Year(2025),
        ] {
            assert_eq!(ReportPeriod::parse(p.kind_arg(), &p.arg()), Some(p));
        }
        assert_eq!(
            ReportPeriod::parse("week", "2026-12-03"),
            Some(ReportPeriod::Week(date!(2026 - 11 - 30)))
        );
        assert_eq!(ReportPeriod::parse("month", "2026-13"), None);
        assert_eq!(ReportPeriod::parse("day", "2026"), None);
    }
}
