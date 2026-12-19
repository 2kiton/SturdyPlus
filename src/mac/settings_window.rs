//! The Settings window: timer lengths, sound, the pet, and the list of
//! apps it chases.
//!
//! Every change counts as soon as it is made, as is usual on macOS, so there
//! is no Save button. This file keeps its own copy of the settings. After
//! each change it hands the whole copy to `app.rs`, which saves it to the
//! file and puts it into effect.
//!
//! Adding apps uses `app_picker.rs`. The pet's picture is checked and copied
//! by `pet_image.rs`, and previewed in a `picture_well.rs` box.

use std::cell::{OnceCell, RefCell};
use std::path::PathBuf;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBackingStoreType, NSButton, NSControlStateValueOff,
    NSControlStateValueOn, NSLayoutAttribute, NSLayoutConstraintOrientation,
    NSLayoutPriorityDefaultLow, NSLineBreakMode, NSMenu, NSMenuItem, NSPopUpButton, NSScreen,
    NSScrollView, NSStackView, NSStackViewGravity, NSStepper, NSTextAlignment, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView, NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSArray, NSEdgeInsets, NSObject, NSPoint, NSRect, NSSize, NSString, ns_string,
};

use crate::logic::pet::Facing;
use crate::logic::settings::{
    AddAppError, ChaseApps, MAX_MINUTES, MAX_SESSIONS, Settings, is_protected,
};
use crate::mac::app_picker::{self, Candidate};
use crate::mac::cards::{CARD_INSET, Card, FlippedView};
use crate::mac::pet_image::{self, FILE_TYPES, PetPicture};
use crate::mac::picture_well::{PictureWell, WELL_SIZE};
use crate::mac::theme::{self, Colour, Typeface};
use crate::mac::widgets::{ButtonStyle, PillButton, Toggle};

// Sizes are in points.
const CARD_WIDTH: f64 = 420.0;
/// Space around the page, between the cards and the window's edges.
const PAGE_PADDING: f64 = 24.0;
/// Space above and below the words in a row of a card.
const ROW_PADDING: f64 = 10.0;
/// The widest a note under a row's title gets before wrapping.
const NOTE_WIDTH: f64 = 230.0;
const NUMBER_WIDTH: f64 = 48.0;
/// The width of the word after a number box ("minutes"), so the boxes line up.
const UNIT_WIDTH: f64 = 92.0;
/// Space between one section's card and the next section's title.
const SECTION_SPACING: f64 = 22.0;
/// The window is never taller than the screen less this much. If the page
/// doesn't fit, it scrolls.
const SCREEN_MARGIN: f64 = 80.0;

/// The number boxes, top to bottom: their label, the word after the box,
/// and the biggest value allowed. Each one's position in this list is its
/// "tag", which tells the shared click handler which one was changed.
const NUMBERS: [(&str, &str, u32); 4] = [
    ("Focus", "minutes", MAX_MINUTES),
    ("Short break", "minutes", MAX_MINUTES),
    ("Long break", "minutes", MAX_MINUTES),
    ("Long break after", "focus sessions", MAX_SESSIONS),
];

/// The setting behind each entry of `NUMBERS`.
fn number_setting(settings: &mut Settings, tag: usize) -> &mut u32 {
    match tag {
        0 => &mut settings.focus_minutes,
        1 => &mut settings.short_break_minutes,
        2 => &mut settings.long_break_minutes,
        _ => &mut settings.sessions_before_long_break,
    }
}

/// The choices in the "Chase apps" menu, in order.
const CHASE_CHOICES: [(&str, ChaseApps); 2] = [
    ("During focus sessions", ChaseApps::DuringFocus),
    ("Whenever the pet is out", ChaseApps::Always),
];

/// The choices in the "Picture faces" menu, in order.
const FACE_CHOICES: [(&str, Facing); 2] = [("Left", Facing::Left), ("Right", Facing::Right)];

const PICTURE_HINT: &str = "Drop a PNG, JPEG, WebP or GIF on the box, or choose one. \
    Pictures with see-through backgrounds look best.";

