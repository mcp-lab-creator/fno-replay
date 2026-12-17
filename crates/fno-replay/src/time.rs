//! Dates and timestamps in exchange time (IST), stored as integers.
//!
//! All timestamps are naive Indian Standard Time. Inputs that carry an explicit
//! UTC offset (`Z`, `+00:00`, `+05:30`, ...) are converted to IST on parsing.

use std::fmt;

const SECS_PER_DAY: i64 = 86_400;
const IST_OFFSET_SECS: i64 = 5 * 3600 + 30 * 60;

/// A calendar date. Stored as days since 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    days: i32,
}

impl Date {
    /// Builds a date, returning `None` if it does not exist.
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Date> {
        if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date {
            days: days_from_civil(year, month, day),
        })
    }

    /// Returns `(year, month, day)`.
    pub fn ymd(self) -> (i32, u32, u32) {
        civil_from_days(self.days)
    }

    /// Days since 1970-01-01.
    pub fn days_since_epoch(self) -> i32 {
        self.days
    }

    /// The date `n` days later (or earlier, if `n` is negative).
    pub fn plus_days(self, n: i32) -> Date {
        Date {
            days: self.days + n,
        }
    }

    /// Day of the week, Monday = 0 to Sunday = 6.
    pub fn weekday(self) -> u32 {
        // 1970-01-01 was a Thursday (3).
        u32::try_from((self.days + 3).rem_euclid(7)).expect("0..7")
    }

    /// Parses `YYYY-MM-DD` or `DD-Mon-YYYY` (e.g. `25-Nov-2025`, as in exchange bhavcopies).
    pub fn parse(s: &str) -> Option<Date> {
        let s = s.trim();
        let parts: Vec<&str> = s.split('-').collect();
        if parts.len() != 3 {
            return None;
        }
        if parts[0].len() == 4 {
            let y = parse_digits(parts[0])?;
            let m = parse_digits(parts[1])?;
            let d = parse_digits(parts[2])?;
            if parts[1].len() != 2 || parts[2].len() != 2 {
                return None;
            }
            return Date::from_ymd(i32::try_from(y).ok()?, m, d);
        }
        if parts[2].len() == 4 && parts[1].len() == 3 {
            let d = parse_digits(parts[0])?;
            let m = month_from_abbrev(parts[1])?;
            let y = parse_digits(parts[2])?;
            return Date::from_ymd(i32::try_from(y).ok()?, m, d);
        }
        None
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = self.ymd();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

/// A time of day, in seconds since midnight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay {
    secs: u32,
}

impl TimeOfDay {
    /// Builds a time of day, returning `None` if out of range.
    pub fn from_hms(h: u32, m: u32, s: u32) -> Option<TimeOfDay> {
        if h > 23 || m > 59 || s > 59 {
            return None;
        }
        Some(TimeOfDay {
            secs: h * 3600 + m * 60 + s,
        })
    }

    /// Like [`TimeOfDay::from_hms`] but panics on invalid input. For constants.
    pub const fn hms(h: u32, m: u32, s: u32) -> TimeOfDay {
        assert!(h <= 23 && m <= 59 && s <= 59, "invalid time of day");
        TimeOfDay {
            secs: h * 3600 + m * 60 + s,
        }
    }

    /// Seconds since midnight.
    pub fn secs(self) -> u32 {
        self.secs
    }

    /// Parses `HH:MM`, `HH:MM:SS` or `HH:MM:SS.000` (fractional seconds must be zero).
    pub fn parse(s: &str) -> Option<TimeOfDay> {
        let (main, frac) = match s.split_once('.') {
            Some((m, f)) => (m, Some(f)),
            None => (s, None),
        };
        if let Some(f) = frac {
            if f.is_empty() || !f.bytes().all(|b| b == b'0') {
                return None;
            }
        }
        let parts: Vec<&str> = main.split(':').collect();
        if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.len() != 2) {
            return None;
        }
        let h = parse_digits(parts[0])?;
        let m = parse_digits(parts[1])?;
        let sec = match parts.get(2) {
            Some(p) => parse_digits(p)?,
            None => 0,
        };
        TimeOfDay::from_hms(h, m, sec)
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (h, m, s) = (self.secs / 3600, (self.secs / 60) % 60, self.secs % 60);
        write!(f, "{h:02}:{m:02}:{s:02}")
    }
}

/// A point in time, in IST. Stored as seconds since 1970-01-01 00:00:00 IST.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp {
    secs: i64,
}

impl Timestamp {
    /// Combines a date and a time of day.
    pub fn new(date: Date, time: TimeOfDay) -> Timestamp {
        Timestamp {
            secs: i64::from(date.days) * SECS_PER_DAY + i64::from(time.secs),
        }
    }

    /// The calendar date (IST).
    pub fn date(self) -> Date {
        let days = self.secs.div_euclid(SECS_PER_DAY);
        Date {
            days: i32::try_from(days).expect("timestamp out of range"),
        }
    }

    /// The time of day (IST).
    pub fn time_of_day(self) -> TimeOfDay {
        let secs = self.secs.rem_euclid(SECS_PER_DAY);
        TimeOfDay {
            secs: u32::try_from(secs).expect("rem_euclid is within a day"),
        }
    }

    /// Seconds since 1970-01-01 00:00:00 IST.
    pub fn secs_since_epoch_ist(self) -> i64 {
        self.secs
    }

