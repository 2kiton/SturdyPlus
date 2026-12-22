//! The Windows side of the app: the timer and Settings windows, the tray
//! icon, the pet, and reading the clock and settings.
//!
//! Code here displays things and passes events along. Decisions, such as
//! when a break starts, belong in `logic/`, which the Mac version shares.
//!
//! Each file added to this folder must also be listed here.

mod accessibility;
mod app;
mod app_icon;
mod app_picker;
mod app_watch;
mod clock;
mod controls;
mod dialogs;
mod draw;
mod files;
mod gif;
mod overlay;
mod page;
mod pet_controller;
mod pet_image;
mod pet_window;
mod screens;
mod scroller;
mod settings_page;
mod settings_window;
mod sound;
mod speech_bubble;
mod stats_window;
mod sweat_window;
mod theme;
mod timer_window;
mod tooltip;
mod tray;

/// Starts the app and keeps it running until the user quits.
pub fn run() {
    app::run();
}
