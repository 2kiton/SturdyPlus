//! The icon and countdown on the right of the menu bar, and its menu.
//!
//! Like `timer_window.rs`, this only displays things. Menu clicks are sent to
//! `app.rs`. Start, Skip and Reset use the same methods as the window's buttons.

use std::cell::RefCell;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSCellImagePosition, NSFont, NSFontWeightRegular, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSString, ns_string};

use crate::logic::timer::{Phase, PomodoroTimer, format_countdown};
use crate::mac::labels;

/// The menu bar item, plus the parts of its menu whose text changes.
pub struct MenuBar {
    item: Retained<NSStatusItem>,
    status_line: Retained<NSMenuItem>,
    start_item: Retained<NSMenuItem>,
    pet_item: Retained<NSMenuItem>,
    /// What is on screen now. See `update`.
    shown: RefCell<Option<Shown>>,
}

/// Everything the menu bar displays.
#[derive(PartialEq)]
struct Shown {
    phase: Phase,
    paused: bool,
    countdown: String,
    status: String,
    start_text: &'static str,
    pet_visible: bool,
    pet_can_hide: bool,
}

impl MenuBar {
    /// Adds the item to the menu bar.
    ///
    /// `target` is the object that receives menu clicks. It must have the
    /// methods `startOrPause:`, `skipPhase:`, `resetPhase:`, `togglePet:`,
    /// `showTimer:`, `showStats:` and `showSettings:`.
    pub fn new(target: &AnyObject, mtm: MainThreadMarker) -> Self {
        // An item without an action can't be clicked, so macOS greys it out.
        let status_line = menu_item("", None, None, mtm);
        let start_item = menu_item("Start", Some(sel!(startOrPause:)), Some(target), mtm);
        let pet_item = menu_item("", Some(sel!(togglePet:)), Some(target), mtm);

        let menu = NSMenu::new(mtm);
        menu.addItem(&status_line);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&start_item);
        menu.addItem(&menu_item(
            "Skip",
            Some(sel!(skipPhase:)),
            Some(target),
            mtm,
        ));
        menu.addItem(&menu_item(
            "Reset",
            Some(sel!(resetPhase:)),
            Some(target),
            mtm,
        ));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&pet_item);
        menu.addItem(&menu_item(
            "Show Timer",
            Some(sel!(showTimer:)),
            Some(target),
            mtm,
        ));
        menu.addItem(&menu_item(
            "Stats…",
            Some(sel!(showStats:)),
            Some(target),
            mtm,
        ));
        menu.addItem(&menu_item(
            "Settings…",
            Some(sel!(showSettings:)),
            Some(target),
            mtm,
        ));
        // No target: macOS itself handles quitting.
        menu.addItem(&menu_item(
            "Quit Sturdy+",
            Some(sel!(terminate:)),
            None,
            mtm,
        ));

        // "Variable length" lets the item grow and shrink with its text.
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        item.setMenu(Some(&menu));

        if let Some(button) = item.button(mtm) {
            // Same size as other menu bar text, but with equally wide digits
            // so neighbouring icons don't shift every second.
            let size = NSFont::menuBarFontOfSize(0.0).pointSize();
            // SAFETY: a constant provided by macOS.
            let weight = unsafe { NSFontWeightRegular };
            button.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
                size, weight,
            )));
        }

        Self {
            item,
            status_line,
            start_item,
            pet_item,
            shown: RefCell::new(None),
        }
    }

    /// Makes the menu bar match the timer and the pet.
    ///
    /// This runs four times a second but the text changes only once, so it
    /// remembers what is on screen and skips the work if nothing is new.
    pub fn update(
        &self,
        timer: &PomodoroTimer,
        pet_visible: bool,
        pet_can_hide: bool,
        now: Duration,
        mtm: MainThreadMarker,
    ) {
        let started = timer.is_running() || timer.is_paused();
        let new = Shown {
            phase: timer.phase(),
            paused: timer.is_paused(),
            // Just the icon until the phase starts, to save space.
            countdown: if started {
                format_countdown(timer.remaining(now))
            } else {
                String::new()
            },
            status: format!(
                "{}: {}",
                labels::phase_name(timer.phase()),
                labels::progress_text(timer)
            ),
            start_text: labels::start_button_text(timer),
            pet_visible,
            pet_can_hide,
        };
        if self.shown.borrow().as_ref() == Some(&new) {
            return;
        }

        if let Some(button) = self.item.button(mtm) {
            button.setImage(icon(new.phase, new.paused).as_deref());
            button.setImagePosition(if started {
                NSCellImagePosition::ImageLeading
            } else {
                NSCellImagePosition::ImageOnly
            });
            button.setTitle(&NSString::from_str(&new.countdown));
        }
        self.status_line.setTitle(&NSString::from_str(&new.status));
        self.start_item
            .setTitle(&NSString::from_str(new.start_text));

        self.pet_item.setTitle(if !new.pet_can_hide {
            ns_string!("Pet Is Staying Out")
        } else if new.pet_visible {
            ns_string!("Hide Pet")
        } else {
            ns_string!("Show Pet")
        });
        // Without an action, macOS greys the item out.
        let action = new.pet_can_hide.then(|| sel!(togglePet:));
        // SAFETY: the item's target has this method (see `new`).
        unsafe { self.pet_item.setAction(action) };
        // macOS normally only checks that when the menu opens. Check now too,
        // in case it is open already.
        if let Some(menu) = self.item.menu(mtm) {
            menu.update();
        }

        *self.shown.borrow_mut() = Some(new);
    }
}

/// A clock while focusing, a cup during breaks, and a pause sign when paused,
/// so a forgotten pause is easy to spot. These are Apple's built-in symbols,
/// which turn black or white to suit the menu bar.
fn icon(phase: Phase, paused: bool) -> Option<Retained<NSImage>> {
    let symbol = match phase {
        _ if paused => "pause.circle",
        Phase::Focus => "timer",
        Phase::ShortBreak | Phase::LongBreak => "cup.and.saucer",
    };
    // The description is read aloud by VoiceOver, macOS's screen reader.
    let mut description = format!("Sturdy+, {}", labels::phase_name(phase));
    if paused {
        description.push_str(", paused");
    }
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&NSString::from_str(&description)),
    )
}

/// Creates one line of the menu.
fn menu_item(
    title: &str,
    action: Option<Sel>,
    target: Option<&AnyObject>,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    // SAFETY: when there is a target, it has the action (see `new`), and
    // `app.rs` keeps it alive for as long as the app runs. The only action
    // without a target is `terminate:`, a standard macOS command.
    unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            ns_string!(""),
        );
        item.setTarget(target);
        item
    }
}
