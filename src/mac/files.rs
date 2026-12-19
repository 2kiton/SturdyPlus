//! Where the app keeps its files on a Mac.

use std::path::PathBuf;

/// The app's own folder: `~/Library/Application Support/Sturdy+`
///
/// Application Support is where macOS expects apps to keep their data. It
/// holds the settings, the focus log and the user's pet picture. Returns `None` in the
/// unlikely case that the user has no home folder.
pub fn data_folder() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    Some(home.join("Library/Application Support/Sturdy+"))
}

/// The settings file, inside `data_folder`.
pub fn settings_path() -> Option<PathBuf> {
    Some(data_folder()?.join("settings.json"))
}

/// The record of how much the user focused each day, inside `data_folder`.
pub fn focus_log_path() -> Option<PathBuf> {
    Some(data_folder()?.join("focus-log.json"))
}
