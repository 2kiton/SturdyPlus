//! Works out the numbers in the Stats window from the days in the focus log.
//!
//! Weeks run from Monday to Sunday.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::logic::day::Day;

/// What was done on one day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DayTotal {
    pub focus: Duration,
    /// Focus sessions that ran to the end.
    pub sessions: u32,
}

/// Every day with something recorded, in order.
pub type History = BTreeMap<Day, DayTotal>;

/// The tallest bar stands for at least this much, so that five minutes in an
/// otherwise empty week doesn't look like a triumph.
const SMALLEST_SCALE: Duration = Duration::from_secs(60 * 60);

/// One week of the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Week {
    monday: Day,
    /// Monday first.
    totals: [DayTotal; 7],
}

impl Week {
    /// The week that is `weeks_back` weeks before the one `today` is in.
    pub fn new(history: &History, today: Day, weeks_back: u32) -> Self {
        let monday = today.monday().plus(-7 * i64::from(weeks_back));
        let totals = std::array::from_fn(|index| {
            let day = monday.plus(index as i64);
            history.get(&day).copied().unwrap_or_default()
        });
        Self { monday, totals }
    }

    /// Each day of the week and what was done on it.
    pub fn days(&self) -> impl Iterator<Item = (Day, DayTotal)> {
        let monday = self.monday;
        let with_day = move |(index, total)| (monday.plus(index as i64), total);
        self.totals.into_iter().enumerate().map(with_day)
    }

    pub fn focus(&self) -> Duration {
        // Unlike `sum`, this can't crash on an absurd number in the file.
        let add = |sum: Duration, day: &DayTotal| sum.saturating_add(day.focus);
        self.totals.iter().fold(Duration::ZERO, add)
    }

    pub fn sessions(&self) -> u32 {
        let add = |sum: u32, day: &DayTotal| sum.saturating_add(day.sessions);
        self.totals.iter().fold(0, add)
    }

    /// The average over the days with any focus time. Days off are left out,
    /// and so are days that haven't happened yet.
    pub fn average(&self) -> Duration {
        let active = self.totals.iter().filter(|day| !day.focus.is_zero());
        self.focus() / (active.count() as u32).max(1)
    }

    /// How tall to draw a day's bar, from 0 (nothing) to 1 (full height).
    pub fn bar_height(&self, total: DayTotal) -> f64 {
        let longest = self.totals.iter().map(|day| day.focus).max();
        let scale = longest.unwrap_or_default().max(SMALLEST_SCALE);
        total.focus.as_secs_f64() / scale.as_secs_f64()
    }

    /// The dates it covers, such as "14 – 20 December" or
    /// "30 November – 6 December". The year is only added if it isn't
    /// `today`'s.
    pub fn dates(&self, today: Day) -> String {
        let (_, first_month, first) = self.monday.date();
        let (year, last_month, last) = self.monday.plus(6).date();
        let mut text = if first_month == last_month {
            format!("{first} – {last} {}", month_name(last_month))
        } else {
            let (from, to) = (month_name(first_month), month_name(last_month));
            format!("{first} {from} – {last} {to}")
        };
        if year != today.date().0 {
            text.push_str(&format!(" {year}"));
        }
        text
    }
}

// ----- Wording, shared by the Mac's and Windows' Stats windows -----

/// The numbers under the chart, in the order `Week::numbers` gives them.
pub const NUMBER_NAMES: [&str; 3] = ["Focus time", "Sessions finished", "Average active day"];

/// The note at the bottom of the window.
pub const EXPLANATION: &str = "Only time with the focus timer running counts, not pauses or breaks.";

/// The arrow buttons, for tooltips and screen readers.
pub const EARLIER_WEEK: &str = "Earlier week";
pub const LATER_WEEK: &str = "Later week";

/// The name of the week `weeks_back` weeks ago, such as "Last week".
pub fn week_name(weeks_back: u32) -> String {
    match weeks_back {
        0 => "This week".to_owned(),
        1 => "Last week".to_owned(),
        _ => format!("{weeks_back} weeks ago"),
    }
}

impl Week {
    /// The numbers under the chart, in the order of `NUMBER_NAMES`.
    pub fn numbers(&self) -> [String; 3] {
        [
            short_time(self.focus()),
            self.sessions().to_string(),
            short_time(self.average()),
        ]
    }
}

/// Whether the history has anything from before the week shown, so that there
/// is a point in going further back.
pub fn has_earlier(history: &History, today: Day, weeks_back: u32) -> bool {
    let monday = today.monday().plus(-7 * i64::from(weeks_back));
    history.range(..monday).next().is_some()
}

/// A length of time in few letters, such as "1h 5m". Part-minutes are left
/// off, so a day never claims more than was done.
pub fn short_time(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) if time.as_secs() > 0 => "<1m".to_owned(),
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    }
}

/// A whole day in words, for tooltips and VoiceOver, such as
/// "Friday 18 December: 1 hour 5 minutes, 2 sessions finished".
pub fn describe(day: Day, total: DayTotal) -> String {
    let (_, month, date) = day.date();
    let name = WEEKDAYS[day.weekday()];
    let month = month_name(month);
    let minutes = total.focus.as_secs() / 60;
    let time = match (minutes / 60, minutes % 60) {
        (0, 0) if total.focus.as_secs() > 0 => "under a minute".to_owned(),
        (0, 0) => "no focus time".to_owned(),
        (0, minutes) => count(minutes, "minute"),
        (hours, 0) => count(hours, "hour"),
        (hours, minutes) => format!("{} {}", count(hours, "hour"), count(minutes, "minute")),
    };
    let mut text = format!("{name} {date} {month}: {time}");
    if total.sessions > 0 {
        let sessions = count(u64::from(total.sessions), "session");
        text.push_str(&format!(", {sessions} finished"));
    }
    text
}

