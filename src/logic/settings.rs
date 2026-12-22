//! The user's settings: their defaults, and loading and saving them.
//!
//! They are stored as a small JSON file that can be read and edited by hand.
//! This file doesn't decide where that is; `mac/files.rs` and `win/files.rs`
//! do.
//!
//! Apps are named differently on each system, so the list of apps to close
//! starts differently on the Mac and on Windows, and each has its own list of
//! apps that are never closed.
//!
//! To add a setting, add a field to `Settings` and its default below. Files
//! saved by older versions keep working, as missing settings use the default.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::logic::pet::Facing;
use crate::logic::storage;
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
    /// How the system knows the app. Matching on this rather than the name
    /// shown means a different app with a similar name is never closed by
    /// mistake.
    ///
    /// On the Mac, the app's unique ID, such as "com.hnc.Discord". Windows
    /// has no such ID, so there it is the program's file name, such as
    /// "Discord.exe", written "program" in the file. (Not its folder, which
    /// changes when Discord updates.)
    #[cfg_attr(windows, serde(rename = "program"))]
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
#[cfg(not(windows))]
const PROTECTED_APPS: &[&str] = &[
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

/// The same on Windows, by program name.
#[cfg(windows)]
const PROTECTED_APPS: &[&str] = &[
    "explorer.exe", // The desktop, taskbar and File Explorer.
    "dwm.exe",      // Draws every window.
    "winlogon.exe",
    "logonui.exe",            // The sign-in screen.
    "lockapp.exe",            // The lock screen.
    "consent.exe",            // "Do you want to allow this app to make changes?"
    "credentialuibroker.exe", // Password prompts.
    "csrss.exe",
    "taskmgr.exe", // Task Manager, the user's way out.
    "sihost.exe",
    "applicationframehost.exe", // The frame around every Store app.
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe", // Search and Start on Windows 10.
    "searchui.exe",
    "shellhost.exe",     // Quick Settings and notifications.
    "ctfmon.exe",        // Typing in other languages.
    "textinputhost.exe", // The touch keyboard and emoji panel.
    // Sturdy+ itself: the name it is built with, and the one in the
    // download.
    "sturdy-plus.exe",
    "sturdy+.exe",
];

/// Windows programs that only draw another program's windows, and the
/// program they belong to. Steam's windows belong to its web helper, so
/// when one is in front, the pet chases it, but closes Steam itself.
///
/// Programs that a listed one merely started, such as games started from
/// Steam, are not on this list, and are never closed.
#[cfg(windows)]
const HELPERS: &[(&str, &str)] = &[("steamwebhelper.exe", "steam.exe")];

/// The program a helper draws windows for, if `program` is one (see
/// `HELPERS`).
#[cfg(windows)]
pub fn helped_program(program: &str) -> Option<&'static str> {
    HELPERS
        .iter()
        .find(|(helper, _)| helper.eq_ignore_ascii_case(program))
        .map(|(_, owner)| *owner)
}

/// The apps the pet goes after at first.
#[cfg(not(windows))]
fn default_hostile_apps() -> Vec<HostileApp> {
    vec![
        app("Discord", "com.hnc.Discord"),
        app("Steam", "com.valvesoftware.steam"),
        // The iPhone app, which runs on Macs with Apple chips.
        app("Snapchat", "com.toyopagroup.picaboo"),
    ]
}

/// The same on Windows. Snapchat has no Windows app.
#[cfg(windows)]
fn default_hostile_apps() -> Vec<HostileApp> {
    vec![app("Discord", "Discord.exe"), app("Steam", "steam.exe")]
}

fn app(name: &str, bundle_id: &str) -> HostileApp {
    HostileApp {
        name: name.to_owned(),
        bundle_id: bundle_id.to_owned(),
        enabled: true,
    }
}

impl Default for Settings {
    /// The classic pomodoro lengths, with the sound and pet on, and the pet
    /// after Discord, Steam and (on the Mac) Snapchat during focus sessions.
    fn default() -> Self {
        Self {
            focus_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            sessions_before_long_break: 4,
            auto_start: false,
            sound: true,
            show_pet: true,
            chase_apps: ChaseApps::DuringFocus,
            hostile_apps: default_hostile_apps(),
            pet_picture: None,
            pet_faces: Facing::Left,
        }
    }
}

