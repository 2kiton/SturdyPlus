//! The speech bubble that floats above the pet, in Incline's style: square
//! corners, a thick border, a stepped "pixel" tail, typewriter-style words
//! and a soft shadow. It rises gently into place as it appears.
//!
//! It is a separate window because it changes size with the words, and so that
//! clicks always pass through it.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibilityStaticTextRole, NSAnimatablePropertyContainer, NSAnimationContext,
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSGraphicsContext, NSPanel, NSShadow,
    NSView, NSWorkspace,
};
use objc2_foundation::{NSAttributedString, NSPoint, NSRect, NSSize, NSString};

use crate::logic::pet::{Area, PET_SIZE, Point};
use crate::mac::overlay;
use crate::mac::theme::{self, Colour, NsColour, Typeface};

// All sizes are in points.
const FONT_SIZE: f64 = 12.0;
/// Space between the words and the outside of the border.
const PADDING_X: f64 = 12.0;
const PADDING_Y: f64 = 8.0;
const BORDER_WIDTH: f64 = 2.0;
/// The tail is two steps, like pixel art: a wide one under the bubble, then
/// a narrow one that points at the pet. Each step is this tall.
const STEP_HEIGHT: f64 = 4.0;
const TAIL_HEIGHT: f64 = 2.0 * STEP_HEIGHT;
/// Half the width of the wide step and of the narrow one.
const TAIL_HALF_WIDTH: f64 = 8.0;
const TIP_HALF_WIDTH: f64 = 4.0;
/// The least space between the tail and the bubble's corners.
const TAIL_EDGE_GAP: f64 = 4.0;

// The soft shadow under the bubble. The window is bigger than the bubble by
// the margins, so the shadow has room to fade out.
const SHADOW_BLUR: f64 = 14.0;
const SHADOW_DROP: f64 = 6.0;
const SHADOW_STRENGTH: f64 = 0.16;
const MARGIN_SIDE: f64 = 16.0;
const MARGIN_TOP: f64 = 10.0;
const MARGIN_BOTTOM: f64 = 22.0;

/// As it appears, the bubble fades in while rising this far...
const RISE: f64 = 6.0;
/// ...over this many seconds.
const RISE_SECONDS: f64 = 0.35;

pub struct SpeechBubble {
    panel: Retained<NSPanel>,
    view: Retained<BubbleView>,
    /// What it says now. `None` means it is hidden.
    text: Cell<Option<&'static str>>,
}

impl SpeechBubble {
    /// Creates the bubble, hidden.
    pub fn new(mtm: MainThreadMarker) -> Self {
        let view = BubbleView::new(mtm);
        // The bubble moves inside this plain holder as it rises.
        let holder = NSView::new(mtm);
        holder.addSubview(&view);
        let panel = overlay::new(&holder, mtm);
        panel.setIgnoresMouseEvents(true);

        Self {
            panel,
            view,
            text: Cell::new(None),
        }
    }

    pub fn hide(&self) {
        if self.text.take().is_some() {
            self.panel.orderOut(None);
        }
    }

    /// Shows, hides or moves the bubble.
    ///
    /// `pet` is the pet's bottom-left corner. `area` is the display it is on,
    /// which the bubble stays inside.
    pub fn update(&self, text: Option<&'static str>, pet: Point, area: Area) {
        let Some(text) = text else {
            return self.hide();
        };
        let changed = self.text.replace(Some(text)) != Some(text);
        if changed {
            self.view.set_words(text);
        }

        let words = self.view.words_size();
        let size = NSSize::new(
            words.width + 2.0 * PADDING_X,
            words.height + 2.0 * PADDING_Y + TAIL_HEIGHT,
        );
        let place = place(size, pet, area);

        // The window is the bubble plus room for its shadow, and room below
        // for the rise.
        let frame = NSRect::new(
            NSPoint::new(
                place.origin.x - MARGIN_SIDE,
                place.origin.y - MARGIN_BOTTOM - RISE,
            ),
            NSSize::new(
                size.width + 2.0 * MARGIN_SIDE,
                size.height + MARGIN_TOP + MARGIN_BOTTOM + RISE,
            ),
        );
        self.panel.setFrame_display(frame, false);
        let view_size = NSSize::new(
            size.width + 2.0 * MARGIN_SIDE,
            size.height + MARGIN_TOP + MARGIN_BOTTOM,
        );
        if self.view.frame().size != view_size {
            self.view.setFrameSize(view_size);
        }
        if self.view.ivars().tail.replace(place.tail) != place.tail || changed {
            self.view.setNeedsDisplay(true);
        }
        if changed {
            self.rise();
            self.panel.orderFrontRegardless();
        }
    }

