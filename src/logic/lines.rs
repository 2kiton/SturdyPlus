//! Everything the pet says.
//!
//! To add a line, add it to one of the lists below. Keep lines short so the
//! speech bubble stays small, and don't mention what animal the pet is, as
//! users can choose their own picture.

use fastrand::Rng;

use crate::logic::timer::{Phase, PhaseEnded};

/// Said just before charging at a distracting app.
pub const CHASE: &str = "LOCK TF IN!!!";

/// Said after closing a distracting app.
pub const CAUGHT: &str = "U don't need that anyways";

/// Said when held for a moment.
pub const HELD: &str = "Put me down!";

/// What the user is doing, which decides what the pet says when idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// It is time to focus, but the timer isn't running.
    Waiting,
    /// A focus session is running.
    Working,
    /// It is time for a break.
    Resting,
}

impl Mood {
    /// Whether the pet may be put away. It insists on being out while the
    /// user is working or resting.
    pub fn pet_can_hide(self) -> bool {
        self == Mood::Waiting
    }
}

const WAITING: &[&str] = &[
    "Whenever you are ready bro...",
    "Enough doomscrolling, get to studying!",
    "Still waiting on you.",
    "Lowkey getting tired now.",
    "How much longer now... My deltarune.",
    "So, do you come here often?",
];

pub(super) const WORKING: &[&str] = &[
    "Keep up.",
    "Working hard or hardly working, you tell me.",
    "Almost there, kinda.",
    "Wanna hop on? Nah don't even think about it",
    "Don't even blink, shi might turn into a nap",
    "Ain't nobody dming u anyways, maybe.",
];

const RESTING: &[&str] = &[
    "Go lax it, for now...",
    "Stay hydrated, its pretty good for you I'd say",
    "Go enjoy your freedom while it lasts.",
    "You not getting paid overtime here, go lax it.",
    "Cheeky rest no?",
];

/// Picks a random idle line to suit the mood. Never repeats `previous`, the
/// last line said, so the pet doesn't sound stuck.
pub fn idle(mood: Mood, previous: Option<&str>, rng: &mut Rng) -> &'static str {
    let lines = match mood {
        Mood::Waiting => WAITING,
        Mood::Working => WORKING,
        Mood::Resting => RESTING,
    };
    let pick = rng.usize(..lines.len());
    if Some(lines[pick]) == previous {
        // Use the next line in the list, going back to the start if needed.
        lines[(pick + 1) % lines.len()]
    } else {
        lines[pick]
    }
}

/// The announcement when a phase ends.
pub fn phase_end(ended: PhaseEnded) -> &'static str {
    match ended.next {
        Phase::Focus => "Put the dumplings down, lock in now.",
        Phase::ShortBreak => "Time for a break, you deserve it.",
        Phase::LongBreak => "Looonger break. Shi had me tired as well.",
    }
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn idle_lines_suit_the_mood_and_never_repeat() {
        let mut rng = Rng::with_seed(1);
        for (mood, lines) in [
            (Mood::Waiting, WAITING),
            (Mood::Working, WORKING),
            (Mood::Resting, RESTING),
        ] {
            let mut previous = None;
            let mut heard = HashSet::new();
            for _ in 0..200 {
                let line = idle(mood, previous, &mut rng);
                assert!(lines.contains(&line));
                assert_ne!(Some(line), previous);
                previous = Some(line);
                heard.insert(line);
            }
            assert_eq!(heard.len(), lines.len(), "some lines are never said");
        }
    }

    #[test]
    fn the_pet_can_only_hide_while_waiting() {
        assert!(Mood::Waiting.pet_can_hide());
        assert!(!Mood::Working.pet_can_hide());
        assert!(!Mood::Resting.pet_can_hide());
    }

    /// Doesn't check the words themselves, so lines can be reworded freely.
    #[test]
    fn announcements_are_about_the_phase_that_comes_next() {
        let line = |finished, next| phase_end(PhaseEnded { finished, next });
        let focus = line(Phase::ShortBreak, Phase::Focus);
        let short_break = line(Phase::Focus, Phase::ShortBreak);
        let long_break = line(Phase::Focus, Phase::LongBreak);

        // Going back to focus sounds the same after either kind of break.
        assert_eq!(line(Phase::LongBreak, Phase::Focus), focus);
        // Each kind of phase has its own announcement.
        assert_ne!(focus, short_break);
        assert_ne!(focus, long_break);
        assert_ne!(short_break, long_break);
    }
}
