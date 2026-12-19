//! The user's settings: their defaults, and loading and saving them.
//!
//! They are stored as a small JSON file that can be read and edited by hand.
//! This file doesn't decide where that is; `mac/files.rs` does.
//!
//! To add a setting, add a field to `Settings` and its default below. Files
//! saved by older versions keep working, as missing settings use the default.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::logic::pet::Facing;
use crate::logic::timer::TimerConfig;

/// The longest a phase can be: 24 hours. `timer.rs` has the same limit as a
/// safety net, so change both together.
pub const MAX_MINUTES: u32 = 24 * 60;
/// The most focus sessions before a long break that the settings window
/// offers. The file may say more; that still works.
pub const MAX_SESSIONS: u32 = 12;

/// Everything the user can change.
// `derive` writes the JSON conversion for us. `serde(default)` fills in any
// setting missing from the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub focus_minutes: u32,
    pub short_break_minutes: u32,
    pub long_break_minutes: u32,
    /// How many focus sessions to finish before a long break.
    pub sessions_before_long_break: u32,
    /// Whether the next phase starts by itself or waits for Start.
    pub auto_start: bool,
    /// Whether to play a sound when a phase ends.
    pub sound: bool,
    /// Whether the pet is out while the timer is waiting to start. During
    /// focus sessions and breaks it is always out.
    pub show_pet: bool,
    /// When the pet goes after the apps in `hostile_apps`.
    pub chase_apps: ChaseApps,
    /// The apps the pet closes. Anything not listed is left alone.
    pub hostile_apps: Vec<HostileApp>,
    /// The user's own pet picture: the name of its copy in the app's folder.
    /// `None` means the built-in pet.
    pub pet_picture: Option<String>,
    /// Which way that picture faces, so it can be flipped to face where the
    /// pet walks. The built-in pet faces left.
    pub pet_faces: Facing,
}

/// When the pet chases distracting apps.
// In the file these are written "during_focus" and "always".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChaseApps {
    /// Only while a focus session is running, so breaks are left alone.
    DuringFocus,
    /// Whenever the pet is out, even with the timer stopped.
    Always,
}

/// An app the pet closes when it comes to the front.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostileApp {
    /// Shown in the settings window.
    pub name: String,
    /// The app's unique ID, such as "com.hnc.Discord". Matching on this
    /// rather than the name means a different app with a similar name is
    /// never closed by mistake.
    pub bundle_id: String,
    /// Lets an app be paused without removing it from the list. If left out
    /// of the file, it counts as on.
    #[serde(default = "switched_on")]
    pub enabled: bool,
}

fn switched_on() -> bool {
    true
}

/// Apps the pet never closes, even if someone adds them to the file by
/// hand: closing these would break the desktop or log the user out.
const PROTECTED_APPS: [&str; 9] = [
    "com.apple.finder",
    "com.apple.dock",
    "com.apple.loginwindow",
    "com.apple.systemuiserver",
    "com.apple.controlcenter",
    "com.apple.notificationcenterui",
    "com.apple.WindowManager",
    "com.apple.Spotlight",
    "com.apple.SecurityAgent", // Password prompts.
];

impl Default for Settings {
    /// The classic pomodoro lengths, with the sound and pet on, and the pet
    /// after Discord, Steam and Snapchat during focus sessions.
    fn default() -> Self {
        let app = |name: &str, bundle_id: &str| HostileApp {
            name: name.to_owned(),
            bundle_id: bundle_id.to_owned(),
            enabled: true,
        };
        Self {
            focus_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            sessions_before_long_break: 4,
            auto_start: false,
            sound: true,
            show_pet: true,
            chase_apps: ChaseApps::DuringFocus,
            hostile_apps: vec![
                app("Discord", "com.hnc.Discord"),
                app("Steam", "com.valvesoftware.steam"),
                // The iPhone app, which runs on Macs with Apple chips.
                app("Snapchat", "com.toyopagroup.picaboo"),
            ],
            pet_picture: None,
            pet_faces: Facing::Left,
        }
    }
}

/// Why an app couldn't be added to the hostile list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddAppError {
    /// Part of macOS, such as Finder. See `PROTECTED_APPS`.
    Protected,
    /// It is on the list already.
    AlreadyListed,
}

/// Whether an app must never be closed. The settings window uses this to
/// refuse adding it.
pub fn is_protected(bundle_id: &str) -> bool {
    PROTECTED_APPS
        .iter()
        .any(|protected| protected.eq_ignore_ascii_case(bundle_id))
}

impl Settings {
    /// Whether the pet should close this app: it is listed, switched on, and
    /// not one of the protected apps.
    pub fn is_hostile(&self, bundle_id: &str) -> bool {
        // App IDs are not case-sensitive on macOS.
        !is_protected(bundle_id)
            && self
                .hostile_apps
                .iter()
                .any(|app| app.enabled && app.bundle_id.eq_ignore_ascii_case(bundle_id))
    }

