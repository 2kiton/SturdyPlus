//! One column of the Stats window's chart: a bar for a day, with the time
//! above it and the weekday below.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibilityStaticTextRole, NSAttributedStringNSStringDrawing, NSBezierPath, NSView,
};
use objc2_foundation::{NSAttributedString, NSPoint, NSRect, NSSize, NSString};

use crate::mac::theme::{self, Colour, NsColour, Typeface};

// All sizes are in points, measured from the bottom of the column up.
pub const DAY_BAR_WIDTH: f64 = 54.0;
const COLUMN_HEIGHT: f64 = 172.0;
/// Room for the weekday, which the bars stand on top of.
const WEEKDAY_ROOM: f64 = 32.0;
const PILL_HEIGHT: f64 = 20.0;
const PILL_PADDING: f64 = 8.0;
const TALLEST_BAR: f64 = 112.0;
const BAR_WIDTH: f64 = 22.0;
const BAR_CORNER: f64 = 4.0;
/// Even a very short day shows at least this much.
const SHORTEST_BAR: f64 = 3.0;
const TEXT_GAP: f64 = 5.0;
const FONT_SIZE: f64 = 11.0;

/// What one column shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DayBarContents {
    /// Such as "Mon".
    pub weekday: &'static str,
    /// Such as "1h 5m". Empty when there was no focus time.
    pub time: String,
    /// From 0 (nothing) to 1 (full height).
    pub height: f64,
    pub is_today: bool,
    /// The whole day in words, for the tooltip and VoiceOver.
    pub description: String,
}

#[derive(Default)]
pub struct DayBarIvars {
    contents: RefCell<DayBarContents>,
    /// The tooltip needs replacing only when the words change.
    has_tooltip: Cell<bool>,
}

define_class!(
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DayBarIvars]
    pub struct DayBar;

    impl DayBar {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let contents = self.ivars().contents.borrow();
            let width = self.bounds().size.width;

            // The line the bars stand on. The columns touch, so it runs
            // unbroken across the week.
            Colour::Line.ns().setFill();
            NSBezierPath::fillRect(rect(0.0, WEEKDAY_ROOM - 1.0, width, 1.0));

            let mut top = WEEKDAY_ROOM;
            if contents.height > 0.0 {
                let height = (contents.height * TALLEST_BAR).max(SHORTEST_BAR).round();
                Colour::Moss.ns().setFill();
                bar(rect((width - BAR_WIDTH) / 2.0, top, BAR_WIDTH, height)).fill();
                top += height;
            }
            let time = text(&contents.time, theme::SEMIBOLD, Colour::Ink);
            draw_centred(&time, top + TEXT_GAP, width);

            // Today's name sits in a green pill.
            let (weight, colour) = if contents.is_today {
                (theme::BOLD, Colour::Canvas)
            } else {
                (theme::MEDIUM, Colour::Muted)
            };
            let weekday = text(contents.weekday, weight, colour);
            let size = weekday.size();
            if contents.is_today {
                let pill = size.width + 2.0 * PILL_PADDING;
                let shape = rect((width - pill) / 2.0, 0.0, pill, PILL_HEIGHT);
                let round = PILL_HEIGHT / 2.0;
                Colour::MossButton.ns().setFill();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(shape, round, round).fill();
            }
            draw_centred(&weekday, (PILL_HEIGHT - size.height) / 2.0, width);
        }

        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_content_size(&self) -> NSSize {
            NSSize::new(DAY_BAR_WIDTH, COLUMN_HEIGHT)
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
            Some(NSString::from_str(&self.ivars().contents.borrow().description))
        }
    }
);

impl DayBar {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DayBarIvars::default());
        // SAFETY: this is NSView's normal way to be created.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }

    /// Changes what it shows. Does nothing if it is the same as before, so a
    /// tooltip being read isn't closed.
    pub fn set(&self, contents: DayBarContents) {
        let ivars = self.ivars();
        if *ivars.contents.borrow() == contents && ivars.has_tooltip.get() {
            return;
        }
        self.setToolTip(Some(&NSString::from_str(&contents.description)));
        ivars.has_tooltip.set(true);
        ivars.contents.replace(contents);
        self.setNeedsDisplay(true);
    }
}

// ----- Small drawing helpers -----

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// A bar with round corners at the top only, so it stands flat on its line.
fn bar(shape: NSRect) -> Retained<NSBezierPath> {
    let (left, bottom) = (shape.origin.x, shape.origin.y);
    let (right, top) = (left + shape.size.width, bottom + shape.size.height);
    let corner = BAR_CORNER.min(shape.size.height);
    let path = NSBezierPath::bezierPath();
    path.moveToPoint(NSPoint::new(left, bottom));
    // Each of these draws a line towards the first point, then rounds the
    // corner there on the way to the second.
    path.appendBezierPathWithArcFromPoint_toPoint_radius(
        NSPoint::new(left, top),
        NSPoint::new(right, top),
        corner,
    );
    path.appendBezierPathWithArcFromPoint_toPoint_radius(
        NSPoint::new(right, top),
        NSPoint::new(right, bottom),
        corner,
    );
    path.lineToPoint(NSPoint::new(right, bottom));
    path.closePath();
    path
}

fn text(words: &str, weight: f64, colour: Colour) -> Retained<NSAttributedString> {
    let font = theme::font(Typeface::Text, FONT_SIZE, weight);
    theme::styled(words, &font, &colour.ns(), 0.0)
}

fn draw_centred(text: &NSAttributedString, bottom: f64, width: f64) {
    let x = (width - text.size().width) / 2.0;
    text.drawAtPoint(NSPoint::new(x, bottom));
}