/// Why an app couldn't be added to the hostile list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddAppError {
    /// Part of the system, such as Finder. See `PROTECTED_APPS`.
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
        // App IDs are not case-sensitive on macOS, nor file names on Windows.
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

    /// Reads the settings from the file, or says why it can't.
    pub fn load(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        // `?` turns a JSON mistake into the same error type as a file problem.
        Ok(serde_json::from_str(&text)?)
    }

    /// Writes the settings to the file, creating its folder if needed.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        storage::save_json(self, path)
    }
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::storage::TestFolder;
    use std::path::PathBuf;

    // Example apps, as each system names them.
    #[cfg(not(windows))]
    mod names {
        pub const DISCORD: &str = "com.hnc.Discord";
        pub const STEAM: &str = "com.valvesoftware.steam";
        pub const BROWSERS: [&str; 2] = ["com.apple.Safari", "com.google.Chrome"];
        /// Starts like Discord's ID, but isn't it.
        pub const LOOKALIKE: &str = "com.hnc.Discord.helper";
        pub const PROTECTED: [&str; 3] = ["com.apple.finder", "com.apple.Finder", "com.apple.dock"];
        pub const GAME: &str = "com.example.game";
        /// What the ID is called in the file.
        pub const KEY: &str = "bundle_id";
    }
    #[cfg(windows)]
    mod names {
        pub const DISCORD: &str = "Discord.exe";
        pub const STEAM: &str = "steam.exe";
        pub const BROWSERS: [&str; 2] = ["msedge.exe", "chrome.exe"];
        pub const LOOKALIKE: &str = "Discord.exe.exe";
        pub const PROTECTED: [&str; 3] = ["explorer.exe", "Explorer.EXE", "taskmgr.exe"];
        pub const GAME: &str = "game.exe";
        pub const KEY: &str = "program";
    }
    use names::*;

    /// Where a test keeps its settings.
    fn settings_file(folder: &TestFolder) -> PathBuf {
        folder.0.join("settings.json")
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
        let path = settings_file(&folder);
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
                bundle_id: GAME.to_owned(),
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
        let path = settings_file(&folder);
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
        let path = settings_file(&folder);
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
        assert!(settings.is_hostile(DISCORD));
        assert!(settings.is_hostile(STEAM));
        // Upper and lower case don't matter.
        assert!(settings.is_hostile(&DISCORD.to_uppercase()));
        // Browsers and anything else unlisted are left alone, including apps
        // whose ID merely starts the same.
        for browser in BROWSERS {
            assert!(!settings.is_hostile(browser));
        }
        assert!(!settings.is_hostile(LOOKALIKE));
        assert!(!settings.is_hostile(""));

        settings.hostile_apps[0].enabled = false;
        assert!(!settings.is_hostile(DISCORD));
    }

    #[test]
    fn protected_apps_are_never_hostile_even_if_listed() {
        let mut settings = Settings::default();
        for bundle_id in PROTECTED {
            settings.hostile_apps.push(HostileApp {
                name: "Oops".to_owned(),
                bundle_id: bundle_id.to_owned(),
                enabled: true,
            });
            assert!(is_protected(bundle_id));
            assert!(!settings.is_hostile(bundle_id));
        }
    }

    /// Another copy of Sturdy+ is never chased, whether it has the name it
    /// is built with or the one in the download (see the release workflow).
    #[cfg(windows)]
    #[test]
    fn sturdy_plus_is_protected_by_either_name() {
        for program in ["sturdy-plus.exe", "Sturdy+.exe", "STURDY+.EXE"] {
            assert!(is_protected(program), "{program}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn steams_window_helper_leads_to_steam_and_nothing_else_does() {
        assert_eq!(helped_program("steamwebhelper.exe"), Some("steam.exe"));
        assert_eq!(helped_program("SteamWebHelper.EXE"), Some("steam.exe"));
        // Games and anything else started from Steam lead nowhere.
        for program in ["game.exe", "steam.exe", "Discord.exe", ""] {
            assert_eq!(helped_program(program), None);
        }
    }

    #[test]
    fn hand_written_app_lists_are_understood() {
        let folder = TestFolder::new("hand-written-apps");
        let path = settings_file(&folder);
        // `enabled` is left out of the second app, so it counts as on.
        let text = format!(
            r#"{{
                "chase_apps": "always",
                "hostile_apps": [
                    {{ "name": "Discord", "{KEY}": "{DISCORD}", "enabled": false }},
                    {{ "name": "Game", "{KEY}": "{GAME}" }}
                ]
            }}"#
        );
        fs::write(&path, text).unwrap();
        let settings = Settings::load_or_create(&path);
        assert_eq!(settings.chase_apps, ChaseApps::Always);
        assert!(!settings.is_hostile(DISCORD));
        assert!(settings.is_hostile(GAME));
    }

    #[test]
    fn apps_can_be_added_once_unless_protected() {
        let mut settings = Settings::default();
        let defaults = settings.hostile_apps.len();
        assert_eq!(settings.add_hostile_app("Game", GAME), Ok(()));
        assert!(settings.is_hostile(GAME));
        assert_eq!(
            settings.add_hostile_app("Game again", &GAME.to_uppercase()),
            Err(AddAppError::AlreadyListed)
        );
        assert_eq!(
            settings.add_hostile_app("Discord", DISCORD),
            Err(AddAppError::AlreadyListed)
        );
        assert_eq!(
            settings.add_hostile_app("Protected", PROTECTED[0]),
            Err(AddAppError::Protected)
        );
        // The defaults plus the one game.
        assert_eq!(settings.hostile_apps.len(), defaults + 1);
    }
}