/// Under the "Settings" heading.
const SUBTITLE: &str = "Changes are saved as you make them.";

const WARNING: &str = "When the pet reaches one of these apps, it quits it. If the app \
    hasn't closed 1.5 seconds later, it is force-quit, and unsaved work in it can be \
    lost. Apps that aren't listed, like web browsers, are left alone.";

pub struct SettingsState {
    settings: RefCell<Settings>,
    /// Told about every change. Set by `app.rs`.
    on_change: Box<dyn Fn(&Settings)>,
    /// Set straight after creation, as the controls need to refer back to
    /// this object to send it their clicks.
    window: OnceCell<Retained<NSWindow>>,
    controls: OnceCell<Controls>,
    /// The apps offered by the "Add App…" menu last time it opened, so a
    /// click on one of them can be matched to its ID.
    offered: RefCell<Vec<Candidate>>,
}

/// The controls whose values are read or set.
struct Controls {
    numbers: Vec<(Retained<NSTextField>, Retained<NSStepper>)>,
    auto_start: Retained<Toggle>,
    sound: Retained<Toggle>,
    show_pet: Retained<Toggle>,
    chase_apps: Retained<NSPopUpButton>,
    picture_well: Retained<PictureWell>,
    pet_faces: Retained<NSPopUpButton>,
    /// One row per hostile app. Rebuilt whenever the list changes.
    app_list: Retained<Card>,
    add_button: Retained<PillButton>,
    /// Everything in the window, to measure how tall it wants to be.
    page: Retained<NSStackView>,
}

define_class!(
    // SAFETY: NSObject has no special rules for subclasses, and this type
    // has no custom clean-up code.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SettingsState]
    pub struct SettingsWindow;

    // Clicks and typing. The names in `method(...)` are how the controls
    // below refer to them.
    impl SettingsWindow {
        /// Something was typed into a number box.
        #[unsafe(method(numberTyped:))]
        fn number_typed(&self, sender: &NSTextField) {
            let tag = sender.tag() as usize;
            // Half-typed or invalid text is ignored until it is a number.
            if let Ok(value) = sender.stringValue().to_string().trim().parse::<u32>() {
                self.set_number(tag, value);
            }
        }

        /// One of the little up/down arrows next to a number box.
        #[unsafe(method(stepperClicked:))]
        fn stepper_clicked(&self, sender: &NSStepper) {
            let tag = sender.tag() as usize;
            let value = u32::try_from(sender.integerValue()).unwrap_or(1);
            self.set_number(tag, value);
            self.controls().numbers[tag]
                .0
                .setStringValue(&NSString::from_str(&value.to_string()));
        }

        /// A switch, or the "Chase apps" or "Picture faces" menu, changed.
        #[unsafe(method(optionChanged:))]
        fn option_changed(&self, _sender: Option<&AnyObject>) {
            let controls = self.controls();
            let chase = CHASE_CHOICES
                .get(controls.chase_apps.indexOfSelectedItem() as usize)
                .map_or(ChaseApps::DuringFocus, |(_, choice)| *choice);
            let faces = FACE_CHOICES
                .get(controls.pet_faces.indexOfSelectedItem() as usize)
                .map_or(Facing::Left, |(_, choice)| *choice);
            self.change(|settings| {
                settings.auto_start = is_ticked(&controls.auto_start);
                settings.sound = is_ticked(&controls.sound);
                settings.show_pet = is_ticked(&controls.show_pet);
                settings.chase_apps = chase;
                settings.pet_faces = faces;
            });
        }

        #[unsafe(method(choosePicture:))]
        fn choose_picture(&self, _sender: Option<&AnyObject>) {
            if let Some(path) = choose_picture_file(self.mtm()) {
                self.use_picture(path);
            }
        }

        /// Goes back to the built-in pet, facing the way it was drawn.
        #[unsafe(method(useDefault:))]
        fn use_default(&self, _sender: Option<&AnyObject>) {
            self.change(|settings| {
                settings.pet_picture = None;
                settings.pet_faces = Facing::Left;
            });
            pet_image::remove_unused(None);
            self.fill_in();
        }

        /// The switch next to an app: chase it or not.
        #[unsafe(method(toggleApp:))]
        fn toggle_app(&self, sender: &NSButton) {
            let index = sender.tag() as usize;
            self.change(|settings| {
                if let Some(app) = settings.hostile_apps.get_mut(index) {
                    app.enabled = is_ticked(sender);
                }
            });
        }

        #[unsafe(method(removeApp:))]
        fn remove_app(&self, sender: &NSButton) {
            let index = sender.tag() as usize;
            self.change(|settings| {
                if index < settings.hostile_apps.len() {
                    settings.hostile_apps.remove(index);
                }
            });
            self.rebuild_app_list();
        }

        /// Opens a menu of the running apps, plus a way to pick one from a file.
        #[unsafe(method(showAddMenu:))]
        fn show_add_menu(&self, _sender: Option<&AnyObject>) {
            let mtm = self.mtm();
            let offered = {
                let settings = self.ivars().settings.borrow();
                // Apps that are listed already, or protected, aren't offered.
                app_picker::running_apps(|id| settings.is_listed(id) || is_protected(id))
            };

            let menu = NSMenu::new(mtm);
            if offered.is_empty() {
                // With no action, macOS greys the item out.
                menu.addItem(&menu_item("No other apps are open", None, self, 0, mtm));
            }
            for (index, app) in offered.iter().enumerate() {
                let action = Some(sel!(addRunningApp:));
                menu.addItem(&menu_item(&app.name, action, self, index, mtm));
            }
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            let choose = Some(sel!(chooseAppFile:));
            menu.addItem(&menu_item("Choose from Applications…", choose, self, 0, mtm));
            self.ivars().offered.replace(offered);

            // Drop the menu down from just under the button.
            let button: &NSView = &self.controls().add_button;
            // The button is drawn top-down, so "below" is past its height.
            let below = NSPoint::new(0.0, button.bounds().size.height + 4.0);
            menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(button));
        }

        /// An app was picked from the "Add App…" menu.
        #[unsafe(method(addRunningApp:))]
        fn add_running_app(&self, sender: &NSMenuItem) {
            let picked = self.ivars().offered.take().into_iter().nth(sender.tag() as usize);
            if let Some(app) = picked {
                self.add_app(app);
            }
        }

        #[unsafe(method(chooseAppFile:))]
        fn choose_app_file(&self, _sender: Option<&AnyObject>) {
            if let Some(app) = app_picker::choose_app_file(self.mtm()) {
                self.add_app(app);
            }
        }
    }
);

