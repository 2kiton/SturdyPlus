//! Controls drawn in Incline's style, which macOS doesn't have built in.
//!
//! - `PillButton`: a rounded button, either filled with colour (the main
//!   one) or outlined (the others). It comes in two sizes.
//! - `Toggle`: an on/off switch, green when on.
//! - `PhasePill`: a small tinted label such as "• FOCUS".
//! - `ProgressBar`: a thin rounded bar that fills up.
//!
//! Each draws itself with the colours and fonts from `theme.rs`, so it
//! follows Light and Dark Mode by itself.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibilityProgressIndicatorRole, NSAccessibilityStaticTextRole,
    NSAttributedStringNSStringDrawing, NSBezierPath, NSButton, NSButtonType, NSColor,
    NSControlStateValueOn, NSView,
};
use objc2_foundation::{NSAttributedString, NSNumber, NSPoint, NSRect, NSSize, NSString};

use crate::mac::theme::{self, Colour, NsColour, Typeface};

// ----- Pill button -----

/// How a `PillButton` looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Filled with a colour, with light words: the button to press.
    Filled(Colour),
    /// A thin outline with quiet words: the other choices.
    Outlined,
}

/// (height, font size, space either side of the words) for each size.
const REGULAR_BUTTON: (f64, f64, f64) = (36.0, 13.0, 18.0);
const SMALL_BUTTON: (f64, f64, f64) = (26.0, 12.0, 12.0);

pub struct ButtonIvars {
    style: Cell<ButtonStyle>,
    /// The smaller size, for buttons inside a list such as Settings.
    small: Cell<bool>,
    /// The narrowest it may be, so it doesn't jump as its words change.
    min_width: Cell<f64>,
}

define_class!(
    /// A rounded button. It is still a normal macOS button underneath, so
    /// keyboard shortcuts and VoiceOver work as usual; only the drawing is
    /// replaced.
    // SAFETY: NSButton allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ButtonIvars]
    pub struct PillButton;

    impl PillButton {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            // `isHighlighted` is true while the mouse is held down on it.
            let pressed = self.isHighlighted();
            let (fill, words, border) = match self.ivars().style.get() {
                ButtonStyle::Filled(colour) => (Some(colour.ns()), Colour::Canvas, None),
                ButtonStyle::Outlined => (
                    pressed.then(|| Colour::Surface2.ns()),
                    Colour::Muted,
                    Some(Colour::Line),
                ),
            };

            // Moved in by half a point so the outline isn't cut off.
            let shape = pill(bounds.size, 0.5);
            if let Some(fill) = fill {
                fill.setFill();
                shape.fill();
            }
            if let Some(border) = border {
                border.ns().setStroke();
                shape.setLineWidth(1.0);
                shape.stroke();
            }
            // A filled button darkens a little while pressed.
            if pressed && border.is_none() {
                NSColor::colorWithWhite_alpha(0.0, 0.18).setFill();
                shape.fill();
            }

            let text = self.styled_title(words);
            let size = text.size();
            text.drawAtPoint(NSPoint::new(
                (bounds.size.width - size.width) / 2.0,
                (bounds.size.height - size.height) / 2.0,
            ));
        }

        /// How big it would like to be, for layout.
        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_content_size(&self) -> NSSize {
            let (height, _, padding) = self.metrics();
            let words = self.styled_title(Colour::Ink).size().width;
            let width = (words + 2.0 * padding).ceil();
            NSSize::new(width.max(self.ivars().min_width.get()), height)
        }

        /// Draws from the top down, like most of AppKit, which makes centring
        /// the words simpler.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        // The ring shown around it when it is reached with the Tab key
        // (if "Keyboard navigation" is on in System Settings) follows the
        // pill shape.
        #[unsafe(method(drawFocusRingMask))]
        fn draw_focus_ring_mask(&self) {
            pill(self.bounds().size, 0.0).fill();
        }

        #[unsafe(method(focusRingMaskBounds))]
        fn focus_ring_mask_bounds(&self) -> NSRect {
            self.bounds()
        }
    }
);

