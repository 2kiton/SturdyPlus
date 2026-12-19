//! Remembers how much the user focused on each day.
//!
//! `timer.rs` reports each stretch of focus time, `mac/app.rs` passes it on
//! to here, and this file adds it up and saves it. The file looks like this:
//!
//! ```json
//! { "2026-12-19": { "focus_seconds": 5400, "sessions": 3 } }
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::logic::day::{Day, LocalTime};
use crate::logic::stats::{DayTotal, History};
use crate::logic::storage;

/// What was done on one day, as written in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct SavedDay {
    focus_seconds: u64,
    /// Focus sessions that ran to the end, without being skipped or reset.
    sessions: u32,
}

/// The whole file. A `BTreeMap` keeps the days in order.
type SavedDays = BTreeMap<Day, SavedDay>;

/// The same, for time that isn't in the file yet. It keeps parts of a second,
/// as many tiny stretches are added up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct UnsavedDay {
    focus: Duration,
    sessions: u32,
}

/// Adds up focus time and writes it to the file.
///
/// It only holds what is new since the last save, and each save adds that to
/// whatever is in the file. So if two copies of the app are open, neither
/// wipes out what the other recorded. (Only if both saved in the same few
/// milliseconds could one lose its last minute, which isn't worth guarding
/// against.)
#[derive(Default)]
pub struct FocusLog {
    unsaved: BTreeMap<Day, UnsavedDay>,
}

impl FocusLog {
    /// Adds a stretch of focus time that ended at `end`. `finished` is true
    /// if it completed a focus session.
    pub fn add(&mut self, end: LocalTime, length: Duration, finished: bool) {
        // A stretch that began before midnight is shared between both days.
        // This matters after sleep, when one stretch can be many minutes.
        let on_last_day = length.min(end.since_midnight);
        let last_day = self.unsaved.entry(end.day).or_default();
        last_day.focus += on_last_day;
        last_day.sessions += u32::from(finished);

        let before_midnight = length - on_last_day;
        if !before_midnight.is_zero() {
            let first_day = self.unsaved.entry(end.day.previous()).or_default();
            first_day.focus += before_midnight;
        }
    }

    /// Whether there is anything worth saving: at least a whole second, or a
    /// finished session.
    pub fn has_news(&self) -> bool {
        let is_news = |day: &UnsavedDay| day.focus.as_secs() > 0 || day.sessions > 0;
        self.unsaved.values().any(is_news)
    }

    /// Every day so far: what is in the file, plus what isn't saved yet. If
    /// the file can't be read, it is only the unsaved part.
    pub fn history(&self, path: &Path) -> History {
        let saved = load(path).unwrap_or_else(|error| {
            eprintln!("Could not read the focus log at {path:?}: {error}");
            SavedDays::new()
        });
        let mut history: History = saved
            .into_iter()
            .map(|(day, saved)| {
                let focus = Duration::from_secs(saved.focus_seconds);
                let sessions = saved.sessions;
                (day, DayTotal { focus, sessions })
            })
            .collect();
        for (day, new) in &self.unsaved {
            let total = history.entry(*day).or_default();
            total.focus = total.focus.saturating_add(new.focus);
            total.sessions = total.sessions.saturating_add(new.sessions);
        }
        history
    }

    /// Adds everything new to the file. If that fails, nothing is lost: it is
    /// kept and can be saved later.
    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        if !self.has_news() {
            return Ok(());
        }
        let mut days = load(path)?;
        for (day, new) in &self.unsaved {
            let saved = days.entry(*day).or_default();
            saved.focus_seconds = saved.focus_seconds.saturating_add(new.focus.as_secs());
            saved.sessions = saved.sessions.saturating_add(new.sessions);
        }
        // Days with less than a second so far don't belong in the file yet.
        days.retain(|_, day| *day != SavedDay::default());
        storage::save_json(&days, path)?;

        // The file holds whole seconds. Keep the rest for next time.
        for day in self.unsaved.values_mut() {
            day.focus = Duration::from_nanos(u64::from(day.focus.subsec_nanos()));
            day.sessions = 0;
        }
        self.unsaved.retain(|_, day| !day.focus.is_zero());
        Ok(())
    }
}

/// Reads the file. If there isn't one yet, there are no days.
///
/// A damaged file is renamed rather than overwritten, so that its history
/// could still be rescued by hand, and a new one is started.
fn load(path: &Path) -> io::Result<SavedDays> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(SavedDays::new()),
        Err(error) => return Err(error),
    };
    match serde_json::from_slice(&bytes) {
        Ok(days) => Ok(days),
        Err(error) => {
            let aside = unused_name(path);
            eprintln!("The focus log is damaged ({error}). Keeping it as {aside:?}.");
            fs::rename(path, aside)?;
            Ok(SavedDays::new())
        }
    }
}

