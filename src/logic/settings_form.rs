//! What the Settings window shows, shared by the Mac and Windows versions
//! so they always match: the wording of each row, the number boxes and
//! their limits, and the choices in each menu.
//!
//! The windows themselves are `mac/settings_window.rs` and
//! `win/settings_window.rs`.

use crate::logic::pet::Facing;
use crate::logic::settings::{ChaseApps, MAX_MINUTES, MAX_SESSIONS, Settings};

/// Under the "Settings" heading.
pub const SUBTITLE: &str = "Changes are saved as you make them.";

/// The small titles above each card.
pub const TIMER_HEADING: &str = "Timer";
pub const PET_HEADING: &str = "Pet";
pub const APPS_HEADING: &str = "Distracting apps";

/// A row's title, and the smaller note under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowText {
    pub title: &'static str,
    pub note: &'static str,
}

pub const AUTO_START: RowText = RowText {
    title: "Auto-start",
    note: "Start the next phase as soon as one ends.",
};
pub const SOUND: RowText = RowText {
    title: "Sound",
    note: "Play a sound when a phase ends.",
};
pub const SHOW_PET: RowText = RowText {
    title: "Show the pet while waiting",
    note: "The pet will stay VISIBLE during sessions and breaks.",
};
pub const CHASE_APPS: RowText = RowText {
    title: "Chase apps",
    note: "When the pet goes after the apps listed below.",
};
pub const PICTURE_FACES: RowText = RowText {
    title: "Picture faces",
    note: "Which way the pet looks in your picture.",
};
pub const PICTURE: RowText = RowText {
    title: "Picture",
    note: "Drop a PNG, JPEG, WebP or GIF on the box, or choose one. \
        Pictures with see-through backgrounds look best.",
};
/// Shown in place of the app list when it is empty.
pub const NO_APPS: RowText = RowText {
    title: "No apps yet",
    note: "The pet leaves everything alone.",
};

/// What screen readers call the switches, where the row's title alone
/// wouldn't say what switching it on does.
pub const AUTO_START_SWITCH: &str = "Start the next phase automatically";
pub const SOUND_SWITCH: &str = "Play a sound when a phase ends";

/// The button under the app list, and the menu it opens.
pub const ADD_APP: &str = "Add App…";
/// In the menu when there is nothing to offer.
pub const NO_OTHER_APPS: &str = "No other apps are open";
/// The last item in the menu, for picking an app's file.
#[cfg(not(windows))]
pub const CHOOSE_APP_FILE: &str = "Choose from Applications…";
#[cfg(windows)]
pub const CHOOSE_APP_FILE: &str = "Choose a Program…";
/// Next to each app in the list.
pub const REMOVE: &str = "Remove";

/// The buttons next to the pet's picture.
pub const CHOOSE_PICTURE: &str = "Choose…";
pub const USE_DEFAULT_PICTURE: &str = "Use Default";
/// The window for picking a picture: its title, and its button.
pub const CHOOSE_PICTURE_TITLE: &str = "Choose a picture for the pet";
pub const USE_PICTURE: &str = "Use Picture";
/// The title of the message saying why a picture can't be used. The reason
/// comes from `pet_files::ImportError::explain`.
pub const PICTURE_PROBLEM: &str = "That picture can't be used";

/// Why an app can't be added: a title, and a line explaining it.
pub fn protected_problem(name: &str) -> (String, &'static str) {
    #[cfg(not(windows))]
    let why = "It is part of macOS, and closing it could break your desktop.";
    #[cfg(windows)]
    let why = "It is part of Windows, and closing it could break your desktop.";
    (format!("The pet won't chase {name}"), why)
}

pub fn already_listed_problem(name: &str) -> (String, &'static str) {
    (
        format!("{name} is already on the list"),
        "Its switch turns chasing it on and off.",
    )
}

/// Under the list of apps the pet chases.
pub const APPS_WARNING: &str = "When the pet reaches one of these apps, it quits it. If the \
    app hasn't closed 1.5 seconds later, it is force-quit, and unsaved work in it can be \
    lost. Apps that aren't listed, like web browsers, are left alone.";