impl SettingsWindow {
    /// Builds the window without showing it. `on_change` receives the new
    /// settings after every change.
    pub fn new(
        settings: Settings,
        on_change: impl Fn(&Settings) + 'static,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SettingsState {
            settings: RefCell::new(settings),
            on_change: Box::new(on_change),
            window: OnceCell::new(),
            controls: OnceCell::new(),
            offered: RefCell::new(Vec::new()),
        });
        // SAFETY: calls NSObject's normal `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.build();
        this
    }

    /// Shows the window in front, filled in with the current settings.
    pub fn show(&self) {
        self.fill_in();
        self.rebuild_app_list();
        self.window().makeKeyAndOrderFront(None);
        NSApplication::sharedApplication(self.mtm()).activate();
    }

    // ----- Building the window -----

    fn build(&self) {
        let mtm = self.mtm();
        let target: &AnyObject = self.as_ref();

        // --- Timer ---
        let mut numbers = Vec::new();
        let mut timer_rows = Vec::new();
        for (tag, (name, unit, max)) in NUMBERS.iter().enumerate() {
            let field = NSTextField::textFieldWithString(ns_string!(""), mtm);
            field.setAlignment(NSTextAlignment::Right);
            field.setFont(Some(&theme::font(Typeface::Text, 13.0, theme::MEDIUM)));
            // Send every keystroke, so nothing is lost if the window is
            // closed while typing.
            field.setContinuous(true);
            connect(&field, sel!(numberTyped:), target);
            field.setTag(tag as isize);
            fixed_width(&field, NUMBER_WIDTH);

            let stepper = NSStepper::new(mtm);
            stepper.setMinValue(1.0);
            stepper.setMaxValue(f64::from(*max));
            stepper.setValueWraps(false);
            connect(&stepper, sel!(stepperClicked:), target);
            stepper.setTag(tag as isize);

            // VoiceOver can't tell which row a box is in, so each says
            // what it is for, such as "Focus, minutes".
            let spoken = NSString::from_str(&format!("{name}, {unit}"));
            field.setAccessibilityLabel(Some(&spoken));
            stepper.setAccessibilityLabel(Some(&spoken));

            let unit = note(unit, mtm);
            fixed_width(&unit, UNIT_WIDTH);
            timer_rows.push(row(name, None, &[&field, &stepper, &unit], mtm));
            numbers.push((field, stepper));
        }
        let auto_start = toggle("Start the next phase automatically", target, mtm);
        let sound = toggle("Play a sound when a phase ends", target, mtm);
        timer_rows.push(row(
            "Auto-start",
            Some("Start the next phase as soon as one ends."),
            &[&auto_start],
            mtm,
        ));
        timer_rows.push(row(
            "Sound",
            Some("Play a sound when a phase ends."),
            &[&sound],
            mtm,
        ));
        let timer_card = card(&timer_rows, mtm);

        // --- Pet ---
        let show_pet = toggle("Show the pet while waiting", target, mtm);
        let chase_apps = popup(
            "Chase apps",
            &CHASE_CHOICES.map(|(title, _)| title),
            target,
            mtm,
        );
        let pet_faces = popup(
            "Picture faces",
            &FACE_CHOICES.map(|(title, _)| title),
            target,
            mtm,
        );

        // The box holds a `Weak` link back, as this object owns the box.
        let this = Weak::new(self);
        let on_drop = move |path| {
            if let Some(this) = this.load() {
                this.use_picture(path);
            }
        };
        let picture_well = PictureWell::new(PetPicture::default(), on_drop, mtm);
        fixed_width(&picture_well, WELL_SIZE);
        picture_well
            .heightAnchor()
            .constraintEqualToConstant(WELL_SIZE)
            .setActive(true);

        let pet_rows = [
            row(
                "Show the pet while waiting",
                Some("It always comes out for focus sessions and breaks."),
                &[&show_pet],
                mtm,
            ),
            row(
                "Chase apps",
                Some("When the pet goes after the apps listed below."),
                &[&chase_apps],
                mtm,
            ),
            picture_row(&picture_well, target, mtm),
            row(
                "Picture faces",
                Some("Which way the pet looks in your picture."),
                &[&pet_faces],
                mtm,
            ),
        ];
        let pet_card = card(&pet_rows, mtm);

        // --- Distracting apps ---
        // Filled in by `rebuild_app_list`.
        let app_list = Card::new(CARD_WIDTH, mtm);
        // SAFETY: `showAddMenu:` is defined above.
        let add_button = unsafe {
            PillButton::new(
                "Add App…",
                ButtonStyle::Outlined,
                sel!(showAddMenu:),
                target,
                mtm,
            )
        };
        add_button.make_small();
        let warning = note(WARNING, mtm);
        warning.setPreferredMaxLayoutWidth(CARD_WIDTH);

        // --- Put it together ---
        let title = label("Settings", mtm);
        title.setFont(Some(&theme::font(Typeface::Display, 26.0, theme::BOLD)));
        title.setTextColor(Some(&Colour::Ink.ns()));
        let subtitle = label(SUBTITLE, mtm);
        subtitle.setFont(Some(&theme::font(Typeface::Text, 13.0, theme::REGULAR)));
        subtitle.setTextColor(Some(&Colour::Muted.ns()));

        let timer_heading = section_heading("Timer", mtm);
        let pet_heading = section_heading("Pet", mtm);
        let apps_heading = section_heading("Distracting apps", mtm);
        let page = column(
            &[
                &title,
                &subtitle,
                &timer_heading,
                &timer_card,
                &pet_heading,
                &pet_card,
                &apps_heading,
                &app_list,
                &add_button,
                &warning,
            ],
            8.0,
            mtm,
        );
        page.setCustomSpacing_afterView(2.0, &title);
        for before_section in [as_view(&subtitle), &timer_card, &pet_card] {
            page.setCustomSpacing_afterView(SECTION_SPACING, before_section);
        }
        page.setCustomSpacing_afterView(12.0, &app_list);
        page.setEdgeInsets(NSEdgeInsets {
            top: 4.0,
            left: PAGE_PADDING,
            bottom: PAGE_PADDING,
            right: PAGE_PADDING,
        });
        // Set outright: a left-aligned column doesn't count its right-hand
        // padding when it works out its own width.
        fixed_width(&page, CARD_WIDTH + 2.0 * PAGE_PADDING);

        // The page sits in a scrolling area, in case the screen is too short
        // for all of it.
        let scroll = NSScrollView::new(mtm);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        // Let the window's cream colour show through.
        scroll.setDrawsBackground(false);
        let document = FlippedView::around(&page, mtm);
        scroll.setDocumentView(Some(&document));
        document.setTranslatesAutoresizingMaskIntoConstraints(false);
        let visible_part = scroll.contentView();
        document
            .topAnchor()
            .constraintEqualToAnchor(&visible_part.topAnchor())
            .setActive(true);
        document
            .leadingAnchor()
            .constraintEqualToAnchor(&visible_part.leadingAnchor())
            .setActive(true);

        let window = empty_window(mtm);
        window.setContentView(Some(&scroll));
        let _ = self.ivars().window.set(window);
        let _ = self.ivars().controls.set(Controls {
            numbers,
            auto_start,
            sound,
            show_pet,
            chase_apps,
            picture_well,
            pet_faces,
            app_list,
            add_button,
            page,
        });
        self.rebuild_app_list();
        self.window().center();
    }

    /// Makes every control show the current settings.
    fn fill_in(&self) {
        let controls = self.controls();
        let mut settings = self.ivars().settings.borrow().clone();
        for (tag, (field, stepper)) in controls.numbers.iter().enumerate() {
            // Shown within the limits, as a 0 typed into the file means 1.
            let value = (*number_setting(&mut settings, tag)).clamp(1, NUMBERS[tag].2);
            field.setStringValue(&NSString::from_str(&value.to_string()));
            stepper.setIntegerValue(value as isize);
        }
        tick(&controls.auto_start, settings.auto_start);
        tick(&controls.sound, settings.sound);
        tick(&controls.show_pet, settings.show_pet);
        let chase = CHASE_CHOICES
            .iter()
            .position(|(_, choice)| *choice == settings.chase_apps)
            .unwrap_or(0);
        controls.chase_apps.selectItemAtIndex(chase as isize);
        let faces = FACE_CHOICES
            .iter()
            .position(|(_, choice)| *choice == settings.pet_faces)
            .unwrap_or(0);
        controls.pet_faces.selectItemAtIndex(faces as isize);
        controls
            .picture_well
            .set_picture(PetPicture::load(&settings));
    }

    /// Replaces the rows of the app list to match the settings, then makes
    /// the window fit them.
    fn rebuild_app_list(&self) {
        let mtm = self.mtm();
        let target: &AnyObject = self.as_ref();

        let settings = self.ivars().settings.borrow();
        let mut rows = Vec::new();
        if settings.hostile_apps.is_empty() {
            rows.push(row(
                "No apps yet",
                Some("The pet leaves everything alone."),
                &[],
                mtm,
            ));
        }
        for (index, app) in settings.hostile_apps.iter().enumerate() {
            // SAFETY: `toggleApp:` and `removeApp:` are defined above and
            // accept a button.
            let (enabled, remove) = unsafe {
                (
                    Toggle::new(&app.name, sel!(toggleApp:), target, mtm),
                    PillButton::new(
                        "Remove",
                        ButtonStyle::Outlined,
                        sel!(removeApp:),
                        target,
                        mtm,
                    ),
                )
            };
            enabled.setTag(index as isize);
            tick(&enabled, app.enabled);
            remove.make_small();
            remove.setTag(index as isize);
            // VoiceOver would only say "Remove"; this says which app.
            remove
                .setAccessibilityLabel(Some(&NSString::from_str(&format!("Remove {}", app.name))));
            // Its ID, such as "com.hnc.Discord", is how the pet recognises it.
            rows.push(row(
                &app.name,
                Some(&app.bundle_id),
                &[&remove, &enabled],
                mtm,
            ));
        }
        drop(settings);

        let rows: Vec<&NSView> = rows.iter().map(|row| &**row).collect();
        self.controls().app_list.set_rows(&rows);
        self.fit_window();
    }

    /// Resizes the window to its contents, keeping its top edge in place.
    /// If the screen is too short, the window stops at its height and the
    /// page scrolls.
    fn fit_window(&self) {
        let window = self.window();
        let wanted = self.controls().page.fittingSize();
        let screen = window.screen().or_else(|| NSScreen::mainScreen(self.mtm()));
        let room = screen.map_or(wanted.height, |screen| {
            screen.visibleFrame().size.height - SCREEN_MARGIN
        });
        // At least a little of the page always shows.
        let height = wanted.height.min(room.max(200.0));

        let frame = window.frame();
        let top_left = NSPoint::new(frame.origin.x, frame.origin.y + frame.size.height);
        window.setContentSize(NSSize::new(wanted.width, height));
        window.setFrameTopLeftPoint(top_left);
    }

    // ----- Changing the settings -----

    /// Changes the settings with `edit`, then passes them on to `app.rs`.
    fn change(&self, edit: impl FnOnce(&mut Settings)) {
        let new = {
            let mut settings = self.ivars().settings.borrow_mut();
            edit(&mut settings);
            settings.clone()
        };
        (self.ivars().on_change)(&new);
    }

    /// Sets one of the numbers, kept within its limits.
    fn set_number(&self, tag: usize, value: u32) {
        let Some((_, _, max)) = NUMBERS.get(tag) else {
            return;
        };
        let value = value.clamp(1, *max);
        self.controls().numbers[tag]
            .1
            .setIntegerValue(value as isize);
        self.change(|settings| *number_setting(settings, tag) = value);
    }

    /// Copies a picture in and makes it the pet, or explains why it can't.
    fn use_picture(&self, path: PathBuf) {
        match pet_image::import(&path) {
            Ok(name) => {
                self.change(|settings| settings.pet_picture = Some(name.clone()));
                // The pet has loaded the new picture by now, so the old copy
                // can go.
                pet_image::remove_unused(Some(&name));
                self.fill_in();
            }
            Err(error) => {
                app_picker::show_problem("That picture can't be used", &error.explain(), self.mtm())
            }
        }
    }

    /// Adds an app to the list, or explains why it can't be.
    fn add_app(&self, app: Candidate) {
        let result = self
            .ivars()
            .settings
            .borrow_mut()
            .add_hostile_app(&app.name, &app.bundle_id);
        match result {
            Ok(()) => {
                self.change(|_| {}); // Already added above; just pass it on.
                self.rebuild_app_list();
            }
            Err(AddAppError::Protected) => app_picker::show_problem(
                &format!("The pet won't chase {}", app.name),
                "It is part of macOS, and closing it could break your desktop.",
                self.mtm(),
            ),
            Err(AddAppError::AlreadyListed) => app_picker::show_problem(
                &format!("{} is already on the list", app.name),
                "Its switch turns chasing it on and off.",
                self.mtm(),
            ),
        }
    }

    fn window(&self) -> &NSWindow {
        self.ivars().window.get().expect("set in `new`")
    }

    fn controls(&self) -> &Controls {
        self.ivars().controls.get().expect("set in `new`")
    }
}

