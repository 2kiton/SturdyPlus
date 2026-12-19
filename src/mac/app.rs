//! Starts the macOS app and connects the timer logic to what's on screen.
//!
//! How a click travels through the app:
//!   button in `timer_window.rs`, or menu item in `menu_bar.rs`
//!   -> `AppDelegate` here -> `logic/timer.rs`
//!   -> `refresh`, which updates the window and menu bar to match.
//!
//! It also decides when the pet chases the app in front (`update_hunt`),
//! checking again whenever the user switches apps or the timer changes, and
//! puts changes from the Settings window into effect (`apply_settings`).

use std::cell::{Cell, OnceCell, RefCell};
use std::time::Duration;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSTimer};

use crate::logic::lines::Mood;
use crate::logic::settings::{ChaseApps, Settings};
use crate::logic::timer::{Phase, PomodoroTimer, TimerConfig};
use crate::mac::menu_bar::MenuBar;
use crate::mac::pet_controller::PetController;
use crate::mac::pet_image::PetPicture;
use crate::mac::settings_window::SettingsWindow;
use crate::mac::ticker::Ticker;
use crate::mac::timer_window::TimerWindow;
use crate::mac::{app_watch, clock, files, main_menu, sound};

/// Seconds between updates of the countdown. Shorter than a second so the
/// display never visibly skips a number.
const COUNTDOWN_INTERVAL: f64 = 0.25;

/// Everything the app needs to remember while it runs.
///
/// macOS only gives us shared access to this, so values that change are
/// wrapped in a `RefCell`, which allows changing them safely.
pub struct AppState {
    /// Changed by the Settings window.
    settings: RefCell<Settings>,
    timer: RefCell<PomodoroTimer>,
    /// These three are empty until macOS says the app has finished launching.
    window: OnceCell<TimerWindow>,
    menu_bar: OnceCell<MenuBar>,
    pet: OnceCell<Retained<PetController>>,
    /// Whether the user wants the pet out while the timer is waiting. Starts
    /// as the setting for this; the menu bar can change it until the app is
    /// restarted.
    pet_wanted: Cell<bool>,
    /// Built the first time it is opened.
    settings_window: OnceCell<Retained<SettingsWindow>>,
    /// The repeating update. Only exists while the timer is running.
    ticker: RefCell<Option<Ticker>>,
}

