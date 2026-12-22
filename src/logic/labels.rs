//! Wording shown in more than one place.
//!
//! The timer window and the menu bar (or, on Windows, the tray icon) all use
//! these, so they always match. Both the Mac and Windows versions share them.

use crate::logic::timer::{Phase, PomodoroTimer};

/// The name of a phase.
pub fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Focus => "Focus",
        Phase::ShortBreak => "Short break",
        Phase::LongBreak => "Long break",
    }
}

/// What the main button should say, depending on what clicking it would do.
pub fn start_button_text(timer: &PomodoroTimer) -> &'static str {
    if timer.is_running() {
        "Pause"
    } else if timer.is_paused() {
        "Resume"
    } else {
        "Start"
    }
}

/// Progress towards the long break, such as "1 of 4 focus sessions done".
pub fn progress_text(timer: &PomodoroTimer) -> String {
    let (done, goal) = timer.progress();
    format!("{done} of {goal} focus sessions done")
}

/// The button and menu item that let the pet out or put it away.
pub fn pet_button_text(pet_visible: bool) -> &'static str {
    if pet_visible { "Hide Pet" } else { "Show Pet" }
}