// ----- Small helpers -----

/// Creates the window, with a title bar and close button only.
fn empty_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(CARD_WIDTH, 400.0));
    // SAFETY: a normal window with valid settings.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // Keep the window when closed, so it can be reopened. SAFETY:
    // `SettingsWindow` owns it and frees it normally.
    unsafe { window.setReleasedWhenClosed(false) };
    // The title is kept for the Window menu but not shown, as the page has
    // its own big heading. The title bar takes the window's cream colour.
    window.setTitle(ns_string!("Sturdy+ Settings"));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);
    window.setBackgroundColor(Some(&Colour::Canvas.ns()));
    window
}

/// A column of views, left-aligned.
fn column(views: &[&NSView], spacing: f64, mtm: MainThreadMarker) -> Retained<NSStackView> {
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(views), mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    stack.setAlignment(NSLayoutAttribute::Leading);
    stack.setSpacing(spacing);
    stack
}

/// A white card holding `rows`, with lines between them.
fn card(rows: &[Retained<NSView>], mtm: MainThreadMarker) -> Retained<Card> {
    let card = Card::new(CARD_WIDTH, mtm);
    let rows: Vec<&NSView> = rows.iter().map(|row| &**row).collect();
    card.set_rows(&rows);
    card
}

/// One row of a card: a title, with an optional note under it, on the
/// left, and `controls` on the right.
fn row(
    title: &str,
    note_text: Option<&str>,
    controls: &[&NSView],
    mtm: MainThreadMarker,
) -> Retained<NSView> {
    let words = title_and_note(title, note_text, mtm);
    let row = NSStackView::new(mtm);
    row.setAlignment(NSLayoutAttribute::CenterY);
    row.addView_inGravity(&words, NSStackViewGravity::Leading);
    for control in controls {
        row.addView_inGravity(control, NSStackViewGravity::Trailing);
    }
    row.setEdgeInsets(row_insets());
    fixed_width(&row, CARD_WIDTH);
    row.into_super()
}

