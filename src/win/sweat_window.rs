//! Draws the pet's tiny drops of sweat while it is being dragged. The
//! Windows twin of `mac/sweat_panel.rs`.
//!
//! It is a separate window, a little bigger than the pet, so drops can fly
//! past the edges of the picture and clicks always pass through them. Where
//! the drops are is worked out in `logic/sweat.rs`.

use std::rc::Rc;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::logic::pet::{PET_SIZE, Point};
use crate::logic::sweat::{SWEAT_REACH, SweatDrop};
use crate::win::draw::{Canvas, Painter};
use crate::win::overlay::Overlay;
use crate::win::screens::Screen;
use crate::win::theme::{self, Colour};

/// The window's width and height, in points.
const SIDE: f64 = PET_SIZE + 2.0 * SWEAT_REACH;

pub struct SweatWindow {
    overlay: Overlay,
    painter: Rc<Painter>,
}

impl SweatWindow {
    /// Creates the window, hidden.
    pub fn new(painter: Rc<Painter>) -> Self {
        let overlay = Overlay::new("Sturdy+ sweat", true, Box::new(|_, _, _| None));
        Self { overlay, painter }
    }

    /// Shows these drops around the pet, whose bottom-left corner is `pet`,
    /// on `screen`. Hides the window when there are none.
    pub fn update(&self, drops: &[SweatDrop], pet: Point, screen: Screen) {
        if drops.is_empty() {
            self.hide();
            return;
        }
        let s = screen.scale();
        let side = screen.pixels(SIDE);
        let dark = theme::apps_are_dark();
        self.overlay.draw(&self.painter, side, side, |canvas| {
            for drop in drops {
                draw(canvas, drop, s, dark);
            }
        });
        // Its top-left corner, with y going up as in the pet's rules.
        self.overlay.move_to(screen.to_pixels(Point {
            x: pet.x - SWEAT_REACH,
            y: pet.y + PET_SIZE + SWEAT_REACH,
        }));
        self.overlay.show();
    }

    pub fn hide(&self) {
        self.overlay.hide();
    }
}

/// Draws one drop from three blocks, to match the speech bubble's pixel
/// style: a square body, a narrow tip on top and a highlight in one corner.
/// `s` is the display's pixels per point.
fn draw(canvas: &Canvas, drop: &SweatDrop, s: f64, dark: bool) {
    // In whole points from the window's bottom-left, as on the Mac, which
    // keeps the square edges crisp.
    let x = (drop.position.x + SWEAT_REACH).round();
    let y = (drop.position.y + SWEAT_REACH).round();
    let alpha = drop.opacity() as f32;
    // Fills a block given in points, up from the drop's bottom-left. Windows
    // counts down from the top, so y is turned over, and each edge is
    // rounded to a whole pixel.
    let fill = |left: f64, bottom: f64, width: f64, height: f64, colour: Colour| {
        let px = |points: f64| (points * s).round() as f32;
        let area = D2D_RECT_F {
            left: px(x + left),
            right: px(x + left + width),
            top: px(SIDE - (y + bottom + height)),
            bottom: px(SIDE - (y + bottom)),
        };
        canvas.rect(area, theme::d2d(colour, dark, alpha));
    };
    // The widths of the body, tip and highlight. The tip is centred.
    let (body, tip, shine) = if drop.small {
        (3.0, 1.0, 1.0)
    } else {
        (4.0, 2.0, 2.0)
    };
    fill(0.0, 0.0, body, body, Colour::Sweat);
    fill((body - tip) / 2.0, body, tip, 2.0, Colour::Sweat);
    fill(0.0, body - shine, shine, shine, Colour::SweatShine);
}
