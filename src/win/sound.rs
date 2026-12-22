//! Plays a sound when a phase ends.
//!
//! The Windows twin of `mac/sound.rs`.

use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::core::w;

use crate::logic::timer::{Phase, PhaseEnded};

/// Plays a different sound for "time for a break" and "back to work", so you
/// can tell them apart without looking.
///
/// These are the user's own Windows sounds, chosen by name: whatever they
/// picked for reminders and notifications in Sound settings.
pub fn play_phase_end(ended: PhaseEnded) {
    let name = match ended.finished {
        Phase::Focus => w!("Notification.Reminder"),
        Phase::ShortBreak | Phase::LongBreak => w!("Notification.Default"),
    };
    // ASYNC: play in the background instead of waiting for it to end.
    // NODEFAULT: if the user turned the sound off, stay silent rather than
    // playing Windows' standard beep.
    // SAFETY: the name is a valid text constant.
    unsafe {
        let _ = PlaySoundW(name, None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
    }
}