define_class!(
    /// The object macOS notifies about app events and button clicks.
    // SAFETY: NSObject has no special rules for subclasses, and this type
    // has no custom clean-up code.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppState]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    // Events sent by macOS.
    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            self.ivars()
                .menu_bar
                .get_or_init(|| MenuBar::new(self, self.mtm()));
            self.ivars()
                .window
                .get_or_init(|| TimerWindow::new(self, self.mtm()));
            let pet = self
                .ivars()
                .pet
                .get_or_init(|| PetController::new(self.mtm()));
            {
                let settings = self.ivars().settings.borrow();
                pet.set_picture(PetPicture::load(&settings));
            }
            // SAFETY: `frontAppChanged:` is defined below and accepts a
            // notification. This delegate lives until the app quits.
            unsafe { app_watch::on_front_app_changed(self, sel!(frontAppChanged:)) };
            self.refresh(clock::now());
            self.show_window();
        }

        /// Clicking the Dock icon brings the window back after it was closed.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _has_windows: bool) -> bool {
            self.show_window();
            false // We handled it, so macOS doesn't need to do anything.
        }

        /// A display was added, removed or resized.
        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn did_change_screens(&self, _notification: &NSNotification) {
            if let Some(pet) = self.ivars().pet.get() {
                pet.screens_changed();
            }
        }
    }

    // Our own events: clicks and the repeating update. The names in
    // `method(...)` are how the window and menu bar refer to them.
    impl AppDelegate {
        #[unsafe(method(startOrPause:))]
        fn start_or_pause(&self, _sender: Option<&AnyObject>) {
            let now = clock::now();
            // If time ran out since the last screen update, the button still
            // said "Pause", so pause instead of starting the next phase. (If
            // the screen updates while the mouse is held down, the click acts
            // on the new phase. That is rare and harmless.)
            let just_ended = self.end_phase_if_due(now);
            {
                let mut timer = self.ivars().timer.borrow_mut();
                if just_ended || timer.is_running() {
                    timer.pause(now);
                } else {
                    timer.start(now);
                }
            }
            self.refresh(now);
        }

        #[unsafe(method(skipPhase:))]
        fn skip_phase(&self, _sender: Option<&AnyObject>) {
            let now = clock::now();
            self.ivars().timer.borrow_mut().skip(now);
            self.refresh(now);
        }

        #[unsafe(method(resetPhase:))]
        fn reset_phase(&self, _sender: Option<&AnyObject>) {
            let now = clock::now();
            // Count a session that ran out just before the click.
            self.end_phase_if_due(now);
            self.ivars().timer.borrow_mut().reset();
            self.refresh(now);
        }

        #[unsafe(method(showTimer:))]
        fn show_timer(&self, _sender: Option<&AnyObject>) {
            self.show_window();
        }

        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _sender: Option<&AnyObject>) {
            let window = self.ivars().settings_window.get_or_init(|| {
                // The window holds a `Weak` link back, as this delegate
                // owns the window. See `pet_controller.rs` for why.
                let delegate = Weak::new(self);
                let on_change = move |settings: &Settings| {
                    if let Some(delegate) = delegate.load() {
                        delegate.apply_settings(settings);
                    }
                };
                let settings = self.ivars().settings.borrow().clone();
                SettingsWindow::new(settings, on_change, self.mtm())
            });
            window.show();
        }

        /// Lets the pet out or puts it away, until the app is restarted.
        /// Does nothing while the pet insists on being out.
        #[unsafe(method(togglePet:))]
        fn toggle_pet(&self, _sender: Option<&AnyObject>) {
            if self.mood().pet_can_hide() {
                let wanted = &self.ivars().pet_wanted;
                wanted.set(!wanted.get());
            }
            self.refresh(clock::now());
        }

        /// The user switched to another app, which might be a distracting one.
        #[unsafe(method(frontAppChanged:))]
        fn front_app_changed(&self, _notification: &NSNotification) {
            self.update_hunt();
        }

        /// Called by `ticker.rs` four times a second while the timer runs.
        #[unsafe(method(update:))]
        fn update(&self, _timer: &NSTimer) {
            let now = clock::now();
            self.end_phase_if_due(now);
            self.refresh(now);
        }
    }
);

impl AppDelegate {
    fn new(settings: Settings, mtm: MainThreadMarker) -> Retained<Self> {
        let timer = PomodoroTimer::new(timer_config(&settings));
        let this = Self::alloc(mtm).set_ivars(AppState {
            pet_wanted: Cell::new(settings.show_pet),
            settings: RefCell::new(settings),
            timer: RefCell::new(timer),
            window: OnceCell::new(),
            menu_bar: OnceCell::new(),
            pet: OnceCell::new(),
            settings_window: OnceCell::new(),
            ticker: RefCell::new(None),
        });
        // SAFETY: calls NSObject's normal `init`.
        unsafe { msg_send![super(this), init] }
    }

    /// Brings the timer window to the front, even from another app.
    fn show_window(&self) {
        if let Some(window) = self.ivars().window.get() {
            window.show();
            NSApplication::sharedApplication(self.mtm()).activate();
        }
    }

    /// Moves to the next phase if time has run out. If so, plays the sound if
    /// it is turned on, and the pet announces it. Returns whether it ended.
    fn end_phase_if_due(&self, now: Duration) -> bool {
        let ended = self.ivars().timer.borrow_mut().tick(now);
        if let Some(ended) = ended {
            if self.ivars().settings.borrow().sound {
                sound::play_phase_end(ended);
            }
            if let Some(pet) = self.ivars().pet.get() {
                pet.announce(ended);
            }
        }
        ended.is_some()
    }

    /// What the user is doing, according to the timer.
    fn mood(&self) -> Mood {
        let timer = self.ivars().timer.borrow();
        match timer.phase() {
            Phase::Focus if timer.is_running() => Mood::Working,
            Phase::Focus => Mood::Waiting,
            // Even before Start is pressed: it has just announced the break.
            Phase::ShortBreak | Phase::LongBreak => Mood::Resting,
        }
    }