    /// Whether an app is on the hostile list, switched on or not.
    pub fn is_listed(&self, bundle_id: &str) -> bool {
        self.hostile_apps
            .iter()
            .any(|app| app.bundle_id.eq_ignore_ascii_case(bundle_id))
    }

    /// Adds an app to the hostile list, switched on.
    pub fn add_hostile_app(&mut self, name: &str, bundle_id: &str) -> Result<(), AddAppError> {
        if is_protected(bundle_id) {
            return Err(AddAppError::Protected);
        }
        if self.is_listed(bundle_id) {
            return Err(AddAppError::AlreadyListed);
        }
        self.hostile_apps.push(HostileApp {
            name: name.to_owned(),
            bundle_id: bundle_id.to_owned(),
            enabled: true,
        });
        Ok(())
    }

    /// The settings the timer needs, in the form it needs them.
    ///
    /// Someone may have typed 0 or a huge number into the file, so each
    /// value is moved to the nearest sensible one.
    pub fn timer_config(&self) -> TimerConfig {
        let minutes = |m: u32| Duration::from_secs(u64::from(m.clamp(1, MAX_MINUTES)) * 60);
        TimerConfig {
            focus: minutes(self.focus_minutes),
            short_break: minutes(self.short_break_minutes),
            long_break: minutes(self.long_break_minutes),
            sessions_before_long_break: self.sessions_before_long_break.max(1),
            auto_start: self.auto_start,
        }
    }

    /// Loads the settings, creating the file if there isn't one yet.
    ///
    /// Always returns something usable. If the file can't be read, for
    /// example because of a typo, the defaults are used for now and the file
    /// is left alone so the mistake can be fixed.
    pub fn load_or_create(path: &Path) -> Self {
        match Self::load(path) {
            Ok(settings) => settings,
            Err(error) => {
                let defaults = Self::default();
                if error.kind() != ErrorKind::NotFound {
                    eprintln!("Using default settings. Problem with {path:?}: {error}");
                } else if let Err(error) = defaults.save(path) {
                    eprintln!("Could not create {path:?}: {error}");
                }
                defaults
            }
        }
    }

    fn load(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        // `?` turns a JSON mistake into the same error type as a file problem.
        Ok(serde_json::from_str(&text)?)
    }

    /// Writes the settings to the file, creating its folder if needed.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');

        // Write a temporary file first, then swap it in. If the app crashed
        // or the disk filled up half-way, the old settings would be intact.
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
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A temporary folder that deletes itself when the test ends, so tests
    /// never touch your real settings.
    struct TestFolder(PathBuf);