/// The row with the pet's picture: the picture box on the left, and its
/// title, a hint and the buttons next to it.
fn picture_row(well: &PictureWell, target: &AnyObject, mtm: MainThreadMarker) -> Retained<NSView> {
    // SAFETY: `choosePicture:` and `useDefault:` are defined above.
    let (choose, use_default) = unsafe {
        (
            PillButton::new(
                "Choose…",
                ButtonStyle::Outlined,
                sel!(choosePicture:),
                target,
                mtm,
            ),
            PillButton::new(
                "Use Default",
                ButtonStyle::Outlined,
                sel!(useDefault:),
                target,
                mtm,
            ),
        )
    };
    choose.make_small();
    use_default.make_small();
    let buttons = NSStackView::stackViewWithViews(
        &NSArray::from_slice(&[as_view(&**choose), as_view(&**use_default)]),
        mtm,
    );
    buttons.setSpacing(6.0);

    let words = title_and_note("Picture", Some(PICTURE_HINT), mtm);
    let side = column(&[&words, &buttons], 8.0, mtm);
    let row = NSStackView::stackViewWithViews(&NSArray::from_slice(&[as_view(well), &side]), mtm);
    row.setAlignment(NSLayoutAttribute::CenterY);
    row.setSpacing(14.0);
    row.setEdgeInsets(row_insets());
    fixed_width(&row, CARD_WIDTH);
    row.into_super()
}

