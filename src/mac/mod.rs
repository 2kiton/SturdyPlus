//! The macOS side of the app: windows, the menu bar, the pet on screen,
//! and noticing which app is in front.
//!
//! Code here displays things and passes events along. Decisions, such as
//! when a break starts, belong in `logic/`.
//!
//! Each file added to this folder must also be listed here.

pub mod app;
mod app_picker;
mod app_watch;
mod cards;
mod clock;
mod day_bar;
mod files;
mod labels;
mod main_menu;
mod menu_bar;
mod overlay;
mod page;
mod pet_controller;
mod pet_image;
mod pet_panel;
mod picture_well;
mod screens;
mod settings_window;
mod sound;
mod speech_bubble;
mod stats_window;
mod sweat_panel;
mod theme;
mod ticker;
mod timer_window;
mod widgets;
