//! Starts the Windows app and connects the timer logic to what's on screen.
//! The Windows twin of `mac/app.rs`.
//!
//! How a click travels through the app:
//!   button in `timer_window.rs`, or menu item in `tray.rs`
//!   -> `handle` here, as a `Command` -> `logic/timer.rs`
//!   -> `refresh`, which updates the window, tray icon and pet to match.
//!
//! The pet lives in `pet_controller.rs`. This file tells it what the timer
//! is doing, whether it should be out, and when to chase the app in front
//! (`update_hunt`). It also saves changes from the Settings window and puts
//! them into effect (`apply_settings`).
//!
//! Time spent focusing goes from the timer to the focus log, which is saved
//! about once a minute and whenever focusing stops (`record_focus`). The
//! Stats window shows the log, and is brought up to date as it changes
//! (`update_stats`).

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GA_ROOT, GetAncestor, GetMessageW, IsDialogMessageW, KillTimer, MSG,
    PostQuitMessage, SetTimer, TranslateMessage,
};

use crate::logic::focus_log::FocusLog;
use crate::logic::lines::Mood;
use crate::logic::settings::{ChaseApps, Settings};
use crate::logic::timer::{Phase, PomodoroTimer, TimerConfig};
use crate::win::draw::Painter;
use crate::win::pet_controller::PetController;
use crate::win::pet_image::PetPicture;
use crate::win::settings_window::SettingsWindow;
use crate::win::stats_window::StatsWindow;
use crate::win::timer_window::{self, TimerWindow, View};
use crate::win::tray::{Shown, Tray};
use crate::win::{app_watch, clock, files, sound};

/// Milliseconds between updates of the countdown. Shorter than a second so
/// the display never visibly skips a number.
const COUNTDOWN_INTERVAL: u32 = 250;

/// How often the focus log is saved during a session. If the app crashes, at
/// most this much is lost.
const FOCUS_SAVE_INTERVAL: Duration = Duration::from_secs(60);

/// Something the user asked for, from a button or the tray icon's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    StartOrPause,
    Skip,
    Reset,
    /// Lets the pet out or puts it away, until the app is restarted.
    TogglePet,
    ShowTimer,
    ShowSettings,
    ShowStats,
    Quit,
}

/// Everything the app needs to remember while it runs.
///
/// Windows calls back into the app from many places, so values that change
/// are wrapped in a `RefCell`, which allows changing them safely.
struct App {
    /// Changed by the Settings window.
    settings: RefCell<Settings>,
    timer: RefCell<PomodoroTimer>,
    /// How much the user focused each day.
    focus_log: RefCell<FocusLog>,
    /// When to save it next, if the session is still going.
    next_focus_save: Cell<Duration>,
    window: Rc<TimerWindow>,
    tray: Rc<Tray>,
    pet: Rc<PetController>,
    /// Made the first time it is opened.
    settings_window: OnceCell<Rc<SettingsWindow>>,
    /// The same.
    stats_window: OnceCell<Rc<StatsWindow>>,
    painter: Rc<Painter>,
    /// Whether the user wants the pet out before a focus session starts.
    /// During sessions and breaks it is out regardless.
    pet_wanted: Cell<bool>,
    /// The repeating update's number. Only exists while the timer is running.
    ticker: Cell<Option<usize>>,
}

thread_local! {
    /// The one copy of the app. Windows sends every message to the thread
    /// that made the window, so it all happens on this one thread.
    static APP: OnceCell<App> = const { OnceCell::new() };
}

/// Runs `action` with the app, once it has started.
fn with_app(action: impl FnOnce(&App)) {
    APP.with(|app| {
        if let Some(app) = app.get() {
            action(app);
        }
    });
}

/// Does what the user asked. Called by the window and the tray icon.
pub fn handle(command: Command) {
    with_app(|app| app.handle(command));
}

/// Saves new settings from the Settings window and puts them into effect.
pub fn apply_settings(new: &Settings) {
    with_app(|app| app.apply_settings(new));
}

/// Gives the Stats window the latest numbers, if it has been opened. Called
/// by the window itself when the user comes back to it, and at midnight.
pub fn update_stats() {
    with_app(App::update_stats);
}

