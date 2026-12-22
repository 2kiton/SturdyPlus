//! The Windows side of the app: the timer window, the tray icon, and
//! reading the clock and settings.
//!
//! Code here displays things and passes events along. Decisions, such as
//! when a break starts, belong in `logic/`, which the Mac version shares.
//!
//! Each file added to this folder must also be listed here.

mod accessibility;
mod app;
mod clock;
mod draw;
mod files;
mod sound;
mod theme;
mod timer_window;
mod tray;

/// Starts the app and keeps it running until the user quits.
pub fn run() {
    app::run();
}
