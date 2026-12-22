//! Building blocks for a page of settings in Incline's style:
//!
//! - `Card`: a white rounded box holding rows, with thin lines between them.
//! - `FlippedView`: a plain container whose contents start at the top, which
//!   a scrolling page needs.
//!
//! `settings_window.rs` puts these together.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBezierPath, NSLayoutAttribute, NSStackView, NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::mac::theme::{Colour, NsColour};

/// How round the card's corners are, in points.
const CORNER_RADIUS: f64 = 16.0;
/// Space between a row's words and the card's left and right edges, which
/// the lines between rows also keep clear of.
pub const CARD_INSET: f64 = 16.0;

define_class!(
    /// A white rounded box with a thin border, holding rows one above the
    /// other. A hairline is drawn between each pair of rows.
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<Retained<NSStackView>>]
    pub struct Card;

    impl Card {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            // Moved in by half a point so the border isn't cut off.
            let bounds = self.bounds();
            let box_rect = NSRect::new(
                NSPoint::new(0.5, 0.5),
                NSSize::new(bounds.size.width - 1.0, bounds.size.height - 1.0),
            );
            let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                box_rect,
                CORNER_RADIUS,
                CORNER_RADIUS,
            );
            Colour::Surface.ns().setFill();
            shape.fill();
            Colour::Line.ns().setStroke();
            shape.setLineWidth(1.0);
            shape.stroke();

            // A line under every row but the last.
            Colour::LineSoft.ns().setFill();
            let rows = self.rows().arrangedSubviews();
            for row in rows.iter().take(rows.len().saturating_sub(1)) {
                let frame = self.convertRect_fromView(row.frame(), Some(self.rows()));
                // The card is drawn top-down (see `isFlipped`), so a row's
                // bottom edge is its top plus its height.
                let y = frame.origin.y + frame.size.height;
                NSBezierPath::fillRect(NSRect::new(
                    NSPoint::new(CARD_INSET, y - 0.5),
                    NSSize::new(bounds.size.width - 2.0 * CARD_INSET, 1.0),
                ));
            }
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// Called when the rows have been placed. They may have moved, so the
        /// lines between them are drawn again.
        #[unsafe(method(layout))]
        fn layout(&self) {
            // SAFETY: NSView's own `layout` places the rows.
            let () = unsafe { msg_send![super(self), layout] };
            self.setNeedsDisplay(true);
        }
    }
);

impl Card {
    /// An empty card, `width` points wide. Add rows with `set_rows`.
    pub fn new(width: f64, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(OnceCell::new());
        // SAFETY: this is NSView's normal way to be created.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };

        let rows = NSStackView::new(mtm);
        rows.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        rows.setAlignment(NSLayoutAttribute::Leading);
        rows.setSpacing(0.0);
        rows.setTranslatesAutoresizingMaskIntoConstraints(false);
        this.addSubview(&rows);
        pin_inside(&rows, &this);
        this.widthAnchor()
            .constraintEqualToConstant(width)
            .setActive(true);
        let _ = this.ivars().set(rows);
        this
    }

    /// Replaces the card's rows.
    pub fn set_rows(&self, rows: &[&NSView]) {
        let stack = self.rows();
        for old in stack.arrangedSubviews() {
            old.removeFromSuperview();
        }
        for row in rows {
            stack.addArrangedSubview(row);
        }
        self.setNeedsDisplay(true);
    }

    fn rows(&self) -> &NSStackView {
        self.ivars().get().expect("set in `new`")
    }
}

define_class!(
    /// A plain container that lays out from the top down. A scrolling page
    /// needs this, or it starts scrolled to the bottom.
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    pub struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    /// A container holding just `content`, which fills it.
    pub fn around(content: &NSView, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: this is NSView's normal way to be created.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        content.setTranslatesAutoresizingMaskIntoConstraints(false);
        this.addSubview(content);
        pin_inside(content, &this);
        this
    }
}

/// Makes `inner` fill `outer` exactly.
fn pin_inside(inner: &NSView, outer: &NSView) {
    let constraints = [
        inner
            .topAnchor()
            .constraintEqualToAnchor(&outer.topAnchor()),
        inner
            .bottomAnchor()
            .constraintEqualToAnchor(&outer.bottomAnchor()),
        inner
            .leadingAnchor()
            .constraintEqualToAnchor(&outer.leadingAnchor()),
        inner
            .trailingAnchor()
            .constraintEqualToAnchor(&outer.trailingAnchor()),
    ];
    for constraint in constraints {
        constraint.setActive(true);
    }
}
