//! Brings the pet to life: connects its behaviour to what's on screen. The
//! Windows twin of `mac/pet_controller.rs`.
//!
//!   mouse or timer event in `pet_window.rs`
//!   -> `PetController` here -> `logic/pet.rs`
//!   -> `redraw`, which moves the pet's window, speech bubble and sweat
//!
//! `app.rs` creates one of these, tells it what the timer is doing, and
//! which app to chase. The chase itself is run from here: aiming at the
//! app's window, and closing the app on arrival, using `app_watch.rs`.
//!
//! Windows can call back into the controller while it is calling Windows
//! (see `pet_window.rs`), so it never keeps anything borrowed while it does.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::logic::lines::{self, Mood};
use crate::logic::pet::{PET_SIZE, Pet, Point, Pose};
use crate::logic::sweat::Sweat;
use crate::logic::timer::PhaseEnded;
use crate::win::app_watch::{self, OtherApp};
use crate::win::draw::Painter;
use crate::win::pet_image::PetPicture;
use crate::win::pet_window::{MouseAction, PetEvent, PetWindow};
use crate::win::screens::Screen;
use crate::win::speech_bubble::SpeechBubble;
use crate::win::sweat_window::SweatWindow;
use crate::win::{accessibility, clock, theme};

/// Milliseconds between updates while the pet moves. Windows runs timers on
/// its clock tick, every 15.6 ms, so this gives about 60 a second. (16 would
/// just miss a tick each time, and only update half as often.)
const MOVING_INTERVAL: u32 = 15;
/// While it stands still, checking now and then is enough and saves power.
const IDLE_INTERVAL: u32 = 250;
/// How long the pet's "Break time!" announcement stays up.
const ANNOUNCEMENT_TIME: Duration = Duration::from_secs(5);
/// How often to check where the chased app's window is during a chase, in
/// case the user moves it. Looking it up costs a little, so not every frame.
const AIM_INTERVAL: Duration = Duration::from_millis(500);
/// How long the pet gloats after closing an app.
const CAUGHT_LINE_TIME: Duration = Duration::from_secs(3);

pub struct PetController {
    pet: RefCell<Pet>,
    /// The display the pet is on. Its points are measured with this
    /// display's scale (see `screens.rs`).
    screen: Cell<Screen>,
    window: PetWindow,
    bubble: SpeechBubble,
    /// The drops that fly off while it is dragged, and their window.
    sweat: RefCell<Sweat>,
    sweat_window: SweatWindow,
    /// Whether the pet is out.
    visible: Cell<bool>,
    /// Whether the repeating update is the fast one. `None` while hidden.
    fast: Cell<Option<bool>>,
    /// What is on screen now, to avoid redrawing the same thing.
    shown: Cell<Option<Pose>>,
    /// Where on the pet the mouse grabbed it, from its bottom-left corner.
    grabbed_at: Cell<Point>,
    /// Dark Mode, kept here rather than looked up for every drawing.
    dark: Cell<bool>,
    /// The app being chased, if any.
    prey: RefCell<Option<OtherApp>>,
    /// When to look for the prey's window again.
    next_aim: Cell<Duration>,
    /// The process number of the last app caught. It is left alone while it
    /// closes, which can take a moment, rather than being chased again.
    caught: Cell<Option<u32>>,
}

impl PetController {
    /// Creates the pet, hidden, showing `picture`.
    pub fn new(painter: Rc<Painter>, picture: Option<PetPicture>) -> Rc<Self> {
        let screen = Screen::main();
        // `new_cyclic` lets the window's events reach the controller that
        // owns the window. The link is `Weak`, or neither could be freed.
        Rc::new_cyclic(|controller: &Weak<Self>| {
            let controller = controller.clone();
            let on_event = move |event| {
                if let Some(controller) = controller.upgrade() {
                    controller.handle(event);
                }
            };
            Self {
                pet: RefCell::new(Pet::new(screen.area(), clock::now(), fastrand::Rng::new())),
                screen: Cell::new(screen),
                window: PetWindow::new(Rc::clone(&painter), picture, on_event),
                bubble: SpeechBubble::new(Rc::clone(&painter)),
                sweat: RefCell::new(Sweat::new(fastrand::Rng::new())),
                sweat_window: SweatWindow::new(painter),
                visible: Cell::new(false),
                fast: Cell::new(None),
                shown: Cell::new(None),
                grabbed_at: Cell::new(Point { x: 0.0, y: 0.0 }),
                dark: Cell::new(theme::apps_are_dark()),
                prey: RefCell::new(None),
                next_aim: Cell::new(Duration::ZERO),
                caught: Cell::new(None),
            }
        })
    }

    // ----- Used by app.rs -----

