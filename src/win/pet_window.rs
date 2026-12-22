//! The small floating window that shows the pet's picture. The Windows twin
//! of `mac/pet_panel.rs`.
//!
//! It draws what it is told to and reports what happens to it: mouse
//! clicks, the passing of time and changes to the displays.
//! `pet_controller.rs` decides what to do about them. It also plays
//! animated pictures, which only need drawing again.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, MA_NOACTIVATE, SPI_SETWORKAREA, SetTimer, USER_TIMER_MINIMUM, WM_CAPTURECHANGED,
    WM_DISPLAYCHANGE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_SETTINGCHANGE, WM_TIMER,
};

use crate::logic::pet::{Facing, PET_SIZE, Point, Pose};
use crate::win::draw::{Painter, rect};
use crate::win::overlay::Overlay;
use crate::win::pet_image::PetPicture;
use crate::win::screens::Screen;
use crate::win::{clock, theme};

/// The number of the pet's repeating update. Any number works, as each
/// window has its own.
const TICKER_ID: usize = 1;
/// The number of the timer that moves an animated picture on. It runs only
/// while the pet is out with one.
const ANIMATION_ID: usize = 2;

/// Something the user did to the pet with the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Pressed,
    Dragged,
    Released,
}

/// What the pet window tells `pet_controller.rs` about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetEvent {
    Mouse(MouseAction),
    /// Time for the repeating update (see `start_ticking`).
    Tick,
    /// A display was added, removed or resized, or the taskbar moved.
    ScreensChanged,
    /// The user switched between Light and Dark Mode.
    ThemeChanged,
    /// Time to check whether an animated picture is due its next frame
    /// (see `next_frame`).
    NextFrame,
}

pub struct PetWindow {
    overlay: Overlay,
    painter: Rc<Painter>,
    /// `None` only if not even the default pet could be loaded.
    picture: RefCell<Option<PetPicture>>,
    /// What the picture was last drawn for: which way it faced, and the
    /// display's dots per inch. `None` until it is first drawn.
    drawn: Cell<Option<(Facing, u32)>>,
    /// How big it was last drawn, in pixels.
    drawn_size: Cell<i32>,
    /// When an animated picture started playing, from `clock.rs`.
    animation_start: Cell<Duration>,
}

impl PetWindow {
    /// Creates the window, hidden, showing `picture`. `on_event` hears what
    /// happens to it.
    pub fn new(
        painter: Rc<Painter>,
        picture: Option<PetPicture>,
        on_event: impl Fn(PetEvent) + 'static,
    ) -> Self {
        let handler = move |message, wparam: WPARAM, lparam| {
            // Some of these arrive while the app is calling Windows, such as
            // WM_CAPTURECHANGED during `ReleaseCapture`. So the controller
            // lets go of everything it has borrowed before calling Windows.

            // While the pet is held, the mouse is ours (see `hold_mouse`).
            // If another window had it, the movement would go there instead.
            let dragging = || {
                // SAFETY: a plain call.
                !unsafe { GetCapture() }.is_invalid()
            };
            match message {
                // Clicking the pet mustn't take the keyboard from the app the
                // user is typing in.
                WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
                WM_LBUTTONDOWN => {
                    on_event(PetEvent::Mouse(MouseAction::Pressed));
                    Some(LRESULT(0))
                }
                WM_MOUSEMOVE if dragging() => {
                    on_event(PetEvent::Mouse(MouseAction::Dragged));
                    Some(LRESULT(0))
                }
                WM_LBUTTONUP => {
                    // Letting go of the mouse sends WM_CAPTURECHANGED, below.
                    // SAFETY: a plain call.
                    let _ = unsafe { ReleaseCapture() };
                    Some(LRESULT(0))
                }
                // The drag ended: the button was let go, or something else,
                // like a pop-up, took the mouse.
                WM_CAPTURECHANGED => {
                    on_event(PetEvent::Mouse(MouseAction::Released));
                    Some(LRESULT(0))
                }
                WM_TIMER if wparam.0 == TICKER_ID => {
                    on_event(PetEvent::Tick);
                    Some(LRESULT(0))
                }
                WM_TIMER if wparam.0 == ANIMATION_ID => {
                    on_event(PetEvent::NextFrame);
                    Some(LRESULT(0))
                }
                WM_DISPLAYCHANGE => {
                    on_event(PetEvent::ScreensChanged);
                    None
                }
                WM_SETTINGCHANGE if wparam.0 == SPI_SETWORKAREA.0 as usize => {
                    on_event(PetEvent::ScreensChanged);
                    None
                }
                WM_SETTINGCHANGE if theme::is_theme_change(lparam) => {
                    on_event(PetEvent::ThemeChanged);
                    None
                }
                _ => None,
            }
        };
        let overlay = Overlay::new("Sturdy+ pet", false, Box::new(handler));
        Self {
            overlay,
            painter,
            picture: RefCell::new(picture),
            drawn: Cell::new(None),
            drawn_size: Cell::new(0),
            animation_start: Cell::new(Duration::ZERO),
        }
    }