    /// Fades the bubble in while it rises into place. Core Animation runs
    /// this by itself, smoothly, however often `update` is called.
    fn rise(&self) {
        let view = &self.view;
        let resting = NSPoint::new(0.0, RISE);
        // "Reduce motion" in System Settings > Accessibility > Display.
        let reduce_motion = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        if reduce_motion {
            view.setFrameOrigin(resting);
            view.setAlphaValue(1.0);
            return;
        }
        // Start low and see-through...
        view.setFrameOrigin(NSPoint::ZERO);
        view.setAlphaValue(0.0);
        // ...then glide to the resting place.
        NSAnimationContext::beginGrouping();
        NSAnimationContext::currentContext().setDuration(RISE_SECONDS);
        let animator = view.animator();
        animator.setFrameOrigin(resting);
        animator.setAlphaValue(1.0);
        NSAnimationContext::endGrouping();
    }
}

/// Where the tail is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tail {
    /// Distance from the left of the bubble.
    x: f64,
    /// False when the bubble is under the pet, so the tail is on top.
    points_down: bool,
}

struct Place {
    origin: NSPoint,
    tail: Tail,
}

/// Works out where a bubble of this size should go.
fn place(size: NSSize, pet: Point, area: Area) -> Place {
    let pet_middle = pet.x + PET_SIZE / 2.0;

    // Centred on the pet, but moved sideways if that would leave the screen.
    let furthest_right = (area.x + area.width - size.width).max(area.x);
    // Everything is rounded to whole points, so the square edges of the
    // border and the stepped tail land on whole pixels and stay crisp. (The
    // pet itself moves in fractions of a point.)
    let x = (pet_middle - size.width / 2.0)
        .clamp(area.x, furthest_right)
        .round();

    // Above the pet, or below it if there is no room.
    let above = pet.y + PET_SIZE;
    let points_down = above + size.height <= area.y + area.height;
    let y = if points_down {
        above
    } else {
        pet.y - size.height
    }
    .round();

    // The tail still points at the pet, but stays clear of the corners.
    let margin = TAIL_HALF_WIDTH + TAIL_EDGE_GAP;
    let tail = Tail {
        x: (pet_middle - x)
            .clamp(margin, (size.width - margin).max(margin))
            .round(),
        points_down,
    };
    Place {
        origin: NSPoint::new(x, y),
        tail,
    }
}

pub struct BubbleState {
    tail: Cell<Tail>,
    /// The words, already in their font and colour.
    words: RefCell<Retained<NSAttributedString>>,
}

define_class!(
    /// Draws the bubble: its shadow, border, tail and words.
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = BubbleState]
    struct BubbleView;

    impl BubbleView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let size = self.bounds().size;
            // The bubble itself, inside the shadow margins.
            let bubble = NSRect::new(
                NSPoint::new(MARGIN_SIDE, MARGIN_BOTTOM),
                NSSize::new(
                    size.width - 2.0 * MARGIN_SIDE,
                    size.height - MARGIN_TOP - MARGIN_BOTTOM,
                ),
            );
            let tail = self.ivars().tail.get();
            let (outside, inside) = shapes(bubble, tail);

            // The outside shape, in the border colour, casting the shadow.
            NSGraphicsContext::saveGraphicsState_class();
            let shadow = NSShadow::new();
            shadow.setShadowBlurRadius(SHADOW_BLUR);
            shadow.setShadowOffset(NSSize::new(0.0, -SHADOW_DROP));
            shadow.setShadowColor(Some(&NSColor::colorWithWhite_alpha(0.0, SHADOW_STRENGTH)));
            shadow.set();
            Colour::Line.ns().setFill();
            outside.fill();
            NSGraphicsContext::restoreGraphicsState_class();

            // The inside, in the card colour, leaving the border showing.
            Colour::Surface.ns().setFill();
            inside.fill();

            let body_bottom = if tail.points_down {
                bubble.origin.y + TAIL_HEIGHT
            } else {
                bubble.origin.y
            };
            self.ivars().words.borrow().drawAtPoint(NSPoint::new(
                bubble.origin.x + PADDING_X,
                body_bottom + PADDING_Y,
            ));
        }

        // --- For VoiceOver, which can't see what drawRect draws ---

        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSString>> {
            // SAFETY: a constant provided by macOS.
            Some(unsafe { NSAccessibilityStaticTextRole }.retain())
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            Some(self.ivars().words.borrow().string())
        }
    }
);

