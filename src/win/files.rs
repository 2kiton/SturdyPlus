//! Where the app keeps its files on Windows.
//!
//! The Windows twin of `mac/files.rs`.

use std::path::PathBuf;

/// The app's own folder: `%APPDATA%\Sturdy+`, which is usually
/// `C:\Users\<name>\AppData\Roaming\Sturdy+`.
///
/// AppData is where Windows expects apps to keep their data. It holds the
/// settings and the focus log. Returns `None` in the unlikely case that
/// Windows doesn't say where it is.
///
/// For testing, starting the app with `APPDATA` set to another folder keeps
/// the real settings safe.
pub fn data_folder() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA").filter(|path| !path.is_empty())?;
    Some(PathBuf::from(app_data).join("Sturdy+"))
}

/// The settings file, inside `data_folder`.
pub fn settings_path() -> Option<PathBuf> {
    Some(data_folder()?.join("settings.json"))
}

/// The record of how much the user focused each day, inside `data_folder`.
pub fn focus_log_path() -> Option<PathBuf> {
    Some(data_folder()?.join("focus-log.json"))
}