impl PillButton {
    /// Creates a button that calls `action` on `target` when clicked.
    ///
    /// SAFETY: `target` must have a method for `action`.
    pub unsafe fn new(
        title: &str,
        style: ButtonStyle,
        action: Sel,
        target: &AnyObject,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ButtonIvars {
            style: Cell::new(style),
            small: Cell::new(false),
            min_width: Cell::new(0.0),
        });
        // SAFETY: this is NSButton's normal way to be created.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setTitle(&NSString::from_str(title));
        // SAFETY: the caller promises `target` has the method.
        unsafe {
            this.setTarget(Some(target));
            this.setAction(Some(action));
        }
        // No standard background; drawRect draws everything.
        this.setBordered(false);
        this
    }

    pub fn set_style(&self, style: ButtonStyle) {
        if self.ivars().style.replace(style) != style {
            redraw(self);
        }
    }

    /// Changes the words, resizing the button if they need more room.
    pub fn set_title(&self, title: &str) {
        let title = NSString::from_str(title);
        if self.title() != title {
            self.setTitle(&title);
            self.invalidateIntrinsicContentSize();
            redraw(self);
        }
    }

    pub fn set_min_width(&self, width: f64) {
        self.ivars().min_width.set(width);
        self.invalidateIntrinsicContentSize();
    }

    /// Greys the button out and stops it working, or brings it back.
    pub fn set_usable(&self, usable: bool) {
        self.setEnabled(usable);
        self.setAlphaValue(if usable { 1.0 } else { 0.4 });
    }

    /// Switches to the smaller size.
    pub fn make_small(&self) {
        self.ivars().small.set(true);
        self.invalidateIntrinsicContentSize();
    }

    /// (height, font size, space either side of the words).
    fn metrics(&self) -> (f64, f64, f64) {
        if self.ivars().small.get() {
            SMALL_BUTTON
        } else {
            REGULAR_BUTTON
        }
    }

    fn styled_title(&self, colour: Colour) -> Retained<NSAttributedString> {
        theme::styled(
            &self.title().to_string(),
            &theme::font(Typeface::Text, self.metrics().1, theme::SEMIBOLD),
            &colour.ns(),
            0.0,
        )
    }
}

// ----- On/off switch -----

const TOGGLE_WIDTH: f64 = 34.0;
const TOGGLE_HEIGHT: f64 = 20.0;
/// Space between the round knob and the edge of the track.
const KNOB_GAP: f64 = 2.0;

define_class!(
    /// An on/off switch: a green track with the knob on the right when on,
    /// a grey one with the knob on the left when off.
    ///
    /// Underneath it is a normal macOS tick box (a button of the "switch"
    /// type), so clicking, the space bar and VoiceOver work as usual. Its
    /// title isn't drawn, but VoiceOver reads it out, so give it one.
    // SAFETY: NSButton allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    pub struct Toggle;

    impl Toggle {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let size = self.bounds().size;
            let on = self.state() == NSControlStateValueOn;

            let track = pill(size, 0.0);
            // Faint rather than a paler grey, so the switch can still be made
            // out when it is off.
            if on { Colour::Moss } else { Colour::Faint }.ns().setFill();
            track.fill();
            if self.isHighlighted() {
                NSColor::colorWithWhite_alpha(0.0, 0.15).setFill();
                track.fill();
            }

            let knob_size = size.height - 2.0 * KNOB_GAP;
            let x = if on { size.width - KNOB_GAP - knob_size } else { KNOB_GAP };
            let knob = NSRect::new(NSPoint::new(x, KNOB_GAP), NSSize::new(knob_size, knob_size));
            NSColor::whiteColor().setFill();
            NSBezierPath::bezierPathWithOvalInRect(knob).fill();
        }

        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_content_size(&self) -> NSSize {
            NSSize::new(TOGGLE_WIDTH, TOGGLE_HEIGHT)
        }

        #[unsafe(method(drawFocusRingMask))]
        fn draw_focus_ring_mask(&self) {
            pill(self.bounds().size, 0.0).fill();
        }

        #[unsafe(method(focusRingMaskBounds))]
        fn focus_ring_mask_bounds(&self) -> NSRect {
            self.bounds()
        }
    }
);

