//! Reads the current time on Windows: `now` for `logic/timer.rs`, and
//! `local_time` for the date on the user's calendar.
//!
//! The Windows twin of `mac/clock.rs`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::System::WindowsProgramming::QueryInterruptTime;

use crate::logic::day::{Day, LocalTime};

/// Windows dates count steps of 100 nanoseconds from 1 January 1601. This
/// many steps had passed by 1 January 1970, where Rust's clock starts.
const STEPS_BEFORE_1970: u64 = 116_444_736_000_000_000;

/// Time since a fixed starting point. Never goes backwards, and isn't
/// affected by the user changing the date or time.
///
/// Unlike some of Windows' clocks, this one keeps counting while the PC is
/// asleep, so a 25 minute session can't silently grow when the lid is shut.
pub fn now() -> Duration {
    // SAFETY: takes no arguments and can't fail.
    let steps = unsafe { QueryInterruptTime() };
    // It counts in steps of 100 nanoseconds.
    Duration::from_nanos(steps.saturating_mul(100))
}

/// The date and time of day at `moment`, in the PC's time zone.
///
/// `moment` is on the same clock as `now`, and not in the future.
pub fn local_time(moment: Duration) -> LocalTime {
    // `now` counts from an arbitrary point, so work out how long ago the
    // moment was, then ask the ordinary clock what time it was then.
    let ago = now().saturating_sub(moment);
    let since_1970 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .saturating_sub(ago);

    let steps = (since_1970.as_nanos() / 100) as u64 + STEPS_BEFORE_1970;
    let file_time = FILETIME {
        dwLowDateTime: steps as u32,
        dwHighDateTime: (steps >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: each pointer is to a valid value that lives during the call.
    // `None` means the PC's own time zone, with its summer time rules for
    // that date.
    let converted = unsafe {
        FileTimeToSystemTime(&file_time, &mut utc)
            .and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut local))
    };
    if converted.is_err() {
        // Shouldn't happen. The time in London is better than nothing.
        local = utc;
    }

    let whole_seconds =
        u64::from(local.wHour) * 3600 + u64::from(local.wMinute) * 60 + u64::from(local.wSecond);
    LocalTime {
        day: Day::from_date(
            i64::from(local.wYear),
            i64::from(local.wMonth),
            i64::from(local.wDay),
        ),
        since_midnight: Duration::new(whole_seconds, since_1970.subsec_nanos()),
    }
}