/// Monday first, matching `Day::weekday`.
pub const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// `month` counts from 1.
fn month_name(month: i64) -> &'static str {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    MONTHS[(month - 1) as usize]
}

/// "1 minute", "2 minutes".
fn count(number: u64, thing: &str) -> String {
    let ending = if number == 1 { "" } else { "s" };
    format!("{number} {thing}{ending}")
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    fn minutes(minutes: u64) -> Duration {
        Duration::from_secs(minutes * 60)
    }

    fn total(focus_minutes: u64, sessions: u32) -> DayTotal {
        DayTotal {
            focus: minutes(focus_minutes),
            sessions,
        }
    }

    /// Saturday 19 December 2026.
    fn today() -> Day {
        Day::from_date(2026, 12, 19)
    }

    fn history() -> History {
        History::from([
            (Day::from_date(2026, 12, 13), total(500, 9)), // Last Sunday.
            (Day::from_date(2026, 12, 14), total(60, 2)),  // This Monday.
            (Day::from_date(2026, 12, 19), total(120, 4)),
        ])
    }

    #[test]
    fn a_week_runs_from_monday_to_sunday() {
        let week = Week::new(&history(), today(), 0);
        let days: Vec<_> = week.days().collect();
        assert_eq!(days[0], (Day::from_date(2026, 12, 14), total(60, 2)));
        assert_eq!(days[5], (today(), total(120, 4)));
        assert_eq!(days[6], (Day::from_date(2026, 12, 20), total(0, 0)));
        assert_eq!(week.focus(), minutes(180));
        assert_eq!(week.sessions(), 6);
        assert_eq!(week.average(), minutes(90)); // Over two days, not seven.

        let last_week = Week::new(&history(), today(), 1);
        assert_eq!(last_week.focus(), minutes(500));
    }

    #[test]
    fn an_empty_week_is_all_zeroes() {
        let week = Week::new(&History::new(), today(), 3);
        assert_eq!(week.focus(), Duration::ZERO);
        assert_eq!(week.average(), Duration::ZERO);
        assert_eq!(week.bar_height(total(0, 0)), 0.0);
    }

    #[test]
    fn absurd_numbers_do_not_crash_it() {
        let huge = DayTotal {
            focus: Duration::from_secs(u64::MAX),
            sessions: u32::MAX,
        };
        let history = History::from([(today(), huge), (today().previous(), huge)]);
        let week = Week::new(&history, today(), 0);
        assert_eq!(week.focus(), Duration::MAX);
        assert_eq!(week.sessions(), u32::MAX);
        assert_eq!(week.bar_height(huge), 1.0);
        short_time(week.average());
        describe(today(), huge);
    }

    #[test]
    fn the_longest_day_gets_the_tallest_bar() {
        let week = Week::new(&history(), today(), 0);
        assert_eq!(week.bar_height(total(120, 4)), 1.0);
        assert_eq!(week.bar_height(total(60, 2)), 0.5);

        // But a few minutes alone in a week stay small.
        let quiet = History::from([(today(), total(6, 0))]);
        let week = Week::new(&quiet, today(), 0);
        assert_eq!(week.bar_height(total(6, 0)), 0.1);
    }

    #[test]
    fn only_goes_back_as_far_as_there_is_history() {
        assert!(has_earlier(&history(), today(), 0));
        assert!(!has_earlier(&history(), today(), 1));
        assert!(!has_earlier(&History::new(), today(), 0));
    }

    #[test]
    fn writes_the_dates_of_a_week() {
        let dates = |back| Week::new(&History::new(), today(), back).dates(today());
        assert_eq!(dates(0), "14 – 20 December");
        assert_eq!(dates(2), "30 November – 6 December");
        assert_eq!(dates(52), "15 – 21 December 2025");
    }

    #[test]
    fn names_weeks_and_their_numbers() {
        assert_eq!(week_name(0), "This week");
        assert_eq!(week_name(1), "Last week");
        assert_eq!(week_name(3), "3 weeks ago");
        let week = Week::new(&history(), today(), 0);
        assert_eq!(week.numbers(), ["3h", "6", "1h 30m"]);
    }

    #[test]
    fn writes_times_briefly_and_in_words() {
        let seconds = Duration::from_secs;
        assert_eq!(short_time(seconds(0)), "0m");
        assert_eq!(short_time(seconds(59)), "<1m");
        assert_eq!(short_time(seconds(119)), "1m");
        assert_eq!(short_time(minutes(120)), "2h");
        assert_eq!(short_time(minutes(125)), "2h 5m");

        let words = |total| describe(today(), total);
        assert_eq!(words(total(0, 0)), "Saturday 19 December: no focus time");
        assert_eq!(
            words(total(61, 1)),
            "Saturday 19 December: 1 hour 1 minute, 1 session finished"
        );
        assert_eq!(
            words(total(120, 4)),
            "Saturday 19 December: 2 hours, 4 sessions finished"
        );
    }
}