/// A name for a damaged file that doesn't replace an earlier one, such as
/// "focus-log.damaged-1.json".
fn unused_name(path: &Path) -> std::path::PathBuf {
    let name = |number| path.with_extension(format!("damaged-{number}.json"));
    let mut number = 1;
    while name(number).exists() {
        number += 1;
    }
    name(number)
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::storage::TestFolder;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// A time on 19 December 2026.
    fn at(hour: u64, minute: u64) -> LocalTime {
        LocalTime {
            day: today(),
            since_midnight: secs(hour * 3600 + minute * 60),
        }
    }

    fn today() -> Day {
        Day::from_date(2026, 12, 19)
    }

    fn saved(focus_seconds: u64, sessions: u32) -> SavedDay {
        SavedDay {
            focus_seconds,
            sessions,
        }
    }

    #[test]
    fn adds_up_the_day_and_writes_it_in_the_promised_form() {
        let folder = TestFolder::new("log-adds-up");
        let path = folder.0.join("focus-log.json");
        let mut log = FocusLog::default();
        log.add(at(10, 0), secs(600), false);
        log.add(at(11, 0), secs(900), true);
        log.save(&path).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        let compact: String = text.split_whitespace().collect();
        assert_eq!(
            compact,
            r#"{"2026-12-19":{"focus_seconds":1500,"sessions":1}}"#
        );

        // Saving again must not count the same time twice.
        assert!(!log.has_news());
        log.save(&path).unwrap();
        assert_eq!(load(&path).unwrap()[&today()], saved(1500, 1));
    }

    #[test]
    fn the_history_includes_time_not_saved_yet() {
        let folder = TestFolder::new("log-history");
        let path = folder.0.join("focus-log.json");
        let mut log = FocusLog::default();
        log.add(at(10, 0), secs(600), true);
        log.save(&path).unwrap();
        log.add(at(11, 0), secs(30), true);
        let total = DayTotal {
            focus: secs(630),
            sessions: 2,
        };
        assert_eq!(log.history(&path), History::from([(today(), total)]));
    }

    #[test]
    fn parts_of_a_second_are_not_lost_between_saves() {
        let folder = TestFolder::new("log-fractions");
        let path = folder.0.join("focus-log.json");
        let mut log = FocusLog::default();
        for _ in 0..40 {
            log.add(at(10, 0), Duration::from_millis(250), false);
            log.save(&path).unwrap();
        }
        assert_eq!(load(&path).unwrap()[&today()], saved(10, 0));
    }

    #[test]
    fn time_across_midnight_is_shared_between_the_days() {
        let folder = TestFolder::new("log-midnight");
        let path = folder.0.join("focus-log.json");
        let mut log = FocusLog::default();
        log.add(at(0, 10), secs(25 * 60), true);
        log.save(&path).unwrap();
        let days = load(&path).unwrap();
        assert_eq!(days[&today().previous()], saved(15 * 60, 0));
        assert_eq!(days[&today()], saved(10 * 60, 1));
    }

    #[test]
    fn two_copies_of_the_app_do_not_wipe_out_each_other() {
        let folder = TestFolder::new("log-two-copies");
        let path = folder.0.join("focus-log.json");
        let (mut first, mut second) = (FocusLog::default(), FocusLog::default());
        first.add(at(9, 0), secs(100), true);
        second.add(at(9, 0), secs(20), true);
        first.save(&path).unwrap();
        second.save(&path).unwrap();
        first.add(at(9, 5), secs(3), false);
        first.save(&path).unwrap();
        assert_eq!(load(&path).unwrap()[&today()], saved(123, 2));
    }

    #[test]
    fn a_damaged_file_is_kept_and_a_new_one_started() {
        let folder = TestFolder::new("log-damaged");
        let path = folder.0.join("focus-log.json");
        for number in 1..=2 {
            let text = format!("not JSON {number}");
            fs::write(&path, &text).unwrap();
            let mut log = FocusLog::default();
            log.add(at(9, 0), secs(60), false);
            log.save(&path).unwrap();
            assert_eq!(load(&path).unwrap()[&today()], saved(60, 0));
            let kept = folder.0.join(format!("focus-log.damaged-{number}.json"));
            assert_eq!(fs::read_to_string(kept).unwrap(), text);
        }
    }

    #[test]
    fn a_failed_save_keeps_the_time_for_later() {
        let folder = TestFolder::new("log-failed");
        let path = folder.0.join("focus-log.json");
        let mut log = FocusLog::default();
        log.add(at(9, 0), secs(60), true);
        // A folder in the way makes the file impossible to read or replace.
        fs::create_dir(&path).unwrap();
        assert!(log.save(&path).is_err());
        assert!(log.has_news());
        fs::remove_dir(&path).unwrap();
        log.save(&path).unwrap();
        assert_eq!(load(&path).unwrap()[&today()], saved(60, 1));
    }
}