    /// Lets the pet out, or puts it away.
    pub fn set_visible(&self, visible: bool) {
        if self.visible.replace(visible) == visible {
            return;
        }
        let now = clock::now();
        if visible {
            // Catch up first, so it doesn't show something it said long ago.
            self.pet.borrow_mut().update(now);
            self.redraw();
            self.window.show();
        } else {
            self.window.stop_ticking();
            self.fast.set(None);
            {
                let mut pet = self.pet.borrow_mut();
                pet.put_down(now);
                // A hidden pet can't chase. `app.rs` starts it again if
                // needed once the pet is back.
                pet.cancel_chase(now);
            }
            self.prey.replace(None);
            self.shown.set(None);
            self.sweat.borrow_mut().clear();
            self.window.hide();
            self.bubble.hide();
            self.sweat_window.hide();
        }
    }

    /// Shows a different picture for the pet, such as one the user chose.
    pub fn set_picture(&self, picture: Option<PetPicture>) {
        self.window.set_picture(picture);
        // Forget what is on screen, so `redraw` draws it again.
        self.shown.set(None);
        self.redraw();
    }

    /// Tells the pet what the user is doing, so it says fitting things.
    pub fn set_mood(&self, mood: Mood) {
        self.pet.borrow_mut().set_mood(mood);
    }

    /// Makes the pet announce the end of a phase.
    pub fn announce(&self, ended: PhaseEnded) {
        self.pet
            .borrow_mut()
            .say(lines::phase_end(ended), ANNOUNCEMENT_TIME, clock::now());
        self.redraw();
    }

    /// Sets which app to chase, or `None` to call the chase off.
    ///
    /// Safe to call often: nothing changes if it is the same app as before.
    /// Ignored while the pet is hidden.
    pub fn hunt(&self, prey: Option<OtherApp>) {
        let prey = prey.filter(|_| self.visible.get());
        let pid = prey.as_ref().map(|app| app.pid);
        let chasing = self.prey.borrow().as_ref().map(|app| app.pid);
        if pid == chasing {
            return;
        }
        if pid.is_some() && pid == self.caught.get() {
            return; // Already closing. Give it a moment.
        }
        // The user moved on, so the next visit to that app counts again.
        self.caught.set(None);

        match prey {
            Some(prey) => {
                // A new chase, or a switch from one distracting app to another.
                self.prey.replace(Some(prey));
                self.aim();
            }
            None => {
                self.prey.replace(None);
                self.pet.borrow_mut().cancel_chase(clock::now());
                self.follow_display();
            }
        }
        self.redraw();
    }

    // ----- Everything else -----

    fn handle(&self, event: PetEvent) {
        match event {
            PetEvent::Mouse(action) => self.handle_mouse(action),
            PetEvent::Tick => self.tick(),
            PetEvent::ScreensChanged => self.screens_changed(),
            PetEvent::ThemeChanged => {
                self.dark.set(theme::apps_are_dark());
                self.bubble.set_dark(self.dark.get());
            }
            PetEvent::NextFrame => self.window.next_frame(),
        }
    }

    /// Called repeatedly while the pet is visible.
    fn tick(&self) {
        let now = clock::now();
        let arrived = self.pet.borrow_mut().update(now);
        self.update_sweat(now);
        if arrived {
            self.catch_prey();
        } else if now >= self.next_aim.get() {
            self.aim(); // Does nothing when not chasing.
        }
        self.redraw();
    }

    /// Points the pet at the prey's close button, starting a chase or
    /// updating where it runs to. Does nothing if there is no prey.
    fn aim(&self) {
        // Looked up first, so nothing is borrowed while Windows is asked.
        let Some(prey) = self.prey.borrow().clone() else {
            return;
        };
        // If the app has no window on screen, the pet goes for the corner
        // of the main display by the clock, where the app's tray icon is.
        let target =
            app_watch::close_button(&prey).unwrap_or_else(|| Screen::main().bottom_right());
        // Both ends of the chase are measured in the points of the display
        // the pet is on now (see `screens.rs`).
        let screen = self.screen.get();
        let area = Screen::at(target.x, target.y).area_in(screen);
        let now = clock::now();
        self.pet
            .borrow_mut()
            .chase(screen.to_points(target), area, now);
        self.next_aim.set(now + AIM_INTERVAL);
    }

    /// The pet reached the prey: close the app.
    fn catch_prey(&self) {
        let Some(prey) = self.prey.take() else {
            return;
        };
        app_watch::quit(&prey);
        self.caught.set(Some(prey.pid));
        self.pet
            .borrow_mut()
            .say(lines::CAUGHT, CAUGHT_LINE_TIME, clock::now());
        self.follow_display();
    }

    /// After a chase, the pet may have run onto another display. From then
    /// on it is measured in that display's points, and drawn at its scale.
    fn follow_display(&self) {
        let middle = self.screen.get().to_pixels(self.middle());
        if Screen::at(middle.x, middle.y) != self.screen.get() {
            self.screens_changed();
        }
    }