/// A row's title in bold, with a smaller grey note under it.
fn title_and_note(title: &str, note_text: Option<&str>, mtm: MainThreadMarker) -> Retained<NSView> {
    let title = label(title, mtm);
    title.setFont(Some(&theme::font(Typeface::Text, 13.0, theme::SEMIBOLD)));
    title.setTextColor(Some(&Colour::Ink.ns()));
    // A long title, such as an app with a long name, ends in "…" rather
    // than pushing the controls out; hovering over it shows all of it.
    title.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    title.setContentCompressionResistancePriority_forOrientation(
        NSLayoutPriorityDefaultLow,
        NSLayoutConstraintOrientation::Horizontal,
    );
    title.setToolTip(Some(&title.stringValue()));
    let mut views = vec![title.into_super().into_super()];
    if let Some(text) = note_text {
        let note = note(text, mtm);
        note.setPreferredMaxLayoutWidth(NOTE_WIDTH);
        views.push(note.into_super().into_super());
    }
    let views: Vec<&NSView> = views.iter().map(|view| &**view).collect();
    column(&views, 2.0, mtm).into_super()
}

fn row_insets() -> NSEdgeInsets {
    NSEdgeInsets {
        top: ROW_PADDING,
        left: CARD_INSET,
        bottom: ROW_PADDING,
        right: CARD_INSET,
    }
}