impl Toggle {
    /// Creates a switch that calls `action` on `target` when flipped.
    /// `title` is what VoiceOver calls it.
    ///
    /// SAFETY: `target` must have a method for `action`.
    pub unsafe fn new(
        title: &str,
        action: Sel,
        target: &AnyObject,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: this is NSButton's normal way to be created.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        // A button that stays on or off when clicked, like a tick box.
        this.setButtonType(NSButtonType::Switch);
        this.setTitle(&NSString::from_str(title));
        this.setBordered(false);
        // SAFETY: the caller promises `target` has the method.
        unsafe {
            this.setTarget(Some(target));
            this.setAction(Some(action));
        }
        this
    }
}

// ----- Phase pill -----

const TAG_HEIGHT: f64 = 24.0;
const TAG_FONT_SIZE: f64 = 11.0;
const TAG_PADDING: f64 = 10.0;
const DOT_SIZE: f64 = 6.0;
/// Space between the dot and the words.
const DOT_GAP: f64 = 7.0;

pub struct PhasePillIvars {
    /// The phase's name as written, such as "Focus". It is shown in capitals.
    text: RefCell<String>,
    colour: Cell<Colour>,
    /// A filled dot while the timer runs, an empty ring while it waits.
    running: Cell<bool>,
}

define_class!(
    /// A small label tinted in the phase's colour, such as "• FOCUS".
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PhasePillIvars]
    pub struct PhasePill;

    impl PhasePill {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let ivars = self.ivars();
            let colour = ivars.colour.get();
            let size = self.bounds().size;

            colour.with_alpha(0.15).setFill();
            pill(size, 0.0).fill();

            // The dot, centred on the line.
            let dot_rect = NSRect::new(
                NSPoint::new(TAG_PADDING, (size.height - DOT_SIZE) / 2.0),
                NSSize::new(DOT_SIZE, DOT_SIZE),
            );
            colour.ns().set();
            if ivars.running.get() {
                NSBezierPath::bezierPathWithOvalInRect(dot_rect).fill();
            } else {
                let ring = NSBezierPath::bezierPathWithOvalInRect(inset(dot_rect, 0.75));
                ring.setLineWidth(1.5);
                ring.stroke();
            }

            let text = self.styled_text();
            let text_size = text.size();
            text.drawAtPoint(NSPoint::new(
                TAG_PADDING + DOT_SIZE + DOT_GAP,
                (size.height - text_size.height) / 2.0,
            ));
        }

        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_content_size(&self) -> NSSize {
            let words = self.styled_text().size().width;
            // Letter spacing adds space after the last letter too; take it
            // back off so the pill looks even.
            let width = TAG_PADDING + DOT_SIZE + DOT_GAP + words - tag_kern() + TAG_PADDING;
            NSSize::new(width.ceil(), TAG_HEIGHT)
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        // --- For VoiceOver, which can't see what drawRect draws ---

        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        /// "Text", so VoiceOver simply reads it out.
        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSString>> {
            // SAFETY: a constant provided by macOS.
            Some(unsafe { NSAccessibilityStaticTextRole }.retain())
        }

        /// What is read out, such as "Focus, timer running". The dot shows
        /// whether it is running, so that is said in words here.
        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            let ivars = self.ivars();
            let state = if ivars.running.get() {
                "timer running"
            } else {
                "timer stopped"
            };
            Some(NSString::from_str(&format!("{}, {state}", ivars.text.borrow())))
        }
    }
);

impl PhasePill {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PhasePillIvars {
            text: RefCell::new(String::new()),
            colour: Cell::new(Colour::Moss),
            running: Cell::new(false),
        });
        // SAFETY: this is NSView's normal way to be created.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }

    /// Changes what it shows. Only redraws if something is different.
    pub fn set(&self, text: &str, colour: Colour, running: bool) {
        let ivars = self.ivars();
        let new_text = *ivars.text.borrow() != text;
        if new_text {
            *ivars.text.borrow_mut() = text.to_owned();
            self.invalidateIntrinsicContentSize();
        }
        let new_colour = ivars.colour.replace(colour) != colour;
        let new_dot = ivars.running.replace(running) != running;
        if new_text || new_colour || new_dot {
            self.setNeedsDisplay(true);
        }
    }

    fn styled_text(&self) -> Retained<NSAttributedString> {
        theme::styled(
            &self.ivars().text.borrow().to_uppercase(),
            &theme::font(Typeface::Text, TAG_FONT_SIZE, theme::BOLD),
            &self.ivars().colour.get().ns(),
            tag_kern(),
        )
    }
}

