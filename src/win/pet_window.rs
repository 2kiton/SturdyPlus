//! The small floating window that shows the pet's picture. The Windows twin
//! of `mac/pet_panel.rs`.
//!
//! It draws what it is told to and reports what happens to it: mouse
//! clicks, the passing of time and changes to the displays.
//! `pet_controller.rs` decides what to do about them.

use std::cell::Cell;
use std::rc::Rc;

use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, MA_NOACTIVATE, SPI_SETWORKAREA, SetTimer, WM_CAPTURECHANGED, WM_DISPLAYCHANGE,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETTINGCHANGE, WM_TIMER,
};

use crate::logic::pet::{Facing, PET_SIZE, Point, Pose};
use crate::win::draw::{Painter, rect};
use crate::win::overlay::Overlay;
use crate::win::pet_image::PetPicture;
use crate::win::screens::Screen;
use crate::win::theme;

/// The number of the pet's repeating update. Any number works, as each
/// window has its own.
const TICKER_ID: usize = 1;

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
}

pub struct PetWindow {
    overlay: Overlay,
    painter: Rc<Painter>,
    picture: Option<PetPicture>,
    /// What the picture was last drawn for: which way it faced, and the
    /// display's dots per inch. `None` until it is first drawn.
    drawn: Cell<Option<(Facing, u32)>>,
}

impl PetWindow {
    /// Creates the window, hidden. `on_event` hears what happens to it.
    pub fn new(painter: Rc<Painter>, on_event: impl Fn(PetEvent) + 'static) -> Self {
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
        let picture = PetPicture::default_pet()
            .inspect_err(|error| eprintln!("Could not load the pet's picture: {error}"))
            .ok();
        Self {
            overlay,
            painter,
            picture,
            drawn: Cell::new(None),
        }
    }

    pub fn show(&self) {
        self.overlay.show();
    }

    pub fn hide(&self) {
        self.overlay.hide();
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
        let Some(picture) = &self.picture else {
            return;
        };
        self.overlay.draw(&self.painter, size, size, |canvas| {
            let side = size as f32;
            let (w, h) = (picture.width as f32, picture.height as f32);
            let scale = (side / w).min(side / h);
            let (width, height) = (w * scale, h * scale);
            let area = rect((side - width) / 2.0, side - height, width, height);
            canvas.picture(
                &picture.pixels,
                area,
                facing != picture.faces,
                picture.pixel_art,
            );
        });
    }
}