/// Starts the app and keeps it running until the user quits.
pub fn run() {
    // Draw sharply at every screen's own scale, instead of letting Windows
    // blur an enlarged copy. Must come before any window is made.
    // SAFETY: a plain call with a valid setting.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // COM is Windows' system for sharing objects between programs. The
    // screen reader support in `accessibility.rs` needs it.
    // SAFETY: a plain call, made once, before anything uses COM.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };

    // Opening the app again shows the copy that's already running.
    if timer_window::show_running_copy() {
        return;
    }

    let painter = match Painter::new() {
        Ok(painter) => Rc::new(painter),
        Err(error) => {
            eprintln!("Sturdy+ can't draw on this PC: {error}");
            return;
        }
    };
    let settings = load_settings();
    let picture = PetPicture::load(&settings);
    let app = App {
        timer: RefCell::new(PomodoroTimer::new(timer_config(&settings))),
        pet_wanted: Cell::new(settings.show_pet),
        settings: RefCell::new(settings),
        focus_log: RefCell::new(FocusLog::default()),
        next_focus_save: Cell::new(Duration::ZERO),
        window: TimerWindow::new(Rc::clone(&painter)),
        tray: Tray::new(Rc::clone(&painter)),
        pet: PetController::new(Rc::clone(&painter), picture),
        settings_window: OnceCell::new(),
        stats_window: OnceCell::new(),
        painter,
        ticker: Cell::new(None),
    };
    APP.with(|cell| {
        let _ = cell.set(app);
    });
    app_watch::on_front_app_changed(front_app_changed);
    with_app(|app| {
        app.refresh(clock::now());
        app.window.show();
    });
    message_loop();
}

/// The user switched to another app, which might be a distracting one.
fn front_app_changed() {
    with_app(App::update_hunt);
}