/// Incline spreads small capitals out by 0.14 of the font size.
fn tag_kern() -> f64 {
    TAG_FONT_SIZE * 0.14
}

// ----- Progress bar -----

const BAR_HEIGHT: f64 = 8.0;

pub struct ProgressIvars {
    /// From 0 (empty) to 1 (full).
    fraction: Cell<f64>,
    colour: Cell<Colour>,
}

define_class!(
    /// A thin rounded bar showing how much of the phase is done.
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ProgressIvars]
    pub struct ProgressBar;

    impl ProgressBar {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let size = self.bounds().size;
            Colour::Surface2.ns().setFill();
            pill(size, 0.0).fill();

            let fraction = self.ivars().fraction.get();
            if fraction > 0.0 {
                // Never narrower than it is tall, so the start is a neat dot
                // rather than a squashed sliver.
                let width = (size.width * fraction).max(size.height);
                self.ivars().colour.get().ns().setFill();
                pill(NSSize::new(width, size.height), 0.0).fill();
            }
        }

        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_content_size(&self) -> NSSize {
            // -1 means "no preference": the layout decides the width.
            NSSize::new(-1.0, BAR_HEIGHT)
        }

        // --- For VoiceOver, which can't see what drawRect draws ---

        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        /// "Progress indicator", so VoiceOver reads the value as a percentage.
        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSString>> {
            // SAFETY: a constant provided by macOS.
            Some(unsafe { NSAccessibilityProgressIndicatorRole }.retain())
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            Some(NSString::from_str("Progress through this phase"))
        }

        #[unsafe(method_id(accessibilityValue))]
        fn accessibility_value(&self) -> Option<Retained<AnyObject>> {
            Some(NSNumber::new_f64(self.ivars().fraction.get()).into())
        }

        #[unsafe(method_id(accessibilityMinValue))]
        fn accessibility_min_value(&self) -> Option<Retained<AnyObject>> {
            Some(NSNumber::new_f64(0.0).into())
        }

        #[unsafe(method_id(accessibilityMaxValue))]
        fn accessibility_max_value(&self) -> Option<Retained<AnyObject>> {
            Some(NSNumber::new_f64(1.0).into())
        }
    }
);

impl ProgressBar {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ProgressIvars {
            fraction: Cell::new(0.0),
            colour: Cell::new(Colour::Moss),
        });
        // SAFETY: this is NSView's normal way to be created.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }

    pub fn set(&self, fraction: f64, colour: Colour) {
        let ivars = self.ivars();
        let moved = ivars.fraction.replace(fraction) != fraction;
        let recoloured = ivars.colour.replace(colour) != colour;
        if moved || recoloured {
            self.setNeedsDisplay(true);
        }
    }
}

// ----- Shared drawing helpers -----

/// Asks for a view to be drawn again. (Buttons have an old method with the
/// same name that does something else, so this makes sure the view one is
/// used.)
fn redraw(view: &NSView) {
    view.setNeedsDisplay(true);
}

/// A rectangle with fully rounded ends, filling `size`, moved in by `inset`
/// on every side.
fn pill(size: NSSize, inset_by: f64) -> Retained<NSBezierPath> {
    let rect = inset(NSRect::new(NSPoint::ZERO, size), inset_by);
    let radius = rect.size.height / 2.0;
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius)
}

/// A rectangle shrunk by `by` on every side.
fn inset(rect: NSRect, by: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(rect.origin.x + by, rect.origin.y + by),
        NSSize::new(rect.size.width - 2.0 * by, rect.size.height - 2.0 * by),
    )
}
