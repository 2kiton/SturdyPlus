//! The pomodoro timer: which phase we are in and how much time is left.
//!
//! Used by the timer window and the menu bar. This file never looks at the
//! clock itself. Every function that needs the time is given `now`, which
//! means tests can pretend 25 minutes have passed instead of waiting.
//!
//! `now` is the time since some fixed starting point. It must never go
//! backwards, and it must keep counting while the Mac is asleep. (Rust's own
//! `Instant` stops during sleep on macOS, so the `mac/` side must not use it.)

use std::time::Duration;

// The shortest and longest phase the timer accepts. `settings.rs` already keeps
// the user's choices sensible; this is a safety net in case it ever doesn't.

/// A length of 0 would end phases instantly.
const MIN_PHASE_LENGTH: Duration = Duration::from_secs(1);

/// 24 hours. An absurdly long phase would overflow the time sums and crash.
const MAX_PHASE_LENGTH: Duration = Duration::from_secs(24 * 60 * 60);

/// The three kinds of time block in a pomodoro cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

/// The parts of the timer the user can change. These come from the saved
/// settings, and the defaults are in `settings.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimerConfig {
    pub focus: Duration,
    pub short_break: Duration,
    pub long_break: Duration,
    /// How many focus sessions to finish before a long break.
    pub sessions_before_long_break: u32,
    /// Whether the next phase starts by itself or waits for Start.
    pub auto_start: bool,
}

impl TimerConfig {
    /// The full length of a phase, kept within the allowed range.
    fn length_of(&self, phase: Phase) -> Duration {
        let length = match phase {
            Phase::Focus => self.focus,
            Phase::ShortBreak => self.short_break,
            Phase::LongBreak => self.long_break,
        };
        length.clamp(MIN_PHASE_LENGTH, MAX_PHASE_LENGTH)
    }
}

/// Whether the countdown is moving. Each state stores only what it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// At full length, waiting for Start.
    Ready,
    /// Counting down. Storing the end time, rather than subtracting a second
    /// at a time, keeps the timer exact even if updates arrive late.
    Running { ends_at: Duration },
    /// Stopped part-way, remembering how much time was left.
    Paused { remaining: Duration },
}

/// Returned by `tick` when a phase runs out, so the app can play a sound
/// and the pet can announce it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseEnded {
    pub finished: Phase,
    pub next: Phase,
}

/// A stretch of time spent focusing, for the user's stats. Breaks, pauses and
/// waiting for Start are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusSpan {
    /// When it ended, on the same clock as `now`.
    pub ended_at: Duration,
    pub length: Duration,
    /// Whether it completed a focus session.
    pub finished: bool,
}

/// The timer itself.
#[derive(Debug)]
pub struct PomodoroTimer {
    config: TimerConfig,
    phase: Phase,
    state: State,
    /// Focus sessions finished since the last long break.
    completed_focus: u32,
    /// How long the current phase was when it started. Kept separately from
    /// `config` because new settings don't change a phase under way.
    started_length: Duration,
    /// While running: the moment up to which focus time has been counted.
    counted_to: Duration,
    /// Focus time counted but not yet collected with `take_focus`.
    focus: Vec<FocusSpan>,
}

impl PomodoroTimer {
    /// Creates a timer at the start of a focus session, waiting for Start.
    pub fn new(config: TimerConfig) -> Self {
        Self {
            config,
            phase: Phase::Focus,
            state: State::Ready,
            completed_focus: 0,
            started_length: Duration::ZERO,
            counted_to: Duration::ZERO,
            focus: Vec::new(),
        }
    }