    impl TestFolder {
        /// `name` must be different in each test, as tests run side by side.
        fn new(name: &str) -> Self {
            let unique = format!("sturdy-test-{}-{name}", std::process::id());
            let folder = std::env::temp_dir().join(unique);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn settings_file(&self) -> PathBuf {
            self.0.join("settings.json")
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn minutes(minutes: u64) -> Duration {
        Duration::from_secs(minutes * 60)
    }

    #[test]
    fn default_settings_are_the_classic_pomodoro() {
        let settings = Settings::default();
        assert!(settings.sound);
        assert!(settings.show_pet);
        assert_eq!(settings.chase_apps, ChaseApps::DuringFocus);
        assert_eq!(
            settings.timer_config(),
            TimerConfig {
                focus: minutes(25),
                short_break: minutes(5),
                long_break: minutes(15),
                sessions_before_long_break: 4,
                auto_start: false,
            }
        );
    }

    #[test]
    fn first_launch_creates_the_file_and_its_folder() {
        let folder = TestFolder::new("first-launch");
        let path = folder.0.join("new folder").join("settings.json");
        assert_eq!(Settings::load_or_create(&path), Settings::default());
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
    }

    #[test]
    fn saved_settings_are_the_same_when_loaded() {
        let folder = TestFolder::new("save-and-load");
        let path = folder.settings_file();
        // Every value differs from its default, so none can be missed.
        let settings = Settings {
            focus_minutes: 50,
            short_break_minutes: 10,
            long_break_minutes: 30,
            sessions_before_long_break: 2,
            auto_start: true,
            sound: false,
            show_pet: false,
            chase_apps: ChaseApps::Always,
            hostile_apps: vec![HostileApp {
                name: "Example".to_owned(),
                bundle_id: "com.example.game".to_owned(),
                enabled: false,
            }],
            pet_picture: Some("pet-1.gif".to_owned()),
            pet_faces: Facing::Right,
        };
        // Saving twice checks that an existing file can be replaced.
        Settings::default().save(&path).unwrap();
        settings.save(&path).unwrap();
        let loaded = Settings::load_or_create(&path);
        assert_eq!(loaded, settings);
        // The timer must receive every one of them too.
        assert_eq!(
            loaded.timer_config(),
            TimerConfig {
                focus: minutes(50),
                short_break: minutes(10),
                long_break: minutes(30),
                sessions_before_long_break: 2,
                auto_start: true,
            }
        );

        // No temporary file is left behind.
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn missing_settings_use_defaults_and_unknown_ones_are_ignored() {
        let folder = TestFolder::new("other-versions");
        let path = folder.settings_file();
        fs::write(&path, r#"{ "focus_minutes": 40, "from_the_future": 1 }"#).unwrap();
        assert_eq!(
            Settings::load_or_create(&path),
            Settings {
                focus_minutes: 40,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn a_damaged_file_gives_defaults_and_is_not_overwritten() {
        let folder = TestFolder::new("damaged");
        let path = folder.settings_file();
        // Not JSON, empty, a negative number, and text instead of a number.
        for damaged in [
            "{ focus_minutes: 40",
            "",
            r#"{ "focus_minutes": -5 }"#,
            r#"{ "focus_minutes": "forty" }"#,
        ] {
            fs::write(&path, damaged).unwrap();
            assert_eq!(Settings::load_or_create(&path), Settings::default());
            assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
        }
    }

    #[test]
    fn unreasonable_numbers_are_moved_into_range() {
        let settings = Settings {
            focus_minutes: 0,
            short_break_minutes: u32::MAX,
            sessions_before_long_break: 0,
            ..Settings::default()
        };
        let config = settings.timer_config();
        assert_eq!(config.focus, minutes(1));
        assert_eq!(config.short_break, minutes(24 * 60));
        assert_eq!(config.sessions_before_long_break, 1);
    }

    #[test]
    fn only_listed_apps_that_are_switched_on_are_hostile() {
        let mut settings = Settings::default();
        assert!(settings.is_hostile("com.hnc.Discord"));
        assert!(settings.is_hostile("com.valvesoftware.steam"));
        // Upper and lower case don't matter.
        assert!(settings.is_hostile("COM.HNC.DISCORD"));
        // Browsers and anything else unlisted are left alone, including apps
        // whose ID merely starts the same.
        assert!(!settings.is_hostile("com.apple.Safari"));
        assert!(!settings.is_hostile("com.google.Chrome"));
        assert!(!settings.is_hostile("com.hnc.Discord.helper"));
        assert!(!settings.is_hostile(""));

        settings.hostile_apps[0].enabled = false;
        assert!(!settings.is_hostile("com.hnc.Discord"));
    }

    #[test]
    fn protected_apps_are_never_hostile_even_if_listed() {
        let mut settings = Settings::default();
        for bundle_id in ["com.apple.finder", "com.apple.Finder", "com.apple.dock"] {
            settings.hostile_apps.push(HostileApp {
                name: "Oops".to_owned(),
                bundle_id: bundle_id.to_owned(),
                enabled: true,
            });
            assert!(is_protected(bundle_id));
            assert!(!settings.is_hostile(bundle_id));
        }
    }

    #[test]
    fn hand_written_app_lists_are_understood() {
        let folder = TestFolder::new("hand-written-apps");
        let path = folder.settings_file();
        // `enabled` is left out of the second app, so it counts as on.
        fs::write(
            &path,
            r#"{
                "chase_apps": "always",
                "hostile_apps": [
                    { "name": "Discord", "bundle_id": "com.hnc.Discord", "enabled": false },
                    { "name": "Game", "bundle_id": "com.example.game" }
                ]
            }"#,
        )
        .unwrap();
        let settings = Settings::load_or_create(&path);
        assert_eq!(settings.chase_apps, ChaseApps::Always);
        assert!(!settings.is_hostile("com.hnc.Discord"));
        assert!(settings.is_hostile("com.example.game"));
    }

    #[test]
    fn apps_can_be_added_once_unless_protected() {
        let mut settings = Settings::default();
        assert_eq!(settings.add_hostile_app("Game", "com.example.game"), Ok(()));
        assert!(settings.is_hostile("com.example.game"));
        assert_eq!(
            settings.add_hostile_app("Game again", "COM.EXAMPLE.GAME"),
            Err(AddAppError::AlreadyListed)
        );
        assert_eq!(
            settings.add_hostile_app("Discord", "com.hnc.Discord"),
            Err(AddAppError::AlreadyListed)
        );
        assert_eq!(
            settings.add_hostile_app("Finder", "com.apple.finder"),
            Err(AddAppError::Protected)
        );
        // 3 defaults plus the one game.
        assert_eq!(settings.hostile_apps.len(), 4);
    }
}