/// A small capitalised title above a card, such as "TIMER".
fn section_heading(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let heading = label("", mtm);
    let size = 11.0;
    heading.setAttributedStringValue(&theme::styled(
        &text.to_uppercase(),
        &theme::font(Typeface::Text, size, theme::SEMIBOLD),
        &Colour::Muted.ns(),
        // Spread out, as Incline does with small capitals.
        size * 0.14,
    ));
    heading
}

fn label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    NSTextField::labelWithString(&NSString::from_str(text), mtm)
}

/// Small grey text that wraps onto more lines when needed.
fn note(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let note = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    note.setFont(Some(&theme::font(Typeface::Text, 11.5, theme::REGULAR)));
    note.setTextColor(Some(&Colour::Muted.ns()));
    note
}

/// An on/off switch that reports to `optionChanged:`. `name` is what
/// VoiceOver calls it.
fn toggle(name: &str, target: &AnyObject, mtm: MainThreadMarker) -> Retained<Toggle> {
    // SAFETY: `target` is a `SettingsWindow`, which has `optionChanged:`.
    unsafe { Toggle::new(name, sel!(optionChanged:), target, mtm) }
}

/// A menu of choices that reports to `optionChanged:`. `name` is what
/// VoiceOver calls it.
fn popup(
    name: &str,
    choices: &[&str],
    target: &AnyObject,
    mtm: MainThreadMarker,
) -> Retained<NSPopUpButton> {
    let popup = NSPopUpButton::new(mtm);
    popup.setAccessibilityLabel(Some(&NSString::from_str(name)));
    for title in choices {
        popup.addItemWithTitle(&NSString::from_str(title));
    }
    popup.setFont(Some(&theme::font(Typeface::Text, 13.0, theme::MEDIUM)));
    connect(&popup, sel!(optionChanged:), target);
    popup
}