    // ----- Reading the timer -----

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.state, State::Paused { .. })
    }

    /// Whether a focus session is next and hasn't been started. This is the
    /// only time the pet may be put away: not once the session is running or
    /// paused, and not during a break, even before the break is started.
    pub fn pet_can_hide(&self) -> bool {
        self.phase == Phase::Focus && self.state == State::Ready
    }

    /// Focus sessions finished in this cycle, and how many are needed for a
    /// long break. For example, (1, 4) is shown as "1 of 4".
    pub fn progress(&self) -> (u32, u32) {
        let goal = self.config.sessions_before_long_break.max(1);
        // Lowering the setting part-way must not show something like "3 of 2".
        (self.completed_focus.min(goal), goal)
    }

    /// Time left in the current phase. Stops at zero, never negative.
    pub fn remaining(&self, now: Duration) -> Duration {
        match self.state {
            State::Ready => self.config.length_of(self.phase),
            State::Running { ends_at } => ends_at.saturating_sub(now),
            State::Paused { remaining } => remaining,
        }
    }

    /// How much of the current phase has passed, from 0.0 (not started) to
    /// 1.0 (time is up). Used for the progress bar.
    pub fn fraction_done(&self, now: Duration) -> f64 {
        if self.state == State::Ready || self.started_length.is_zero() {
            return 0.0;
        }
        let left = self.remaining(now).as_secs_f64() / self.started_length.as_secs_f64();
        (1.0 - left).clamp(0.0, 1.0)
    }

    // ----- Buttons -----

    /// Starts the phase, or resumes it if paused. Does nothing if running.
    pub fn start(&mut self, now: Duration) {
        if self.state == State::Ready {
            self.started_length = self.config.length_of(self.phase);
        }
        if !self.is_running() {
            self.counted_to = now;
            self.state = State::Running {
                ends_at: now + self.remaining(now),
            };
        }
    }

    /// Pauses the countdown. Does nothing unless it is running.
    ///
    /// Call `tick` first when handling a click. Otherwise, with auto-start
    /// on, a click just after time runs out would not pause the next phase.
    pub fn pause(&mut self, now: Duration) {
        self.count_focus(now, false);
        let remaining = self.remaining(now);
        // If time has already run out, leave it for `tick` to finish.
        if self.is_running() && !remaining.is_zero() {
            self.state = State::Paused { remaining };
        }
    }

    /// Puts the current phase back to its full length and stops it.
    /// Finished focus sessions still count towards the long break.
    /// The time spent on it so far still counts in the stats.
    pub fn reset(&mut self, now: Duration) {
        self.count_focus(now, false);
        self.state = State::Ready;
    }

    /// Jumps to the next phase. A skipped focus session does not count
    /// towards the long break.
    pub fn skip(&mut self, now: Duration) {
        // If time ran out just before the click, the session was really
        // finished, so it still counts.
        let ran_out = self.remaining(now).is_zero();
        self.advance(now, ran_out);
    }

    // ----- Called by the app -----

    /// Checks whether the phase has run out, and moves on if it has.
    ///
    /// Call this regularly while the timer is running. It ends at most one
    /// phase per call, so waking from a long sleep never skips several.
    pub fn tick(&mut self, now: Duration) -> Option<PhaseEnded> {
        if !self.is_running() || !self.remaining(now).is_zero() {
            self.count_focus(now, false);
            return None;
        }
        let finished = self.phase;
        self.advance(now, true);
        Some(PhaseEnded {
            finished,
            next: self.phase,
        })
    }

    /// Hands over the focus time counted since the last call. `tick` and the
    /// buttons do the counting, so call this after any of them.
    pub fn take_focus(&mut self) -> Vec<FocusSpan> {
        std::mem::take(&mut self.focus)
    }

    /// Counts the focus time since it was last counted, if any.
    ///
    /// `finished` is true if the session is now complete.
    fn count_focus(&mut self, now: Duration, finished: bool) {
        let State::Running { ends_at } = self.state else {
            return;
        };
        if self.phase != Phase::Focus {
            return;
        }
        // The session stops at its end, even if the Mac slept for hours after.
        let ended_at = now.min(ends_at);
        let length = ended_at.saturating_sub(self.counted_to);
        self.counted_to = ended_at;
        if finished || !length.is_zero() {
            self.focus.push(FocusSpan {
                ended_at,
                length,
                finished,
            });
        }
    }

    /// Applies new settings. A phase already under way keeps its old length;
    /// one that hasn't started uses the new length straight away.
    pub fn set_config(&mut self, config: TimerConfig) {
        self.config = config;
    }

    /// Moves to the next phase. `completed` is false if it was skipped.
    fn advance(&mut self, now: Duration, completed: bool) {
        self.count_focus(now, completed);
        let was_running = self.is_running();

        self.phase = match self.phase {
            Phase::Focus => {
                if completed {
                    self.completed_focus += 1;
                }
                if completed && self.completed_focus >= self.config.sessions_before_long_break {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            Phase::ShortBreak => Phase::Focus,
            Phase::LongBreak => {
                // The cycle is over, so start counting again.
                self.completed_focus = 0;
                Phase::Focus
            }
        };

        self.state = State::Ready;
        // Skipping while stopped should not suddenly start the countdown.
        if self.config.auto_start && was_running {
            self.start(now);
        }
    }
}

/// Turns a duration into countdown text, such as "24:59".
///
/// Part-seconds round up, so a new timer shows "25:00" for its first second
/// and "00:00" only appears once time has really run out.
pub fn format_countdown(remaining: Duration) -> String {
    let mut seconds = remaining.as_secs();
    if remaining.subsec_nanos() > 0 {
        seconds += 1;
    }
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    /// Shorthand for a number of seconds.
    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// Short, easy-to-follow lengths: 100 s focus, 10 s break, 30 s long
    /// break after every 2 focus sessions.
    fn test_config() -> TimerConfig {
        TimerConfig {
            focus: secs(100),
            short_break: secs(10),
            long_break: secs(30),
            sessions_before_long_break: 2,
            auto_start: false,
        }
    }

    fn auto_start_config() -> TimerConfig {
        TimerConfig {
            auto_start: true,
            ..test_config()
        }
    }

    /// Starts the current phase and lets it run out. Returns the next phase.
    fn finish_phase(timer: &mut PomodoroTimer, now: &mut Duration) -> Phase {
        timer.start(*now);
        *now += timer.remaining(*now);
        timer.tick(*now).expect("the phase should have ended").next
    }

    #[test]
    fn begins_with_a_full_focus_session_waiting_for_start() {
        let timer = PomodoroTimer::new(test_config());
        assert_eq!(timer.phase(), Phase::Focus);
        assert!(!timer.is_running());
        assert_eq!(timer.remaining(secs(999)), secs(100));
    }

    #[test]
    fn counts_down_and_ends_exactly_on_time() {
        let mut timer = PomodoroTimer::new(test_config());
        timer.start(secs(5));
        assert_eq!(timer.remaining(secs(45)), secs(60));
        assert_eq!(timer.tick(secs(104)), None);
        assert_eq!(
            timer.tick(secs(105)),
            Some(PhaseEnded {
                finished: Phase::Focus,
                next: Phase::ShortBreak,
            })
        );
        // The break waits for Start, and the end is only reported once.
        assert!(!timer.is_running());
        assert_eq!(timer.tick(secs(106)), None);
    }

    #[test]
    fn long_break_comes_after_enough_focus_sessions_then_the_cycle_repeats() {
        let mut timer = PomodoroTimer::new(test_config());
        let mut now = secs(0);
        for _ in 0..2 {
            assert_eq!(finish_phase(&mut timer, &mut now), Phase::ShortBreak);
            assert_eq!(finish_phase(&mut timer, &mut now), Phase::Focus);
            assert_eq!(finish_phase(&mut timer, &mut now), Phase::LongBreak);
            assert_eq!(finish_phase(&mut timer, &mut now), Phase::Focus);
        }
    }

    #[test]
    fn pausing_freezes_the_time_until_resumed() {
        let mut timer = PomodoroTimer::new(test_config());
        timer.start(secs(0));
        timer.pause(secs(40));
        assert_eq!(timer.remaining(secs(5000)), secs(60));
        assert_eq!(timer.tick(secs(5000)), None);

        timer.start(secs(5000));
        assert_eq!(timer.remaining(secs(5010)), secs(50));
    }

    #[test]
    fn pressing_start_twice_does_not_restart_the_countdown() {
        let mut timer = PomodoroTimer::new(test_config());
        timer.start(secs(0));
        timer.start(secs(40));
        assert_eq!(timer.remaining(secs(40)), secs(60));
    }

    #[test]
    fn pausing_after_time_ran_out_still_ends_the_phase() {
        let mut timer = PomodoroTimer::new(test_config());
        timer.start(secs(0));
        timer.pause(secs(101));
        assert!(timer.tick(secs(101)).is_some());
    }

    #[test]
    fn reset_refills_the_phase_but_keeps_finished_sessions() {
        let mut timer = PomodoroTimer::new(test_config());
        let mut now = secs(0);
        finish_phase(&mut timer, &mut now); // First focus session.
        finish_phase(&mut timer, &mut now); // Short break.

        timer.start(now);
        timer.reset(now);
        assert!(!timer.is_running());
        assert_eq!(timer.remaining(now), secs(100));
        // The earlier session still counts, so this one earns a long break.
        assert_eq!(finish_phase(&mut timer, &mut now), Phase::LongBreak);
    }

    #[test]
    fn skipped_focus_does_not_count_towards_the_long_break() {
        let mut timer = PomodoroTimer::new(test_config());
        let mut now = secs(0);
        finish_phase(&mut timer, &mut now); // One finished session.
        timer.skip(now); // Skip the break.
        assert_eq!(timer.phase(), Phase::Focus);
        timer.skip(now); // Skip the second focus session.
        assert_eq!(timer.phase(), Phase::ShortBreak);

        timer.skip(now);
        assert_eq!(finish_phase(&mut timer, &mut now), Phase::LongBreak);
    }

    #[test]
    fn skipping_just_after_time_ran_out_counts_as_finished() {
        let config = TimerConfig {
            sessions_before_long_break: 1,
            ..test_config()
        };
        let mut timer = PomodoroTimer::new(config);
        timer.start(secs(0));
        timer.skip(secs(100));
        assert_eq!(timer.phase(), Phase::LongBreak);
    }

    #[test]
    fn auto_start_runs_the_next_phase_at_its_full_length() {
        let mut timer = PomodoroTimer::new(auto_start_config());
        timer.start(secs(0));
        timer.tick(secs(100));
        assert!(timer.is_running());
        assert_eq!(timer.remaining(secs(100)), secs(10));
    }

    #[test]
    fn waking_from_a_long_sleep_ends_only_one_phase() {
        let mut timer = PomodoroTimer::new(auto_start_config());
        timer.start(secs(0));
        // Eight hours later, the break starts from now, not from the past.
        let now = secs(8 * 60 * 60);
        assert!(timer.tick(now).is_some());
        assert_eq!(timer.phase(), Phase::ShortBreak);
        assert_eq!(timer.remaining(now), secs(10));
        assert_eq!(timer.tick(now), None);
    }

    #[test]
    fn auto_start_only_applies_to_a_skip_while_running() {
        let mut timer = PomodoroTimer::new(auto_start_config());
        timer.skip(secs(0));
        assert!(!timer.is_running());
        timer.start(secs(0));
        timer.skip(secs(1));
        assert!(timer.is_running());
    }

    #[test]
    fn new_settings_do_not_change_a_phase_already_under_way() {
        let mut timer = PomodoroTimer::new(test_config());
        let longer = TimerConfig {
            focus: secs(200),
            ..test_config()
        };
        timer.start(secs(0));
        timer.set_config(longer);
        assert_eq!(timer.remaining(secs(0)), secs(100));
        timer.reset(secs(0));
        assert_eq!(timer.remaining(secs(0)), secs(200));
    }

    #[test]
    fn a_zero_length_setting_is_raised_to_one_second() {
        let config = TimerConfig {
            focus: secs(0),
            ..test_config()
        };
        assert_eq!(PomodoroTimer::new(config).remaining(secs(0)), secs(1));
    }

    #[test]
    fn a_huge_length_setting_is_capped_instead_of_crashing() {
        let config = TimerConfig {
            focus: Duration::MAX,
            ..test_config()
        };
        let mut timer = PomodoroTimer::new(config);
        timer.start(secs(1));
        assert_eq!(timer.remaining(secs(1)), secs(24 * 60 * 60));
    }

    #[test]
    fn long_break_uses_its_own_length() {
        let config = TimerConfig {
            sessions_before_long_break: 1,
            ..test_config()
        };
        let mut timer = PomodoroTimer::new(config);
        let mut now = secs(0);
        assert_eq!(finish_phase(&mut timer, &mut now), Phase::LongBreak);
        assert_eq!(timer.remaining(now), secs(30));
    }

    #[test]
    fn a_skipped_focus_session_adds_nothing_to_the_count() {
        let mut timer = PomodoroTimer::new(test_config());
        let mut now = secs(0);
        timer.skip(now); // Skip focus.
        timer.skip(now); // Skip the break.
        // Only one session is really finished here, and a long break needs two.
        assert_eq!(finish_phase(&mut timer, &mut now), Phase::ShortBreak);
    }

    #[test]
    fn progress_counts_up_to_the_long_break_then_starts_again() {
        let mut timer = PomodoroTimer::new(test_config());
        let mut now = secs(0);
        assert_eq!(timer.progress(), (0, 2));
        finish_phase(&mut timer, &mut now); // First focus session.
        assert_eq!(timer.progress(), (1, 2));
        finish_phase(&mut timer, &mut now); // Short break.
        finish_phase(&mut timer, &mut now); // Second focus session.
        assert_eq!(timer.progress(), (2, 2));

        // Lowering the setting to 1 must not show "2 of 1".
        timer.set_config(TimerConfig {
            sessions_before_long_break: 1,
            ..test_config()
        });
        assert_eq!(timer.progress(), (1, 1));

        finish_phase(&mut timer, &mut now); // Long break.
        assert_eq!(timer.progress(), (0, 1));
    }

    #[test]
    fn skipping_while_paused_gives_the_next_phase_its_full_length() {
        let mut timer = PomodoroTimer::new(test_config());
        timer.start(secs(0));
        timer.pause(secs(40));
        timer.skip(secs(40));
        assert_eq!(timer.remaining(secs(40)), secs(10));
    }

    #[test]
    fn reset_works_on_a_paused_break_and_stays_in_the_break() {
        let mut timer = PomodoroTimer::new(test_config());
        let mut now = secs(0);
        finish_phase(&mut timer, &mut now);
        timer.start(now);
        timer.pause(now + secs(4));
        timer.reset(now + secs(4));
        assert_eq!(timer.phase(), Phase::ShortBreak);
        assert_eq!(timer.remaining(now), secs(10));
    }

    #[test]
    fn lowering_the_session_count_part_way_still_gives_a_long_break() {
        let config = TimerConfig {
            sessions_before_long_break: 4,
            ..test_config()
        };
        let mut timer = PomodoroTimer::new(config);
        let mut now = secs(0);
        for _ in 0..4 {
            finish_phase(&mut timer, &mut now); // Focus, break, focus, break.
        }
        timer.set_config(TimerConfig {
            sessions_before_long_break: 1,
            ..test_config()
        });
        assert_eq!(finish_phase(&mut timer, &mut now), Phase::LongBreak);
    }

    #[test]
    fn countdown_text_rounds_up_and_pads_with_zeros() {
        assert_eq!(format_countdown(secs(25 * 60)), "25:00");
        assert_eq!(format_countdown(Duration::from_millis(1_499_200)), "25:00");
        assert_eq!(format_countdown(secs(65)), "01:05");
        assert_eq!(format_countdown(Duration::from_millis(1)), "00:01");
        assert_eq!(format_countdown(secs(0)), "00:00");
        assert_eq!(format_countdown(secs(120 * 60)), "120:00");
    }

    #[test]
    fn fraction_done_follows_the_phase_it_started_with() {
        let mut timer = PomodoroTimer::new(test_config());
        assert_eq!(timer.fraction_done(secs(0)), 0.0);
        timer.start(secs(0));
        assert_eq!(timer.fraction_done(secs(25)), 0.25);
        // New settings don't change a phase under way, so neither does the bar.
        timer.set_config(TimerConfig {
            focus: secs(400),
            ..test_config()
        });
        assert_eq!(timer.fraction_done(secs(50)), 0.5);
        timer.pause(secs(50));
        assert_eq!(timer.fraction_done(secs(90)), 0.5);
        // Time up shows a full bar, never more.
        timer.start(secs(90));
        assert_eq!(timer.fraction_done(secs(500)), 1.0);
        timer.reset(secs(500));
        assert_eq!(timer.fraction_done(secs(500)), 0.0);
    }

    #[test]
    fn the_pet_can_only_hide_before_a_focus_session_starts() {
        let mut timer = PomodoroTimer::new(test_config());
        assert!(timer.pet_can_hide());
        timer.start(secs(0));
        assert!(!timer.pet_can_hide());
        timer.pause(secs(10));
        assert!(!timer.pet_can_hide());
        timer.reset(secs(10)); // Back to waiting for Start.
        assert!(timer.pet_can_hide());

        // Not during a break, whether waiting, running or paused.
        let mut now = secs(20);
        assert_eq!(finish_phase(&mut timer, &mut now), Phase::ShortBreak);
        assert!(!timer.pet_can_hide());
        timer.start(now);
        assert!(!timer.pet_can_hide());
        timer.pause(now + secs(5));
        assert!(!timer.pet_can_hide());
        // Until the next focus session is waiting.
        assert_eq!(finish_phase(&mut timer, &mut now), Phase::Focus);
        assert!(timer.pet_can_hide());
    }

    /// The total focus time collected, and how many sessions it finished.
    fn take_total(timer: &mut PomodoroTimer) -> (Duration, usize) {
        let spans = timer.take_focus();
        let finished = spans.iter().filter(|span| span.finished).count();
        (spans.iter().map(|span| span.length).sum(), finished)
    }

    #[test]
    fn counts_a_whole_session_once_however_often_it_updates() {
        for updates_per_second in [1, 4, 60] {
            let mut timer = PomodoroTimer::new(test_config());
            let mut total = (secs(0), 0);
            timer.start(secs(0));
            for update in 0..=110 * updates_per_second {
                timer.tick(Duration::from_secs_f64(
                    f64::from(update) / f64::from(updates_per_second),
                ));
                let (length, finished) = take_total(&mut timer);
                total = (total.0 + length, total.1 + finished);
            }
            assert_eq!(total, (secs(100), 1));
        }
    }

    #[test]
    fn counts_focus_before_a_pause_skip_or_reset_but_not_the_waiting() {
        let mut timer = PomodoroTimer::new(test_config());
        timer.tick(secs(50)); // Waiting for Start.
        assert_eq!(take_total(&mut timer), (secs(0), 0));

        timer.start(secs(100));
        timer.pause(secs(130));
        timer.tick(secs(500));
        assert_eq!(take_total(&mut timer), (secs(30), 0));

        timer.start(secs(600));
        timer.reset(secs(605));
        assert_eq!(take_total(&mut timer), (secs(5), 0));

        timer.start(secs(700));
        timer.skip(secs(720));
        assert_eq!(take_total(&mut timer), (secs(20), 0));
    }

    #[test]
    fn does_not_count_breaks() {
        let mut timer = PomodoroTimer::new(test_config());
        let mut now = secs(0);
        finish_phase(&mut timer, &mut now);
        assert_eq!(take_total(&mut timer), (secs(100), 1));
        finish_phase(&mut timer, &mut now);
        assert_eq!(take_total(&mut timer), (secs(0), 0));
    }

    #[test]
    fn sleeping_past_the_end_only_counts_up_to_the_end() {
        let mut timer = PomodoroTimer::new(auto_start_config());
        timer.start(secs(0));
        timer.tick(secs(40));
        timer.tick(secs(9000));
        let spans = timer.take_focus();
        assert_eq!(
            spans[1],
            FocusSpan {
                ended_at: secs(100),
                length: secs(60),
                finished: true,
            }
        );
        assert_eq!(spans.len(), 2);
    }

    #[test]
    fn skipping_just_after_time_ran_out_records_a_finished_session() {
        let mut timer = PomodoroTimer::new(test_config());
        timer.start(secs(0));
        timer.skip(secs(101));
        assert_eq!(take_total(&mut timer), (secs(100), 1));
    }
}