    /// Shows a different picture, the next time the pet is drawn (see
    /// `set_pose`). An animated one starts playing.
    pub fn set_picture(&self, picture: Option<PetPicture>) {
        self.picture.replace(picture);
        self.drawn.set(None);
        if self.overlay.is_visible() {
            self.start_animation();
        }
    }

    pub fn show(&self) {
        self.overlay.show();
        self.start_animation();
    }

    pub fn hide(&self) {
        // A hidden picture doesn't need to move.
        self.stop_animation();
        self.overlay.hide();
    }

    /// Plays the picture from the start if it is animated, and otherwise
    /// makes sure its timer isn't running.
    fn start_animation(&self) {
        let interval = self.picture.borrow().as_ref().and_then(PetPicture::frame_interval);
        let Some(interval) = interval else {
            self.stop_animation();
            return;
        };
        self.animation_start.set(clock::now());
        // Windows won't run timers more often than every 10 ms.
        let milliseconds = ((interval * 1000.0).round() as u32).max(USER_TIMER_MINIMUM);
        // SAFETY: a plain call on our own window. The same number replaces
        // the old timer.
        unsafe { SetTimer(Some(self.overlay.hwnd()), ANIMATION_ID, milliseconds, None) };
    }

    fn stop_animation(&self) {
        // SAFETY: a plain call on our own window.
        let _ = unsafe { KillTimer(Some(self.overlay.hwnd()), ANIMATION_ID) };
    }

    /// Moves an animated picture on to the frame that is due, drawing it if
    /// it changed. Call for `PetEvent::NextFrame`.
    pub fn next_frame(&self) {
        let playing_for = clock::now().saturating_sub(self.animation_start.get());
        let changed = self
            .picture
            .borrow()
            .as_ref()
            .is_some_and(|picture| picture.show_frame_at(playing_for.as_secs_f64()));
        // Drawn as last time, just with the new frame. Not yet drawn at all
        // means `set_pose` will do it.
        if let (true, Some((facing, _))) = (changed, self.drawn.get()) {
            self.draw(self.drawn_size.get(), facing);
        }
        // A damaged frame stops the animation (see `show_frame_at`), and then
        // the timer has nothing left to do.
        let still_playing = self.picture.borrow().as_ref().and_then(PetPicture::frame_interval);
        if still_playing.is_none() {
            self.stop_animation();
        }
    }

    /// Starts following the mouse until its button is let go, even when it
    /// leaves the pet. Call when the pet is grabbed.
    pub fn hold_mouse(&self) {
        // SAFETY: a plain call on our own window.
        unsafe { SetCapture(self.overlay.hwnd()) };
    }

    /// Starts the repeating update, every `milliseconds`, replacing the one
    /// before. Each one arrives as `PetEvent::Tick`.
    pub fn start_ticking(&self, milliseconds: u32) {
        // SAFETY: a plain call on our own window. The same number replaces
        // the old timer.
        unsafe { SetTimer(Some(self.overlay.hwnd()), TICKER_ID, milliseconds, None) };
    }

    pub fn stop_ticking(&self) {
        // SAFETY: a plain call on our own window.
        let _ = unsafe { KillTimer(Some(self.overlay.hwnd()), TICKER_ID) };
    }

    /// Moves the window to match the pet on `screen`, and draws the picture
    /// again if it now faces the other way or the display's scale changed.
    pub fn set_pose(&self, pose: Pose, screen: Screen) {
        let size = screen.pixels(PET_SIZE);
        if self.drawn.replace(Some((pose.facing, screen.dpi))) != Some((pose.facing, screen.dpi)) {
            self.draw(size, pose.facing);
        }
        // Windows places windows by their top-left corner. The pet's
        // position is its bottom-left, with y going up.
        self.overlay.move_to(screen.to_pixels(Point {
            x: pose.position.x,
            y: pose.position.y + PET_SIZE,
        }));
    }

    /// Draws the picture, as big as fits in a `size`-pixel square, centred
    /// and standing on the bottom edge, as on the Mac.
    fn draw(&self, size: i32, facing: Facing) {
        self.drawn_size.set(size);
        let picture = self.picture.borrow();
        let Some(picture) = picture.as_ref() else {
            return;
        };
        self.overlay.draw(&self.painter, size, size, |canvas| {
            let side = size as f32;
            picture.draw(canvas, rect(0.0, 0.0, side, side), facing != picture.faces);
        });
    }
}