impl BubbleView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(BubbleState {
            tail: Cell::new(Tail {
                x: 0.0,
                points_down: true,
            }),
            words: RefCell::new(styled_words("")),
        });
        // SAFETY: this is NSView's normal way to be created.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        // Drawn into its own layer, which Core Animation can move and fade
        // smoothly for the rise.
        this.setWantsLayer(true);
        this
    }

    fn set_words(&self, text: &str) {
        self.ivars().words.replace(styled_words(text));
    }

    fn words_size(&self) -> NSSize {
        let size = self.ivars().words.borrow().size();
        NSSize::new(size.width.ceil(), size.height.ceil())
    }
}

/// The words in JetBrains Mono, in the main text colour.
fn styled_words(text: &str) -> Retained<NSAttributedString> {
    theme::styled(
        text,
        &theme::font(Typeface::Mono, FONT_SIZE, theme::SEMIBOLD),
        &Colour::Ink.ns(),
        0.0,
    )
}

/// The bubble's outline and its inside, each made of rectangles: the body,
/// the wide step and the narrow step. The inside is the outline moved in by
/// the border's width, so filling one over the other leaves the border.
fn shapes(bubble: NSRect, tail: Tail) -> (Retained<NSBezierPath>, Retained<NSBezierPath>) {
    let (width, height) = (bubble.size.width, bubble.size.height);
    let x = tail.x;
    let b = BORDER_WIDTH;
    // Rectangles as (left, bottom, right, top), measured up from the tip of
    // the tail, as if the tail pointed down.
    let outside = [
        (0.0, TAIL_HEIGHT, width, height),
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
        (b, TAIL_HEIGHT + b, width - b, height - b),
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

    let path = |rects: [(f64, f64, f64, f64); 3]| {
        let path = NSBezierPath::bezierPath();
        for (left, bottom, right, top) in rects {
            // When the bubble is under the pet, the tail points up: flip
            // the shape upside down.
            let (bottom, top) = if tail.points_down {
                (bottom, top)
            } else {
                (height - top, height - bottom)
            };
            path.appendBezierPathWithRect(NSRect::new(
                NSPoint::new(bubble.origin.x + left, bubble.origin.y + bottom),
                NSSize::new(right - left, top - bottom),
            ));
        }
        path
    };
    (path(outside), path(inside))
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 800.0,
    };
    const SIZE: NSSize = NSSize::new(200.0, 36.0);

    #[test]
    fn sits_centred_above_the_pet() {
        let place = place(SIZE, Point { x: 400.0, y: 300.0 }, SCREEN);
        assert_eq!(place.origin, NSPoint::new(348.0, 396.0));
        assert_eq!(place.tail.x, 100.0);
        assert!(place.tail.points_down);
    }

    #[test]
    fn stays_on_screen_and_keeps_pointing_at_the_pet() {
        let left = place(SIZE, Point { x: 0.0, y: 300.0 }, SCREEN);
        assert_eq!(left.origin.x, 0.0);
        assert_eq!(left.tail.x, 48.0); // The middle of the pet.

        let right = place(SIZE, Point { x: 904.0, y: 300.0 }, SCREEN);
        assert_eq!(right.origin.x, 800.0);
        assert_eq!(right.tail.x, 152.0);
    }

    #[test]
    fn lands_on_whole_points_so_the_edges_stay_crisp() {
        // The pet is part-way between points, and the bubble is an odd width.
        let place = place(
            NSSize::new(201.0, 36.0),
            Point { x: 31.3, y: 300.7 },
            SCREEN,
        );
        assert_eq!(place.origin.x.fract(), 0.0);
        assert_eq!(place.origin.y.fract(), 0.0);
        assert_eq!(place.tail.x.fract(), 0.0);
    }

    #[test]
    fn goes_under_the_pet_at_the_top_of_the_screen() {
        let place = place(SIZE, Point { x: 400.0, y: 704.0 }, SCREEN);
        assert_eq!(place.origin.y, 704.0 - 36.0);
        assert!(!place.tail.points_down);
    }
}