/// One of the number boxes: its name, the word after the box, and the
/// biggest value allowed. The smallest is always 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberBox {
    pub name: &'static str,
    pub unit: &'static str,
    pub max: u32,
}

impl NumberBox {
    /// What a screen reader calls the box, such as "Focus, minutes", as it
    /// can't tell which row the box is in.
    pub fn spoken_name(self) -> String {
        format!("{}, {}", self.name, self.unit)
    }
}

/// The number boxes, top to bottom. Each one's position in this list is how
/// the windows refer to it.
pub const NUMBERS: [NumberBox; 4] = [
    NumberBox {
        name: "Focus",
        unit: "minutes",
        max: MAX_MINUTES,
    },
    NumberBox {
        name: "Short break",
        unit: "minutes",
        max: MAX_MINUTES,
    },
    NumberBox {
        name: "Long break",
        unit: "minutes",
        max: MAX_MINUTES,
    },
    NumberBox {
        name: "Long break after",
        unit: "focus sessions",
        max: MAX_SESSIONS,
    },
];

/// The setting behind each entry of `NUMBERS`.
pub fn number_mut(settings: &mut Settings, index: usize) -> &mut u32 {
    match index {
        0 => &mut settings.focus_minutes,
        1 => &mut settings.short_break_minutes,
        2 => &mut settings.long_break_minutes,
        _ => &mut settings.sessions_before_long_break,
    }
}

/// The value a number box shows: the setting, within the box's limits, as
/// a 0 typed into the file works as 1.
pub fn shown_number(settings: &Settings, index: usize) -> u32 {
    let mut copy = settings.clone();
    let max = NUMBERS.get(index).map_or(1, |number| number.max);
    (*number_mut(&mut copy, index)).clamp(1, max)
}

/// Reads what was typed into a number box. Half-typed or invalid text gives
/// `None`, and is ignored until it is a number.
pub fn parse_number(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

/// The choices in the "Chase apps" menu, in order.
pub const CHASE_CHOICES: [(&str, ChaseApps); 2] = [
    ("During focus sessions", ChaseApps::DuringFocus),
    ("Whenever the pet is out", ChaseApps::Always),
];

/// The choices in the "Picture faces" menu, in order.
pub const FACE_CHOICES: [(&str, Facing); 2] = [("Left", Facing::Left), ("Right", Facing::Right)];

/// Where a choice is in its menu, or the first if it isn't there.
pub fn position_of<T: PartialEq>(choices: &[(&str, T)], chosen: &T) -> usize {
    choices
        .iter()
        .position(|(_, choice)| choice == chosen)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_number_box_changes_its_own_setting() {
        let mut settings = Settings::default();
        for index in 0..NUMBERS.len() {
            *number_mut(&mut settings, index) = 2 + index as u32;
        }
        assert_eq!(settings.focus_minutes, 2);
        assert_eq!(settings.short_break_minutes, 3);
        assert_eq!(settings.long_break_minutes, 4);
        assert_eq!(settings.sessions_before_long_break, 5);
    }

    #[test]
    fn numbers_are_shown_within_their_limits() {
        let settings = Settings {
            focus_minutes: 0,
            sessions_before_long_break: 99,
            ..Settings::default()
        };
        assert_eq!(shown_number(&settings, 0), 1);
        assert_eq!(shown_number(&settings, 3), MAX_SESSIONS);
        assert_eq!(shown_number(&settings, 1), settings.short_break_minutes);
    }

    #[test]
    fn only_whole_numbers_are_read() {
        assert_eq!(parse_number(" 25 "), Some(25));
        assert_eq!(parse_number(""), None);
        assert_eq!(parse_number("2.5"), None);
        assert_eq!(parse_number("-3"), None);
    }

    #[test]
    fn choices_are_found_in_their_menu() {
        assert_eq!(position_of(&CHASE_CHOICES, &ChaseApps::Always), 1);
        assert_eq!(position_of(&FACE_CHOICES, &Facing::Left), 0);
    }

    #[test]
    fn number_boxes_are_named_with_their_unit() {
        assert_eq!(NUMBERS[0].spoken_name(), "Focus, minutes");
        assert_eq!(NUMBERS[3].spoken_name(), "Long break after, focus sessions");
    }
}
