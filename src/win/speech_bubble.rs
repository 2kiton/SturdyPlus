//! The speech bubble that floats above the pet, as on the Mac: square
//! corners, a thick border, a stepped "pixel" tail, typewriter-style words
//! and a soft shadow. It rises gently into place as it appears. The Windows
//! twin of `mac/speech_bubble.rs`, which has the same measurements.
//!
//! It is a separate window, so it can change size with the words and clicks
//! always pass through it. Where it goes is worked out in `logic/bubble.rs`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};

use crate::logic::bubble::{self, TAIL_HALF_WIDTH, Tail};
use crate::logic::pet::Point;
use crate::win::accessibility::{self, Role};
use crate::win::draw::{Align, Canvas, Font, Painter, SEMIBOLD, Typeface};
use crate::win::overlay::Overlay;
use crate::win::screens::Screen;
use crate::win::theme::{self, Colour};

// All sizes are in points, as on the Mac.
const FONT_SIZE: f64 = 12.0;
/// Space between the words and the outside of the border.
const PADDING_X: f64 = 12.0;
const PADDING_Y: f64 = 8.0;
const BORDER_WIDTH: f64 = 2.0;
/// The tail is two steps, like pixel art: a wide one under the bubble, then
/// a narrow one that points at the pet. Each step is this tall.
const STEP_HEIGHT: f64 = 4.0;
const TAIL_HEIGHT: f64 = 2.0 * STEP_HEIGHT;
/// Half the width of the narrow step. (The wide one is in `logic/bubble.rs`.)
const TIP_HALF_WIDTH: f64 = 4.0;

// The soft shadow under the bubble. The window is bigger than the bubble by
// the margins, so the shadow has room to fade out.
const SHADOW_BLUR: f64 = 14.0;
const SHADOW_DROP: f64 = 6.0;
const SHADOW_STRENGTH: f32 = 0.16;
/// Windows has no ready-made blur for this, so the shadow is this many
/// see-through layers, each a little smaller, which fade out at the edges.
const SHADOW_LAYERS: u32 = 8;
const MARGIN_SIDE: f64 = 16.0;
const MARGIN_TOP: f64 = 10.0;
const MARGIN_BOTTOM: f64 = 22.0;

/// As it appears, the bubble fades in while rising this far...
const RISE: f64 = 6.0;
/// ...over this long.
const RISE_TIME: Duration = Duration::from_millis(350);

/// Everything the picture depends on, to tell when to draw it again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    text: &'static str,
    tail: Tail,
    /// The bubble's size in points, without the margins.
    width: f64,
    height: f64,
    /// The display's scale, and Dark Mode.
    dpi: u32,
    dark: bool,
}

pub struct SpeechBubble {
    overlay: Overlay,
    painter: Rc<Painter>,
    /// What is drawn now. `None` means it is hidden.
    look: Cell<Option<Look>>,
    /// Where the window's top-left corner goes once it has risen, in pixels.
    corner: Cell<POINT>,
    /// When it began to rise, while it is rising.
    rise_start: Cell<Option<Duration>>,
}

impl SpeechBubble {
    /// Creates the bubble, hidden.
    pub fn new(painter: Rc<Painter>) -> Self {
        let overlay = Overlay::new("", true, Box::new(|_, _, _| None));
        // Screen readers read the window's name, which is set to the words.
        accessibility::set_role(overlay.hwnd(), Role::Text);
        Self {
            overlay,
            painter,
            look: Cell::new(None),
            corner: Cell::new(POINT::default()),
            rise_start: Cell::new(None),
        }
    }

    pub fn hide(&self) {
        if self.look.take().is_some() {
            self.rise_start.set(None);
            self.overlay.hide();
        }
    }

    /// Shows, hides or moves the bubble.
    ///
    /// `pet` is the pet's bottom-left corner, on `screen`, which the bubble
    /// stays inside.
    pub fn update(
        &self,
        text: Option<&'static str>,
        pet: Point,
        screen: Screen,
        dark: bool,
        now: Duration,
    ) {
        let Some(text) = text else {
            return self.hide();
        };
        let (words_width, words_height) = self.painter.measure(text, font(1.0));
        let width = f64::from(words_width).ceil() + 2.0 * PADDING_X;
        let height = f64::from(words_height).ceil() + 2.0 * PADDING_Y + TAIL_HEIGHT;
        let place = bubble::place(width, height, pet, screen.area());

        let look = Look {
            text,
            tail: place.tail,
            width,
            height,
            dpi: screen.dpi,
            dark,
        };
        let before = self.look.replace(Some(look));
        if before != Some(look) {
            self.draw(look, screen.scale());
        }
        // The window's top-left corner, with y going up as in the pet's
        // rules: the bubble's top, plus room for the shadow.
        self.corner.set(screen.to_pixels(Point {
            x: place.origin.x - MARGIN_SIDE,
            y: place.origin.y + height + MARGIN_TOP,
        }));

        if before.map(|look| look.text) != Some(text) {
            self.overlay.set_name(text);
            // "Animation effects" off in Windows' settings: no rise.
            let rise = !accessibility::reduce_motion();
            self.rise_start.set(rise.then_some(now));
        }
        self.animate(now, screen);
        self.overlay.show();
    }

    /// Whether it is still rising into place. While it is, call `animate`
    /// often.
    pub fn is_rising(&self) -> bool {
        self.rise_start.get().is_some()
    }

