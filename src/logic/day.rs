//! Calendar days, such as 2026-12-19, used to keep focus time per day.
//!
//! A day is stored as a plain number, which makes "the day before" easy. In
//! files it is written as a date.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// One day on the calendar, counted from 1 January 1970 (day 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Day(i64);

/// A moment on the user's own clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub day: Day,
    pub since_midnight: Duration,
}

// The two conversions below are a well-known method by Howard Hinnant
// ("chrono-Compatible Low-Level Date Algorithms"). It pretends the year
// starts in March, so that the leap day comes last, and works in "eras" of
// 400 years, after which the calendar repeats exactly.
const DAYS_PER_ERA: i64 = 146_097;
/// From 1 March of the year 0 to 1 January 1970.
const DAYS_BEFORE_1970: i64 = 719_468;

impl Day {
    /// The day with this date. `month` and `day` count from 1.
    pub fn from_date(year: i64, month: i64, day: i64) -> Self {
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let months_since_march = (month + 9) % 12;
        let day_of_year = (153 * months_since_march + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        Self(era * DAYS_PER_ERA + day_of_era - DAYS_BEFORE_1970)
    }

    /// The year, month and day of the month.
    pub fn date(self) -> (i64, i64, i64) {
        let days = self.0 + DAYS_BEFORE_1970;
        let era = days.div_euclid(DAYS_PER_ERA);
        let day_of_era = days.rem_euclid(DAYS_PER_ERA);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let months_since_march = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * months_since_march + 2) / 5 + 1;
        let month = (months_since_march + 2) % 12 + 1;
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        (year, month, day)
    }

    /// The day before this one.
    pub fn previous(self) -> Self {
        self.plus(-1)
    }

    /// The day this many days later, or earlier if negative.
    pub fn plus(self, days: i64) -> Self {
        Self(self.0 + days)
    }

    /// The day of the week: 0 is Monday and 6 is Sunday.
    pub fn weekday(self) -> usize {
        // Day 0, 1 January 1970, was a Thursday, which is 3.
        (self.0 + 3).rem_euclid(7) as usize
    }

    /// The Monday of the week this day is in.
    pub fn monday(self) -> Self {
        self.plus(-(self.weekday() as i64))
    }
}

/// Writes the day as "2026-12-19".
impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (year, month, day) = self.date();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

impl From<Day> for String {
    fn from(day: Day) -> Self {
        day.to_string()
    }
}

/// Reads a day written as "2026-12-19".
impl TryFrom<String> for Day {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let parts: Vec<i64> = text
            .split('-')
            .filter_map(|part| part.parse().ok())
            .collect();
        if let [year, month @ 1..=12, day @ 1..=31] = parts[..] {
            let result = Self::from_date(year, month, day);
            // Writing it back catches dates that don't exist, like 30 February.
            if result.to_string() == text {
                return Ok(result);
            }
        }
        Err(format!("{text:?} is not a date like 2026-12-19"))
    }
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_real_calendar() {
        assert_eq!(Day::from_date(1970, 1, 1), Day(0));
        // 20,000 days after 1 January 1970.
        assert_eq!(Day::from_date(2024, 10, 4), Day(20_000));
        assert_eq!(
            Day::from_date(2026, 1, 1).previous().to_string(),
            "2025-12-31"
        );
        assert_eq!(
            Day::from_date(2028, 3, 1).previous().to_string(),
            "2028-02-29"
        );
        assert_eq!(
            Day::from_date(2027, 3, 1).previous().to_string(),
            "2027-02-28"
        );
    }

    #[test]
    fn knows_the_day_of_the_week() {
        let saturday = Day::from_date(2026, 12, 19);
        assert_eq!(saturday.weekday(), 5);
        assert_eq!(saturday.monday(), Day::from_date(2026, 12, 14));
        assert_eq!(saturday.monday().monday(), saturday.monday());
        // Sunday ends a week rather than starting one.
        assert_eq!(saturday.plus(1).monday(), saturday.monday());
        assert_eq!(saturday.plus(2).weekday(), 0);
    }

    #[test]
    fn every_day_survives_being_written_and_read() {
        for number in -1000..60_000 {
            let day = Day(number);
            let (year, month, date) = day.date();
            assert_eq!(Day::from_date(year, month, date), day);
            assert_eq!(Day::try_from(day.to_string()), Ok(day));
        }
    }

    #[test]
    fn refuses_text_that_is_not_a_date() {
        for text in [
            "",
            "today",
            "2026-12",
            "2026-13-01",
            "2027-02-29",
            "2026-1-5",
        ] {
            assert!(Day::try_from(text.to_owned()).is_err(), "{text:?}");
        }
    }
}