    /// A display was added, removed or resized: find which one the pet is
    /// on now, and keep it inside.
    fn screens_changed(&self) {
        let old = self.screen.get();
        let middle = old.to_pixels(self.middle());
        let new = Screen::at(middle.x, middle.y);
        // The display's scale may have changed, which changes what its points
        // are. Keep the pet on the same pixel: its corner in pixels, by the
        // old display's measure, then in points by the new one's.
        let corner = self.pet.borrow().pose(clock::now()).resting;
        let corner = new.to_points(old.to_pixels(corner));
        self.screen.set(new);
        self.pet.borrow_mut().relocate(corner, new.area());
        // The chased window may be on another display now, and the target
        // must be measured afresh.
        self.aim();
        // Windows may have moved the windows itself, so place them again even
        // if the pet hasn't moved.
        self.shown.set(None);
        self.redraw();
    }

    /// Lets the pet live on `screen`, measuring it in that display's points.
    fn move_to_screen(&self, screen: Screen) {
        self.screen.set(screen);
        self.pet.borrow_mut().set_area(screen.area());
    }

    /// The middle of the pet.
    fn middle(&self) -> Point {
        let corner = self.pet.borrow().pose(clock::now()).position;
        Point {
            x: corner.x + PET_SIZE / 2.0,
            y: corner.y + PET_SIZE / 2.0,
        }
    }

    fn handle_mouse(&self, action: MouseAction) {
        if !self.visible.get() {
            return;
        }
        let now = clock::now();
        // Letting go doesn't need to know where the mouse is. Done first, as
        // the drag may have ended because the screen locked, when Windows
        // won't say where the mouse is.
        if action == MouseAction::Released {
            self.pet.borrow_mut().put_down(now);
            self.redraw();
            return;
        }
        let mut cursor = POINT::default();
        // SAFETY: `cursor` is a valid place for the answer. If it fails, as
        // on a locked screen, the pet stays where it is.
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return;
        }
        match action {
            MouseAction::Pressed => {
                let mouse = self.screen.get().to_points(cursor);
                let corner = self.pet.borrow().pose(now).position;
                self.grabbed_at.set(Point {
                    x: mouse.x - corner.x,
                    y: mouse.y - corner.y,
                });
                self.pet.borrow_mut().pick_up(now);
                // Keep hearing about the mouse even when it leaves the pet.
                self.window.hold_mouse();
            }
            MouseAction::Dragged => {
                // It may have been dragged onto another display.
                let screen = Screen::at(cursor.x, cursor.y);
                let old = self.screen.get();
                if screen != old {
                    // Where it was grabbed, in the new display's points, so
                    // it stays under the mouse if the scale is different.
                    let ratio = old.scale() / screen.scale();
                    let grabbed_at = self.grabbed_at.get();
                    self.grabbed_at.set(Point {
                        x: grabbed_at.x * ratio,
                        y: grabbed_at.y * ratio,
                    });
                    self.move_to_screen(screen);
                }
                let mouse = screen.to_points(cursor);
                let grabbed_at = self.grabbed_at.get();
                self.pet.borrow_mut().drag_to(Point {
                    x: mouse.x - grabbed_at.x,
                    y: mouse.y - grabbed_at.y,
                });
            }
            MouseAction::Released => {} // Handled above.
        }
        self.redraw();
    }

    /// Moves the drops of sweat along, adding more while the pet is held.
    fn update_sweat(&self, now: Duration) {
        // Left out if "Animation effects" is off in Windows' settings.
        let struggling = self.pet.borrow().is_held() && !accessibility::reduce_motion();
        self.sweat.borrow_mut().update(struggling, now);
    }

    /// Makes the screen match the pet. Call after anything changes.
    fn redraw(&self) {
        if !self.visible.get() {
            return;
        }
        let now = clock::now();
        let screen = self.screen.get();
        let (pose, moving) = {
            let pet = self.pet.borrow();
            (pet.pose(now), pet.is_moving())
        };
        if self.shown.replace(Some(pose)) != Some(pose) {
            self.window.set_pose(pose, screen);
            self.bubble
                .update(pose.speech, pose.resting, screen, self.dark.get(), now);
        } else {
            self.bubble.animate(now, screen);
        }
        // Copied, so nothing is borrowed while the window is drawn.
        let drops = self.sweat.borrow().drops().to_vec();
        self.sweat_window.update(&drops, pose.resting, screen);

        // Let the last drops fall and the bubble rise smoothly, even once
        // the pet stands still.
        let fast = moving || !drops.is_empty() || self.bubble.is_rising();
        if self.fast.replace(Some(fast)) != Some(fast) {
            let interval = if fast { MOVING_INTERVAL } else { IDLE_INTERVAL };
            self.window.start_ticking(interval);
        }
    }
}
