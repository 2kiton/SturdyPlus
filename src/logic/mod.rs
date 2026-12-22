//! The rules of the app, with no macOS code.
//!
//! Keeping this separate means it can be tested without opening a window,
//! and reused if a Windows version is ever made.
//!
//! Each file added to this folder must also be listed here.

pub mod animation;
pub mod bubble;
pub mod day;
pub mod focus_log;
pub mod labels;
pub mod lines;
pub mod palette;
pub mod pet;
pub mod pet_files;
pub mod settings;
pub mod settings_form;
pub mod stats;
pub mod storage;
pub mod sweat;
pub mod timer;