/// Hands each message from Windows to the window it's for, until `Quit`.
fn message_loop() {
    let mut message = MSG::default();
    // SAFETY: `message` is a valid place for Windows to write each message.
    // `GetMessageW` returns 0 when it's time to quit, and -1 on an error.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            // In the timer, Settings and Stats windows, this lets Tab move between
            // the controls and Enter press them, as in a dialog box.
            let window = GetAncestor(message.hwnd, GA_ROOT);
            let handled = is_dialog(window) && IsDialogMessageW(window, &message).as_bool();
            if !handled {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

/// Whether `window` is one of the app's windows with controls in it, as
/// opposed to the tray icon's or the pet's.
fn is_dialog(window: HWND) -> bool {
    let mut found = false;
    with_app(|app| {
        found = window == app.window.hwnd()
            || app
                .settings_window
                .get()
                .is_some_and(|settings| settings.hwnd() == window)
            || app
                .stats_window
                .get()
                .is_some_and(|stats| stats.hwnd() == window);
    });
    found && !window.is_invalid()
}

impl App {
    fn handle(&self, command: Command) {
        let now = clock::now();
        match command {
            Command::StartOrPause => {
                // If time ran out since the last screen update, the button
                // still said "Pause", so pause instead of starting the next
                // phase.
                let just_ended = self.end_phase_if_due(now);
                let mut timer = self.timer.borrow_mut();
                if just_ended || timer.is_running() {
                    timer.pause(now);
                } else {
                    timer.start(now);
                }
            }
            Command::Skip => self.timer.borrow_mut().skip(now),
            Command::TogglePet => {
                // Ignored while the pet insists on being out.
                if self.timer.borrow().pet_can_hide() {
                    self.pet_wanted.set(!self.pet_wanted.get());
                }
            }
            Command::Reset => {
                // Count a session that ran out just before the click.
                self.end_phase_if_due(now);
                self.timer.borrow_mut().reset(now);
            }
            Command::ShowTimer => {
                self.window.show();
                return;
            }
            Command::ShowSettings => {
                let window = self.settings_window.get_or_init(|| {
                    let settings = self.settings.borrow().clone();
                    SettingsWindow::new(Rc::clone(&self.painter), settings)
                });
                window.show();
                return;
            }
            Command::ShowStats => {
                let window = self
                    .stats_window
                    .get_or_init(|| StatsWindow::new(Rc::clone(&self.painter)));
                self.update_stats();
                window.show();
                return;
            }
            Command::Quit => {
                self.quit(now);
                return;
            }
        }
        self.refresh(now);
    }

    /// Saves what needs saving, removes the tray icon and ends the app.
    fn quit(&self, now: Duration) {
        self.timer.borrow_mut().tick(now);
        self.record_focus();
        self.write_focus_log(now);
        self.stop_ticker();
        self.tray.remove();
        // SAFETY: a plain call. The message loop in `run` ends when it sees
        // the quit message.
        unsafe { PostQuitMessage(0) };
    }

    /// Moves to the next phase if time has run out. If so, plays the sound if
    /// it is turned on, and the pet announces it. Returns whether it ended.
    fn end_phase_if_due(&self, now: Duration) -> bool {
        let ended = self.timer.borrow_mut().tick(now);
        if let Some(ended) = ended {
            if self.settings.borrow().sound {
                sound::play_phase_end(ended);
            }
            self.pet.announce(ended);
        }
        ended.is_some()
    }

    /// Moves newly counted focus time from the timer to the log. Returns
    /// whether there was any.
    fn record_focus(&self) -> bool {
        let spans = self.timer.borrow_mut().take_focus();
        let mut log = self.focus_log.borrow_mut();
        for span in &spans {
            log.add(clock::local_time(span.ended_at), span.length, span.finished);
        }
        !spans.is_empty()
    }

    fn write_focus_log(&self, now: Duration) {
        // If it fails, it is tried again at the next save.
        self.next_focus_save.set(now + FOCUS_SAVE_INTERVAL);
        // 10-second test sessions don't belong in anyone's stats.
        if is_fast_test() {
            return;
        }
        if let Some(path) = files::focus_log_path()
            && let Err(error) = self.focus_log.borrow_mut().save(&path)
        {
            eprintln!("Could not save the focus log to {path:?}: {error}");
        }
    }

    /// Makes everything on screen match the timer. Call after any change.
    fn refresh(&self, now: Duration) {
        let focusing = {
            let timer = self.timer.borrow();
            timer.phase() == Phase::Focus && timer.is_running()
        };
        let just_stopped = self.record_focus() && !focusing;
        if just_stopped || now >= self.next_focus_save.get() {
            self.write_focus_log(now);
            // Only while it's open: it catches up when shown again.
            if self.stats_window.get().is_some_and(|stats| stats.is_visible()) {
                self.update_stats();
            }
        }

        // Let go of the timer before updating the screen (see `Shown::of`).
        let (view, shown, running, mood, pet_visible) = {
            let timer = self.timer.borrow();
            let pet_visible = !timer.pet_can_hide() || self.pet_wanted.get();
            (
                View::of(&timer, pet_visible, now),
                Shown::of(&timer, pet_visible, now),
                timer.is_running(),
                mood(&timer),
                pet_visible,
            )
        };
        self.pet.set_mood(mood);
        self.pet.set_visible(pet_visible);
        self.window.update(view);
        self.tray.update(shown);
        // Starting or pausing the timer can change whether the pet may chase.
        self.update_hunt();

        // Only keep updating while there is a countdown to show.
        if !running {
            self.stop_ticker();
        } else if self.ticker.get().is_none() {
            // SAFETY: `on_tick` matches what Windows expects. With no window
            // given, Windows picks the timer's number and returns it.
            let id = unsafe { SetTimer(None, 0, COUNTDOWN_INTERVAL, Some(on_tick)) };
            if id != 0 {
                self.ticker.set(Some(id));
            }
        }
    }

    /// Gives the Stats window the latest numbers, if it has been opened.
    fn update_stats(&self) {
        let Some(window) = self.stats_window.get() else {
            return;
        };
        let Some(path) = files::focus_log_path() else {
            return;
        };
        // Read first, so the log isn't borrowed while the window changes.
        let history = self.focus_log.borrow().history(&path);
        window.update(history, clock::local_time(clock::now()).day);
    }

    /// Sends the pet after the app in front if it is on the hostile list
    /// and chasing is allowed right now. Otherwise calls any chase off.
    fn update_hunt(&self) {
        let settings = self.settings.borrow();
        let allowed = match settings.chase_apps {
            ChaseApps::Always => true,
            ChaseApps::DuringFocus => {
                let timer = self.timer.borrow();
                timer.phase() == Phase::Focus && timer.is_running()
            }
        };
        let prey =
            app_watch::front_app().filter(|app| allowed && settings.is_hostile(&app.program));
        // Let go before the pet acts, as that calls into Windows.
        drop(settings);
        self.pet.hunt(prey);
    }

    /// Saves new settings from the Settings window and puts them into effect.
    fn apply_settings(&self, new: &Settings) {
        if let Some(path) = files::settings_path()
            && let Err(error) = new.save(&path)
        {
            eprintln!("Could not save settings to {path:?}: {error}");
        }
        let old = self.settings.replace(new.clone());
        // A phase already under way keeps its length; see `set_config`.
        self.timer.borrow_mut().set_config(timer_config(new));
        // The switch takes over from any choice made with the pet button.
        if new.show_pet != old.show_pet {
            self.pet_wanted.set(new.show_pet);
        }
        if new.pet_picture != old.pet_picture || new.pet_faces != old.pet_faces {
            self.pet.set_picture(PetPicture::load(new));
        }
        // Lets the pet out or puts it away if that changed, updates the
        // progress shown, and checks again whether it should chase the app
        // in front.
        self.refresh(clock::now());
    }

    fn stop_ticker(&self) {
        if let Some(id) = self.ticker.take() {
            // SAFETY: `id` came from `SetTimer` and hasn't been stopped yet.
            let _ = unsafe { KillTimer(None, id) };
        }
    }
}

/// Called by Windows four times a second while the timer runs.
extern "system" fn on_tick(_window: HWND, _message: u32, _id: usize, _time: u32) {
    with_app(|app| {
        let now = clock::now();
        app.end_phase_if_due(now);
        app.refresh(now);
    });
}

/// What the user is doing, according to the timer, so the pet says
/// fitting things.
fn mood(timer: &PomodoroTimer) -> Mood {
    match timer.phase() {
        Phase::Focus if timer.is_running() => Mood::Working,
        Phase::Focus => Mood::Waiting,
        // Even before Start is pressed: it has just announced the break.
        Phase::ShortBreak | Phase::LongBreak => Mood::Resting,
    }
}

/// Reads the user's settings from their file, creating it the first time.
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
