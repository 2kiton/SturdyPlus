//! Saves data as JSON files, in a way that can't leave a half-written file.
//!
//! Used for the settings and the focus log. Which folder they are in is
//! decided by `mac/files.rs`.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use serde::Serialize;

/// Writes `value` to the file as JSON, creating its folder if needed.
pub fn save_json(value: &impl Serialize, path: &Path) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');

    // Write a temporary file first, then swap it in. If the app crashed
    // or the disk filled up half-way, the old file would be intact.
    // The process number makes the name unique, so two copies of the app
    // saving at once can't write into the same temporary file.
    let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let mut file = File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    // Wait until the data is really on the disk, not just queued, so that
    // losing power can't leave an empty file after the swap.
    file.sync_all()?;
    fs::rename(&temporary, path)
}

/// A temporary folder that deletes itself when a test ends, so tests never
/// touch your real files.
#[cfg(test)]
pub struct TestFolder(pub std::path::PathBuf);

#[cfg(test)]
impl TestFolder {
    /// `name` must be different in each test, as tests run side by side.
    pub fn new(name: &str) -> Self {
        let unique = format!("sturdy-test-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(unique);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

#[cfg(test)]
impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