/// A menu item that calls `action` on `target`. The tag says which one it is.
fn menu_item(
    title: &str,
    action: Option<Sel>,
    target: &AnyObject,
    tag: usize,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    // SAFETY: every action used here is defined above and accepts a menu item.
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            ns_string!(""),
        )
    };
    // SAFETY: as above.
    unsafe { item.setTarget(Some(target)) };
    item.setTag(tag as isize);
    item
}

/// Sends a control's changes to `action` on `target`.
fn connect(control: &objc2_app_kit::NSControl, action: Sel, target: &AnyObject) {
    // SAFETY: `target` is a `SettingsWindow`, which has every action used here.
    unsafe {
        control.setTarget(Some(target));
        control.setAction(Some(action));
    }
}

/// Asks the user to pick a picture file. `None` if they cancel.
fn choose_picture_file(mtm: MainThreadMarker) -> Option<PathBuf> {
    let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
    panel.setMessage(Some(ns_string!("Choose a picture for the pet")));
    panel.setPrompt(Some(ns_string!("Use Picture")));
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(false);
    let types: Vec<_> = FILE_TYPES
        .iter()
        .map(|kind| NSString::from_str(kind))
        .collect();
    // See `app_picker.rs` for why this older way is used.
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
    if panel.runModal() != objc2_app_kit::NSModalResponseOK {
        return None;
    }
    Some(PathBuf::from(panel.URL()?.path()?.to_string()))
}

fn fixed_width(view: &NSView, width: f64) {
    view.widthAnchor()
        .constraintEqualToConstant(width)
        .setActive(true);
}

fn as_view<T: AsRef<NSView>>(item: &T) -> &NSView {
    item.as_ref()
}

/// Whether a switch is on.
fn is_ticked(switch: &NSButton) -> bool {
    switch.state() == NSControlStateValueOn
}

/// Turns a switch on or off.
fn tick(switch: &NSButton, ticked: bool) {
    switch.setState(if ticked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
}