    /// This timestamp moved forward by `secs` seconds.
    pub fn plus_secs(self, secs: u32) -> Timestamp {
        Timestamp {
            secs: self.secs + i64::from(secs),
        }
    }

    /// Parses `YYYY-MM-DD HH:MM[:SS]` (or with `T` as separator).
    ///
    /// Without an offset the value is taken as IST. With an offset (`Z`, `+00:00`,
    /// `+05:30`, ...) it is converted to IST.
    pub fn parse(s: &str) -> Option<Timestamp> {
        let s = s.trim();
        if !s.is_ascii() || s.len() < 16 {
            return None;
        }
        let (date_part, rest) = s.split_at(10);
        let date = Date::parse(date_part)?;
        let rest = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('T'))?;

        let (time_part, offset_secs) = if let Some(t) = rest.strip_suffix('Z') {
            (t, 0)
        } else if rest.len() > 6
            && matches!(rest.as_bytes()[rest.len() - 6], b'+' | b'-')
            && rest.as_bytes()[rest.len() - 3] == b':'
        {
            let (t, off) = rest.split_at(rest.len() - 6);
            let sign: i64 = if off.starts_with('-') { -1 } else { 1 };
            let oh = i64::from(parse_digits(&off[1..3])?);
            let om = i64::from(parse_digits(&off[4..6])?);
            if oh > 14 || om > 59 {
                return None;
            }
            (t, sign * (oh * 3600 + om * 60))
        } else {
            (rest, IST_OFFSET_SECS)
        };

        let time = TimeOfDay::parse(time_part)?;
        let naive = Timestamp::new(date, time).secs;
        Some(Timestamp {
            secs: naive - offset_secs + IST_OFFSET_SECS,
        })
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.date(), self.time_of_day())
    }
}

fn parse_digits(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 9 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn month_from_abbrev(s: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = s.to_ascii_lowercase();
    MONTHS
        .iter()
        .position(|m| *m == lower)
        .map(|i| u32::try_from(i).expect("12 months") + 1)
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

// Howard Hinnant's civil date algorithms (public domain).
fn days_from_civil(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = u32::try_from(y - era * 400).expect("year of era is non-negative");
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + i32::try_from(doe).expect("day of era fits") - 719_468
}

fn civil_from_days(z: i32) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = u32::try_from(z - era * 146_097).expect("day of era is non-negative");
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = i32::try_from(yoe).expect("year of era fits") + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_round_trip() {
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (2024, 12, 31), (2025, 11, 24)] {
            let date = Date::from_ymd(y, m, d).unwrap();
            assert_eq!(date.ymd(), (y, m, d));
        }
        assert_eq!(Date::from_ymd(1970, 1, 1).unwrap().days_since_epoch(), 0);
        assert!(Date::from_ymd(2025, 2, 29).is_none());
        assert!(Date::from_ymd(2025, 13, 1).is_none());
    }

    #[test]
    fn date_formats() {
        let d = Date::from_ymd(2025, 11, 25).unwrap();
        assert_eq!(Date::parse("2025-11-25"), Some(d));
        assert_eq!(Date::parse("25-Nov-2025"), Some(d));
        assert_eq!(Date::parse("25-NOV-2025"), Some(d));
        assert_eq!(Date::parse("2025-1-25"), None);
        assert_eq!(Date::parse("11/25/2025"), None);
        assert_eq!(d.to_string(), "2025-11-25");
    }

    #[test]
    fn timestamp_parse_ist_default() {
        let t = Timestamp::parse("2025-11-24 09:15:00").unwrap();
        assert_eq!(t.to_string(), "2025-11-24 09:15:00");
        assert_eq!(Timestamp::parse("2025-11-24T09:15"), Some(t));
        assert_eq!(Timestamp::parse("2025-11-24 09:15:00.000"), Some(t));
        assert_eq!(Timestamp::parse("2025-11-24 09:15:00+05:30"), Some(t));
    }

    #[test]
    fn timestamp_parse_converts_offsets() {
        let ist = Timestamp::parse("2025-11-24 09:15:00").unwrap();
        assert_eq!(Timestamp::parse("2025-11-24T03:45:00Z"), Some(ist));
        assert_eq!(Timestamp::parse("2025-11-24 03:45:00+00:00"), Some(ist));
    }

    #[test]
    fn timestamp_rejects_garbage() {
        for s in [
            "",
            "09:15",
            "2025-11-24",
            "2025-11-24 9:15",
            "2025-11-24 09:15:00.500",
            "2025-11-24 25:00:00",
            "2025-11-31 09:15:00",
        ] {
            assert_eq!(Timestamp::parse(s), None, "{s}");
        }
    }

    #[test]
    fn plus_days_and_weekday() {
        let d = Date::from_ymd(2025, 12, 30).unwrap();
        assert_eq!(d.plus_days(2), Date::from_ymd(2026, 1, 1).unwrap());
        assert_eq!(d.plus_days(-30), Date::from_ymd(2025, 11, 30).unwrap());
        assert_eq!(Date::from_ymd(2025, 11, 25).unwrap().weekday(), 1); // Tuesday
        assert_eq!(Date::from_ymd(1970, 1, 1).unwrap().weekday(), 3); // Thursday
        assert_eq!(Date::from_ymd(2026, 12, 20).unwrap().weekday(), 6); // Sunday
    }
}
