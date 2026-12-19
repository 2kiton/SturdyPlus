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
//!
//! Time spent focusing goes from the timer to the focus log, which is saved
//! about once a minute and whenever focusing stops (`record_focus`).

use std::cell::{Cell, OnceCell, RefCell};
use std::time::Duration;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSTimer};

use crate::logic::focus_log::FocusLog;
use crate::logic::lines::Mood;
use crate::logic::settings::{ChaseApps, Settings};
use crate::logic::timer::{Phase, PomodoroTimer, TimerConfig};
use crate::mac::menu_bar::MenuBar;
use crate::mac::pet_controller::PetController;
use crate::mac::pet_image::PetPicture;
use crate::mac::settings_window::SettingsWindow;
use crate::mac::stats_window::StatsWindow;
use crate::mac::ticker::Ticker;
use crate::mac::timer_window::TimerWindow;
use crate::mac::{app_watch, clock, files, main_menu, sound};

/// Seconds between updates of the countdown. Shorter than a second so the
/// display never visibly skips a number.
const COUNTDOWN_INTERVAL: f64 = 0.25;

/// How often the focus log is saved during a session. If the app crashes, at
/// most this much is lost.
const FOCUS_SAVE_INTERVAL: Duration = Duration::from_secs(60);

/// Everything the app needs to remember while it runs.
///
/// macOS only gives us shared access to this, so values that change are
/// wrapped in a `RefCell`, which allows changing them safely.
pub struct AppState {
    /// Changed by the Settings window.
    settings: RefCell<Settings>,
    timer: RefCell<PomodoroTimer>,
    /// How much the user focused each day.
    focus_log: RefCell<FocusLog>,
    /// When to save it next, if the session is still going.
    next_focus_save: Cell<Duration>,
    /// These three are empty until macOS says the app has finished launching.
    window: OnceCell<TimerWindow>,
    menu_bar: OnceCell<MenuBar>,
    pet: OnceCell<Retained<PetController>>,
    /// Whether the user wants the pet out before a focus session starts.
    /// Begins as the setting for this; the timer window's button and the menu
    /// bar can change it until the app is restarted.
    pet_wanted: Cell<bool>,
    /// Built the first time it is opened.
    settings_window: OnceCell<Retained<SettingsWindow>>,
    /// The same.
    stats_window: OnceCell<Retained<StatsWindow>>,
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
            let delegate = Weak::new(self);
            clock::on_new_day(move || {
                if let Some(delegate) = delegate.load() {
                    delegate.update_stats();
                }
            });
            self.refresh(clock::now());
            self.show_window();
        }

        /// The user came back to the app. The Stats window isn't kept up to
        /// date while the app is hidden, so catch up.
        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _notification: &NSNotification) {
            self.update_stats();
        }

        /// Clicking the Dock icon brings the window back after it was closed.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _has_windows: bool) -> bool {
            self.show_window();
            false // We handled it, so macOS doesn't need to do anything.
        }

        /// The app is about to quit: save the focus time since the last save.
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            let now = clock::now();
            self.ivars().timer.borrow_mut().tick(now);
            self.record_focus();
            self.save_focus(now);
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
            self.ivars().timer.borrow_mut().reset(now);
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

        #[unsafe(method(showStats:))]
        fn show_stats(&self, _sender: Option<&AnyObject>) {
            let window = self
                .ivars()
                .stats_window
                .get_or_init(|| StatsWindow::new(self.mtm()));
            self.update_stats();
            window.show();
        }

        /// Lets the pet out or puts it away, until the app is restarted.
        /// Does nothing while the pet insists on being out.
        #[unsafe(method(togglePet:))]
        fn toggle_pet(&self, _sender: Option<&AnyObject>) {
            if self.ivars().timer.borrow().pet_can_hide() {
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
            focus_log: RefCell::new(FocusLog::default()),
            next_focus_save: Cell::new(Duration::ZERO),
            window: OnceCell::new(),
            menu_bar: OnceCell::new(),
            pet: OnceCell::new(),
            settings_window: OnceCell::new(),
            stats_window: OnceCell::new(),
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

    /// Moves newly counted focus time from the timer to the log. Returns
    /// whether there was any.
    fn record_focus(&self) -> bool {
        let spans = self.ivars().timer.borrow_mut().take_focus();
        let mut log = self.ivars().focus_log.borrow_mut();
        for span in &spans {
            log.add(clock::local_time(span.ended_at), span.length, span.finished);
        }
        !spans.is_empty()
    }

    /// Gives the Stats window the latest numbers, if it has been opened.
    fn update_stats(&self) {
        if let Some(window) = self.ivars().stats_window.get()
            && let Some(path) = files::focus_log_path()
        {
            let history = self.ivars().focus_log.borrow().history(&path);
            window.update(history, clock::local_time(clock::now()).day);
        }
    }

    /// Saves the focus log, if there is anything new in it, and brings the
    /// Stats window up to date if it is open.
    fn save_focus(&self, now: Duration) {
        self.write_focus_log(now);
        let stats = self.ivars().stats_window.get();
        if stats.is_some_and(|window| window.is_visible()) {
            self.update_stats();
        }
    }

    fn write_focus_log(&self, now: Duration) {
        // If it fails, it is tried again at the next save.
        self.ivars().next_focus_save.set(now + FOCUS_SAVE_INTERVAL);
        // 10-second test sessions don't belong in anyone's stats.
        if is_fast_test() {
            return;
        }
        if let Some(path) = files::focus_log_path()
            && let Err(error) = self.ivars().focus_log.borrow_mut().save(&path)
        {
            eprintln!("Could not save the focus log to {path:?}: {error}");
        }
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
        let focused = self.record_focus();
        let just_stopped = focused && mood != Mood::Working;
        if just_stopped || now >= self.ivars().next_focus_save.get() {
            self.save_focus(now);
        }
        let timer = self.ivars().timer.borrow();
        // Before the window and menu bar, which show whether the pet is out.
        let pet_visible = !timer.pet_can_hide() || self.ivars().pet_wanted.get();
        if let Some(pet) = self.ivars().pet.get() {
            pet.set_mood(mood);
            pet.set_visible(pet_visible);
        }
        if let Some(window) = self.ivars().window.get() {
            window.update(&timer, pet_visible, now);
        }
        if let Some(menu_bar) = self.ivars().menu_bar.get() {
            menu_bar.update(&timer, pet_visible, now, self.mtm());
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
        // The switch takes over from any choice made with the pet button.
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
/// the delegate, in `will_terminate`.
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

/// For testing, `STURDY_FAST=1 cargo run` makes every phase 10 seconds long.
/// This only works in development builds, never in the released app.
fn is_fast_test() -> bool {
    cfg!(debug_assertions) && std::env::var_os("STURDY_FAST").is_some()
}

/// The timer's part of the settings.
fn timer_config(settings: &Settings) -> TimerConfig {
    let mut config = settings.timer_config();
    if is_fast_test() {
        let ten_seconds = Duration::from_secs(10);
        config.focus = ten_seconds;
        config.short_break = ten_seconds;
        config.long_break = ten_seconds;
    }
    config
}
