//! Timing for animated pet pictures (GIFs), shared by the Mac and Windows:
//! how long each frame is shown, and which frame is due at a given moment.
//! `mac/pet_image.rs` and `win/pet_image.rs` use it.

/// GIF frames shorter than this are shown for `DEFAULT_FRAME_TIME` instead,
/// as web browsers do. Some GIFs say 0 seconds and expect this.
const SHORTEST_FRAME_TIME: f64 = 0.02;
const DEFAULT_FRAME_TIME: f64 = 0.1;

/// How long a frame is shown, given how long its file says (`None` if it
/// doesn't say), in seconds.
pub fn frame_time(stated: Option<f64>) -> f64 {
    match stated {
        Some(time) if time >= SHORTEST_FRAME_TIME => time,
        _ => DEFAULT_FRAME_TIME, // Also catches "not a number".
    }
}

/// How often to check for the next frame: as often as the shortest frame
/// changes, in seconds.
pub fn check_interval(times: &[f64]) -> f64 {
    times.iter().copied().fold(f64::MAX, f64::min)
}

/// Which frame is due `seconds` after an animation started, given how long
/// each frame is shown. The animation repeats forever.
pub fn frame_at(times: &[f64], seconds: f64) -> usize {
    let total: f64 = times.iter().sum();
    // Also catches "not a number", from a damaged file.
    if total.is_nan() || total <= 0.0 {
        return 0;
    }
    let mut left = seconds.rem_euclid(total);
    for (frame, time) in times.iter().enumerate() {
        if left < *time {
            return frame;
        }
        left -= time;
    }
    times.len() - 1 // Only reached through rounding errors.
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_their_own_lengths_and_repeat() {
        let times = [0.1, 0.5, 0.2];
        assert_eq!(frame_at(&times, 0.0), 0);
        assert_eq!(frame_at(&times, 0.09), 0);
        assert_eq!(frame_at(&times, 0.1), 1);
        assert_eq!(frame_at(&times, 0.59), 1);
        assert_eq!(frame_at(&times, 0.65), 2);
        // 0.8 seconds in total, so it starts again.
        assert_eq!(frame_at(&times, 0.85), 0);
        assert_eq!(frame_at(&times, 80.15), 1);
    }

    #[test]
    fn frames_never_go_out_of_range() {
        assert_eq!(frame_at(&[], 3.0), 0);
        assert_eq!(frame_at(&[0.0, 0.0], 3.0), 0);
        for step in 0..1000 {
            assert!(frame_at(&[0.07, 0.03], f64::from(step) * 0.013) < 2);
        }
    }

    #[test]
    fn frames_too_short_to_see_get_the_usual_time() {
        assert_eq!(frame_time(Some(0.5)), 0.5);
        assert_eq!(frame_time(Some(0.02)), 0.02);
        assert_eq!(frame_time(Some(0.01)), DEFAULT_FRAME_TIME);
        assert_eq!(frame_time(Some(0.0)), DEFAULT_FRAME_TIME);
        assert_eq!(frame_time(Some(f64::NAN)), DEFAULT_FRAME_TIME);
        assert_eq!(frame_time(None), DEFAULT_FRAME_TIME);
    }

    #[test]
    fn checks_come_as_often_as_the_shortest_frame() {
        assert_eq!(check_interval(&[0.1, 0.05, 0.3]), 0.05);
    }
}
