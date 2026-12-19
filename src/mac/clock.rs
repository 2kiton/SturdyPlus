//! Reads the current time: `now` for `logic/timer.rs`, and `local_time` for
//! the date on the user's calendar.
//!
//! For `now`, Rust's built-in `Instant` stops while a Mac is asleep, so a 25 minute
//! session would silently grow if the lid was closed. This clock keeps going.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::logic::day::{Day, LocalTime};

/// Time since a fixed starting point. Never goes backwards, and isn't
/// affected by the user changing the date or time.
pub fn now() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid place for macOS to write the answer.
    let result = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut time) };
    // This clock exists on every supported macOS version, so it can't fail.
    assert_eq!(result, 0, "macOS could not read the clock");
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// The date and time of day at `moment`, in the Mac's time zone.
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

    let seconds = since_1970.as_secs() as libc::time_t;
    // SAFETY: all zeroes is a valid `tm`, and both pointers are valid.
    let time = unsafe {
        let mut time: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut time);
        time
    };
    let whole_seconds = time.tm_hour * 3600 + time.tm_min * 60 + time.tm_sec;
    LocalTime {
        // C counts years from 1900 and months from 0.
        day: Day::from_date(
            i64::from(time.tm_year) + 1900,
            i64::from(time.tm_mon) + 1,
            i64::from(time.tm_mday),
        ),
        since_midnight: Duration::new(whole_seconds as u64, since_1970.subsec_nanos()),
    }
}
