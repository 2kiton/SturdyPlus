//! Brings the pet to life: connects its behaviour to what's on screen.
//!
//!   mouse in `pet_panel.rs`, or the passing of time
//!   -> `PetController` here -> `logic/pet.rs`
//!   -> `redraw`, which moves the pet's window, speech bubble and sweat
//!
//! `app.rs` creates one of these, tells it what the timer is doing, and
//! which app to chase. The chase itself is run from here: aiming at the
//! app's window, and closing the app on arrival, using `app_watch.rs`.

use std::cell::{Cell, OnceCell, RefCell};
use std::time::Duration;

use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSEvent, NSWorkspace};
use objc2_foundation::{NSObject, NSTimer};

use crate::logic::lines::{self, Mood};
use crate::logic::pet::{PET_SIZE, Pet, Point, Pose};
use crate::logic::sweat::Sweat;
use crate::logic::timer::PhaseEnded;
use crate::mac::app_watch::{self, OtherApp};
use crate::mac::pet_image::PetPicture;
use crate::mac::pet_panel::{MouseAction, PetPanel};
use crate::mac::speech_bubble::SpeechBubble;
use crate::mac::sweat_panel::SweatPanel;
use crate::mac::ticker::Ticker;
use crate::mac::{clock, screens};

/// Seconds between updates while the pet moves: 60 a second looks smooth.
const MOVING_INTERVAL: f64 = 1.0 / 60.0;
/// While it stands still, checking now and then is enough and saves power.
const IDLE_INTERVAL: f64 = 0.25;
/// How long the pet's "Break time!" announcement stays up.
const ANNOUNCEMENT_TIME: Duration = Duration::from_secs(5);
/// How often to check where the chased app's window is during a chase, in
/// case the user moves it. Looking it up costs a little, so not every frame.
const AIM_INTERVAL: Duration = Duration::from_millis(500);
/// How long the pet gloats after closing an app.
const CAUGHT_LINE_TIME: Duration = Duration::from_secs(3);

pub struct PetState {
    pet: RefCell<Pet>,
    /// Set straight after the controller is created, as it needs to refer
    /// back to it.
    panel: OnceCell<PetPanel>,
    bubble: SpeechBubble,
    /// The drops that fly off while it is dragged, and their window.
    sweat: RefCell<Sweat>,
    sweat_panel: SweatPanel,
    /// The repeating update, and whether it is the fast one. `None` while the
    /// pet is hidden.
    ticker: RefCell<Option<(Ticker, bool)>>,
    /// What is on screen now, to avoid redrawing the same thing.
    shown: Cell<Option<Pose>>,
    /// Where on the pet the mouse grabbed it, from its bottom-left corner.
    grabbed_at: Cell<Point>,
    /// The app being chased, if any.
    prey: RefCell<Option<OtherApp>>,
    /// When to look for the prey's window again.
    next_aim: Cell<Duration>,
    /// The process number of the last app caught. It is left alone while it
    /// closes, which can take a moment, rather than being chased again.
    caught: Cell<Option<libc::pid_t>>,
}

define_class!(
    // SAFETY: NSObject has no special rules for subclasses, and this type
    // has no custom clean-up code.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PetState]
    pub struct PetController;

    impl PetController {
        /// Called repeatedly by the ticker while the pet is visible.
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            let now = clock::now();
            let arrived = self.ivars().pet.borrow_mut().update(now);
            self.update_sweat(now);
            if arrived {
                self.catch_prey();
            } else if now >= self.ivars().next_aim.get() {
                self.aim(); // Does nothing when not chasing.
            }
            self.redraw();
        }
    }
);

impl PetController {
    /// Creates the pet, hidden.
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let area = screens::area_at(Point { x: 0.0, y: 0.0 }, mtm);
        let this = Self::alloc(mtm).set_ivars(PetState {
            pet: RefCell::new(Pet::new(area, clock::now(), fastrand::Rng::new())),
            panel: OnceCell::new(),
            bubble: SpeechBubble::new(mtm),
            sweat: RefCell::new(Sweat::new(fastrand::Rng::new())),
            sweat_panel: SweatPanel::new(mtm),
            ticker: RefCell::new(None),
            shown: Cell::new(None),
            grabbed_at: Cell::new(Point { x: 0.0, y: 0.0 }),
            prey: RefCell::new(None),
            next_aim: Cell::new(Duration::ZERO),
            caught: Cell::new(None),
        });
        // SAFETY: calls NSObject's normal `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };

        // The controller owns the panel, so if the panel also owned the
        // controller, neither could ever be freed. A `Weak` link avoids that.
        let controller = Weak::from_retained(&this);
        let on_mouse = move |action| {
            if let Some(controller) = controller.load() {
                controller.handle_mouse(action);
            }
        };
        let _ = this.ivars().panel.set(PetPanel::new(on_mouse, mtm));
        this
    }

    // ----- Used by app.rs -----

    pub fn is_visible(&self) -> bool {
        self.ivars().ticker.borrow().is_some()
    }

    /// Lets the pet out, or puts it away.
    pub fn set_visible(&self, visible: bool) {
        if visible == self.is_visible() {
            return;
        }
        let state = self.ivars();
        let now = clock::now();
        if visible {
            // Catch up first, so it doesn't show something it said long ago.
            state.pet.borrow_mut().update(now);
            self.start_ticking(false);
            self.redraw();
            self.panel().show();
        } else {
            *state.ticker.borrow_mut() = None;
            {
                let mut pet = state.pet.borrow_mut();
                pet.put_down(now);
                // A hidden pet can't chase. `app.rs` starts it again if
                // needed once the pet is back.
                pet.cancel_chase(now);
            }
            state.prey.replace(None);
            state.shown.set(None);
            self.panel().hide();
            state.bubble.hide();
            state.sweat.borrow_mut().clear();
            state.sweat_panel.hide();
        }
    }

    /// Tells the pet what the user is doing, so it says fitting things.
    pub fn set_mood(&self, mood: Mood) {
        self.ivars().pet.borrow_mut().set_mood(mood);
    }

    /// Changes what the pet looks like.
    pub fn set_picture(&self, picture: PetPicture) {
        self.panel().set_picture(picture);
    }

    /// Makes the pet announce the end of a phase.
    pub fn announce(&self, ended: PhaseEnded) {
        self.ivars()
            .pet
            .borrow_mut()
            .say(lines::phase_end(ended), ANNOUNCEMENT_TIME, clock::now());
        self.redraw();
    }

    /// Sets which app to chase, or `None` to call the chase off.
    ///
    /// Safe to call often: nothing changes if it is the same app as before.
    /// Ignored while the pet is hidden.
    pub fn hunt(&self, prey: Option<OtherApp>) {
        let state = self.ivars();
        let prey = prey.filter(|_| self.is_visible());
        let pid = prey.as_ref().map(OtherApp::pid);
        let chasing = state.prey.borrow().as_ref().map(OtherApp::pid);
        if pid == chasing {
            return;
        }
        if pid.is_some() && pid == state.caught.get() {
            return; // Already closing. Give it a moment.
        }
        // The user moved on, so the next visit to that app counts again.
        state.caught.set(None);

        match prey {
            Some(prey) => {
                // A new chase, or a switch from one distracting app to another.
                state.prey.replace(Some(prey));
                self.aim();
            }
            None => {
                state.prey.replace(None);
                state.pet.borrow_mut().cancel_chase(clock::now());
            }
        }
        self.redraw();
    }

    /// Call when a display is added, removed or resized.
    pub fn screens_changed(&self) {
        let area = screens::area_at(self.middle(), self.mtm());
        self.ivars().pet.borrow_mut().set_area(area);
        // The chased window may be on another display now.
        self.aim();
        // macOS may have moved the windows itself, so place them again even if
        // the pet hasn't moved.
        self.ivars().shown.set(None);
        self.redraw();
    }

    // ----- Everything else -----

    fn panel(&self) -> &PetPanel {
        self.ivars().panel.get().expect("set in `new`")
    }

    /// The middle of the pet.
    fn middle(&self) -> Point {
        let corner = self.ivars().pet.borrow().pose(clock::now()).position;
        Point {
            x: corner.x + PET_SIZE / 2.0,
            y: corner.y + PET_SIZE / 2.0,
        }
    }

    /// Points the pet at the prey's close button, starting a chase or
    /// updating where it runs to. Does nothing if there is no prey.
    fn aim(&self) {
        let state = self.ivars();
        let Some(prey) = &*state.prey.borrow() else {
            return;
        };
        let mtm = self.mtm();
        // If the app has no window open, the pet goes for the top-left corner
        // of the main display instead, where the app's name is in the menu bar.
        let target = app_watch::close_button(prey, mtm).unwrap_or_else(|| {
            let main = screens::area_at(Point { x: 0.0, y: 0.0 }, mtm);
            Point {
                x: main.x,
                y: main.y + main.height,
            }
        });
        let now = clock::now();
        state
            .pet
            .borrow_mut()
            .chase(target, screens::area_at(target, mtm), now);
        state.next_aim.set(now + AIM_INTERVAL);
    }

    /// The pet reached the prey: close the app.
    fn catch_prey(&self) {
        let state = self.ivars();
        let Some(prey) = state.prey.take() else {
            return;
        };
        app_watch::quit(&prey, self.mtm());
        state.caught.set(Some(prey.pid()));
        state
            .pet
            .borrow_mut()
            .say(lines::CAUGHT, CAUGHT_LINE_TIME, clock::now());
    }

    fn handle_mouse(&self, action: MouseAction) {
        let now = clock::now();
        let mouse = NSEvent::mouseLocation();
        let state = self.ivars();
        {
            let mut pet = state.pet.borrow_mut();
            match action {
                MouseAction::Pressed => {
                    let corner = pet.pose(now).position;
                    state.grabbed_at.set(Point {
                        x: mouse.x - corner.x,
                        y: mouse.y - corner.y,
                    });
                    pet.pick_up(now);
                }
                MouseAction::Dragged => {
                    // It may have been dragged onto another display.
                    let mouse = Point {
                        x: mouse.x,
                        y: mouse.y,
                    };
                    pet.set_area(screens::area_at(mouse, self.mtm()));
                    let grabbed_at = state.grabbed_at.get();
                    pet.drag_to(Point {
                        x: mouse.x - grabbed_at.x,
                        y: mouse.y - grabbed_at.y,
                    });
                }
                MouseAction::Released => pet.put_down(now),
            }
        }
        self.redraw();
    }

    /// Moves the drops of sweat along, adding more while the pet is held.
    fn update_sweat(&self, now: Duration) {
        let state = self.ivars();
        // Leave them out if "Reduce motion" is on in System Settings.
        let struggling = state.pet.borrow().is_held()
            && !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        state.sweat.borrow_mut().update(struggling, now);
    }

    /// Makes the screen match the pet. Call after anything changes.
    fn redraw(&self) {
        if !self.is_visible() {
            return;
        }
        let state = self.ivars();
        let (pose, moving) = {
            let pet = state.pet.borrow();
            (pet.pose(clock::now()), pet.is_moving())
        };
        if state.shown.replace(Some(pose)) != Some(pose) {
            self.panel().set_pose(pose);
            let area = screens::area_at(self.middle(), self.mtm());
            state.bubble.update(pose.speech, pose.resting, area);
        }
        let sweat = state.sweat.borrow();
        state.sweat_panel.update(sweat.drops(), pose.resting);
        // Let the last drops fall smoothly after the pet is put down.
        let moving = moving || !sweat.drops().is_empty();
        drop(sweat);

        // Switch between fast and slow updates when the pet starts or stops.
        let is_fast = state.ticker.borrow().as_ref().map(|(_, fast)| *fast);
        if is_fast != Some(moving) {
            self.start_ticking(moving);
        }
    }

    /// Starts the repeating update, replacing the old one if there is one.
    fn start_ticking(&self, fast: bool) {
        let interval = if fast { MOVING_INTERVAL } else { IDLE_INTERVAL };
        // SAFETY: `tick:` is defined above and accepts an NSTimer.
        let ticker = unsafe { Ticker::start(self, sel!(tick:), interval) };
        *self.ivars().ticker.borrow_mut() = Some((ticker, fast));
    }
}