    /// Makes everything on screen match the timer. Call after any change.
    fn refresh(&self, now: Duration) {
        let mood = self.mood();
        // Before the menu bar, which shows whether the pet is out.
        if let Some(pet) = self.ivars().pet.get() {
            pet.set_mood(mood);
            pet.set_visible(!mood.pet_can_hide() || self.ivars().pet_wanted.get());
        }
        let timer = self.ivars().timer.borrow();
        if let Some(window) = self.ivars().window.get() {
            window.update(&timer, now);
        }
        if let Some(menu_bar) = self.ivars().menu_bar.get() {
            let pet_visible = self.ivars().pet.get().is_some_and(|pet| pet.is_visible());
            menu_bar.update(&timer, pet_visible, mood.pet_can_hide(), now, self.mtm());
        }
        // Starting or pausing the timer can change whether the pet may chase.
        self.update_hunt();

        // Only keep updating while there is a countdown to show.
        let mut ticker = self.ivars().ticker.borrow_mut();
        if !timer.is_running() {
            *ticker = None; // Dropping the ticker stops it.
        } else if ticker.is_none() {
            // SAFETY: `update:` is defined above and accepts an NSTimer.
            let countdown = unsafe { Ticker::start(self, sel!(update:), COUNTDOWN_INTERVAL) };
            *ticker = Some(countdown.keep_punctual("Pomodoro countdown is running"));
        }
    }

    /// Sends the pet after the app in front if it is on the hostile list
    /// and chasing is allowed right now. Otherwise calls any chase off.
    fn update_hunt(&self) {
        let Some(pet) = self.ivars().pet.get() else {
            return;
        };
        let settings = self.ivars().settings.borrow();
        let allowed = match settings.chase_apps {
            ChaseApps::Always => true,
            ChaseApps::DuringFocus => {
                let timer = self.ivars().timer.borrow();
                timer.phase() == Phase::Focus && timer.is_running()
            }
        };
        let prey =
            app_watch::front_app().filter(|app| allowed && settings.is_hostile(&app.bundle_id));
        drop(settings);
        pet.hunt(prey);
    }

    /// Saves new settings from the Settings window and puts them into effect.
    fn apply_settings(&self, new: &Settings) {
        if let Some(path) = files::settings_path()
            && let Err(error) = new.save(&path)
        {
            eprintln!("Could not save settings to {path:?}: {error}");
        }

        let old = self.ivars().settings.replace(new.clone());
        // A phase already under way keeps its length; see `set_config`.
        self.ivars()
            .timer
            .borrow_mut()
            .set_config(timer_config(new));
        // The switch takes over from any choice made in the menu bar.
        if new.show_pet != old.show_pet {
            self.ivars().pet_wanted.set(new.show_pet);
        }
        if let Some(pet) = self.ivars().pet.get()
            && (new.pet_picture != old.pet_picture || new.pet_faces != old.pet_faces)
        {
            pet.set_picture(PetPicture::load(new));
        }
        // Lets the pet out or puts it away if that changed, and checks again
        // whether it should chase the app in front.
        self.refresh(clock::now());
    }
}

/// Starts the app and keeps it running.
///
/// Quitting ends the whole program from inside `app.run()`, so code placed
/// after that line never runs. Anything that must happen on quit belongs in
/// the delegate, in a method for `applicationWillTerminate:`.
pub fn run() {
    let mtm = MainThreadMarker::new().expect("the app must start on the main thread");
    let app = NSApplication::sharedApplication(mtm);

    // "Regular" means a normal app with a Dock icon and menus.
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    main_menu::install(&app, mtm);

    // macOS doesn't keep the delegate alive for us. This variable does, as
    // `app.run()` below doesn't return while the app is open.
    let delegate = AppDelegate::new(load_settings(), mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    app.run();
}

/// Reads the user's settings from their file.
fn load_settings() -> Settings {
    match files::settings_path() {
        Some(path) => Settings::load_or_create(&path),
        None => Settings::default(),
    }
}

/// The timer's part of the settings.
///
/// For testing, `STURDY_FAST=1 cargo run` makes every phase 10 seconds long.
/// This only works in development builds, never in the released app.
fn timer_config(settings: &Settings) -> TimerConfig {
    let mut config = settings.timer_config();
    if cfg!(debug_assertions) && std::env::var_os("STURDY_FAST").is_some() {
        let ten_seconds = Duration::from_secs(10);
        config.focus = ten_seconds;
        config.short_break = ten_seconds;
        config.long_break = ten_seconds;
    }
    config
}