    /// Moves the bubble along its rise, and puts it in place once done.
    pub fn animate(&self, now: Duration, screen: Screen) {
        let mut corner = self.corner.get();
        let mut opacity = 255;
        if let Some(start) = self.rise_start.get() {
            let t = now.saturating_sub(start).as_secs_f64() / RISE_TIME.as_secs_f64();
            if t >= 1.0 {
                self.rise_start.set(None);
            } else {
                // Starts and ends gently, like the Mac's animation.
                let eased = t * t * (3.0 - 2.0 * t);
                corner.y += screen.pixels(RISE * (1.0 - eased));
                opacity = (eased * 255.0).round() as u8;
            }
        }
        self.overlay.set_opacity(opacity);
        self.overlay.move_to(corner);
    }

    /// Draws it again in the new colours, after a switch between Light and
    /// Dark Mode.
    pub fn set_dark(&self, dark: bool) {
        if let Some(look) = self.look.get()
            && look.dark != dark
        {
            let look = Look { dark, ..look };
            self.look.set(Some(look));
            self.draw(look, f64::from(look.dpi) / 96.0);
        }
    }

    /// Draws the bubble: its shadow, border, tail and words. `s` is the
    /// display's pixels per point.
    fn draw(&self, look: Look, s: f64) {
        let px = |points: f64| (points * s).round() as i32;
        let width = px(look.width + 2.0 * MARGIN_SIDE);
        let height = px(look.height + MARGIN_TOP + MARGIN_BOTTOM);
        self.overlay.draw(&self.painter, width, height, |canvas| {
            paint(canvas, look, s);
        });
    }
}

/// The bubble's words, `s` times their size in points.
fn font(s: f64) -> Font {
    Font {
        face: Typeface::Mono,
        size: (FONT_SIZE * s) as f32,
        weight: SEMIBOLD,
        spacing: 0.0,
    }
}

fn paint(canvas: &Canvas, look: Look, s: f64) {
    let Look {
        width: w,
        height: h,
        tail,
        dark,
        ..
    } = look;
    let px = |points: f64| (points * s).round() as f32;
    // A rectangle from points measured from the bubble's top-left, with y
    // going down, to whole pixels in the window.
    let area = |left: f64, top: f64, right: f64, bottom: f64| D2D_RECT_F {
        left: px(MARGIN_SIDE + left),
        top: px(MARGIN_TOP + top),
        right: px(MARGIN_SIDE + right),
        bottom: px(MARGIN_TOP + bottom),
    };
    // The body is the bubble without its tail.
    let body_top = if tail.points_down { 0.0 } else { TAIL_HEIGHT };
    let body_bottom = body_top + h - TAIL_HEIGHT;

    // The shadow: layers from biggest to smallest, a little lower than the
    // bubble. Where they all overlap, it is as dark as the Mac's.
    let layer_alpha = SHADOW_STRENGTH / SHADOW_LAYERS as f32;
    for i in 0..SHADOW_LAYERS {
        let spread = f64::from(i) / f64::from(SHADOW_LAYERS - 1);
        let grow = SHADOW_BLUR / 2.0 * (1.0 - 2.0 * spread);
        let shadow = area(
            -grow,
            body_top + SHADOW_DROP - grow,
            w + grow,
            body_bottom + SHADOW_DROP + grow,
        );
        let colour = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: layer_alpha,
        };
        canvas.rounded_rect(shadow, (grow.max(0.0) * s) as f32, colour);
    }

    // The outside shape in the border colour, then the inside in the card
    // colour, leaving the border showing. Each is made of three rectangles:
    // the body, the wide step and the narrow step. Rectangles are (left,
    // bottom, right, top), measured up from the tip of the tail, as if it
    // pointed down, exactly as on the Mac.
    let x = tail.x;
    let b = BORDER_WIDTH;
    let outside = [
        (0.0, TAIL_HEIGHT, w, h),
        (
            x - TAIL_HALF_WIDTH,
            STEP_HEIGHT,
            x + TAIL_HALF_WIDTH,
            TAIL_HEIGHT,
        ),
        (x - TIP_HALF_WIDTH, 0.0, x + TIP_HALF_WIDTH, STEP_HEIGHT),
    ];
    // Each inner step reaches up into the one above, so they join up.
    let inside = [
        (b, TAIL_HEIGHT + b, w - b, h - b),
        (
            x - TAIL_HALF_WIDTH + b,
            STEP_HEIGHT + b,
            x + TAIL_HALF_WIDTH - b,
            TAIL_HEIGHT + b,
        ),
        (
            x - TIP_HALF_WIDTH + b,
            b,
            x + TIP_HALF_WIDTH - b,
            STEP_HEIGHT + b,
        ),
    ];
    let fill = |rects: [(f64, f64, f64, f64); 3], colour: Colour| {
        for (left, bottom, right, top) in rects {
            // Measured down from the bubble's top instead. When the bubble
            // is under the pet, the tail points up: the shape is upside down.
            let (top, bottom) = if tail.points_down {
                (h - top, h - bottom)
            } else {
                (bottom, top)
            };
            canvas.rect(area(left, top, right, bottom), theme::d2d(colour, dark, 1.0));
        }
    };
    fill(outside, Colour::Line);
    fill(inside, Colour::Surface);

    // The words, in JetBrains Mono in the main text colour. Their box is a
    // little wider than they are, so nothing is cut off by rounding.
    let words = area(
        PADDING_X,
        body_top + PADDING_Y,
        w - PADDING_X + 2.0,
        body_bottom - PADDING_Y,
    );
    canvas.text(
        look.text,
        font(s),
        theme::d2d(Colour::Ink, dark, 1.0),
        words,
        Align::Left,
    );
}
