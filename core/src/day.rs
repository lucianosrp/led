//! Days as text ("2026-12-25") and as numbers, without a calendar library.

use std::ops::Range;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The UTC day of a time, as 2026-12-25 (Howard Hinnant's civil_from_days).
pub fn day_of(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// "2026-12-25 09:27:39..." (UTC) as unix seconds; 0 when it isn't a time.
pub fn secs_of(s: &str) -> i64 {
    let n = |r: Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (n(0..4), n(5..7), n(8..10)) else { return 0 };
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    days * 86_400 + n(11..13).unwrap_or(0) * 3600 + n(14..16).unwrap_or(0) * 60 + n(17..19).unwrap_or(0)
}

pub fn today() -> String {
    day_of(now())
}

/// `by` days later, or earlier when negative.
pub fn shift(day: &str, by: i64) -> String {
    day_of(secs_of(day) + by * 86_400)
}

/// How often something comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Week,
    Fortnight,
    Month,
    Year,
}

/// The next of a series. `on` is the day of the month it is meant for: the
/// 31st is the 28th in February, and the 31st again in March. The app does the
/// same (`app/js/days.js`): both are held to `core/tests/days.json`.
pub fn next(day: &str, every: Every, on: u8) -> String {
    let months = match every {
        Every::Week => return shift(day, 7),
        Every::Fortnight => return shift(day, 14),
        Every::Month => 1,
        Every::Year => 12,
    };
    let n = |r: Range<usize>| day.get(r).and_then(|x| x.parse::<i64>().ok()).unwrap_or(1);
    let month = n(0..4) * 12 + n(5..7) - 1 + months;
    let first = format!("{:04}-{:02}-01", month.div_euclid(12), month.rem_euclid(12) + 1);
    let same = shift(&first, i64::from(on.clamp(1, 31)) - 1);
    if same[..7] == first[..7] { same } else { shift(&format!("{}-01", &same[..7]), -1) }
}

/// A real day, written like 2026-12-25, from 1990 to 2100.
pub fn is_day(s: &str) -> bool {
    s.len() == 10 && s.get(..4).is_some_and(|y| ("1990"..="2100").contains(&y)) && day_of(secs_of(s)) == s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_seconds_agree() {
        assert_eq!(day_of(0), "1970-01-01");
        assert_eq!(secs_of("2026-12-25 09:27:39.123"), 1_798_190_859);
        assert_eq!(day_of(secs_of("2024-02-29")), "2024-02-29");
        assert_eq!((shift("2024-03-01", -1), shift("2025-12-31", 1)), ("2024-02-29".into(), "2026-01-01".into()));
        assert_eq!(secs_of("soon"), 0);
    }

    #[test]
    fn a_series_keeps_its_day() {
        let cases: Vec<(String, Every, u8, String)> = serde_json::from_str(include_str!("../tests/days.json")).unwrap();
        for (day, every, on, want) in cases {
            assert_eq!(next(&day, every, on), want, "{day} {every:?} {on}");
        }
    }

    #[test]
    fn only_real_days_count() {
        assert!(is_day("2026-12-25") && is_day("2024-02-29"));
        for no in ["2026-02-31", "2025-02-29", "2026-13-01", "0000-04-16", "2026-1-1", "2026-12-25 10:00", "", "20261225ab"] {
            assert!(!is_day(no), "{no}");
        }
    }
}
