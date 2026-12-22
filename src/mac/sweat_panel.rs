//! Draws the pet's tiny drops of sweat while it is being dragged.
//!
//! It is a separate window, a little bigger than the pet, so drops can fly
//! past the edges of the picture and clicks always pass through them. Where
//! the drops are is worked out in `logic/sweat.rs`.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSBezierPath, NSPanel, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::logic::pet::{PET_SIZE, Point};
use crate::logic::sweat::{SWEAT_REACH, SweatDrop};
use crate::mac::overlay;
use crate::mac::theme::{Colour, NsColour};

pub struct SweatPanel {
    panel: Retained<NSPanel>,
    view: Retained<SweatView>,
}

impl SweatPanel {
    /// Creates the window, hidden.
    pub fn new(mtm: MainThreadMarker) -> Self {
        let view = SweatView::new(mtm);
        let panel = overlay::new(&view, mtm);
        panel.setIgnoresMouseEvents(true);
        Self { panel, view }
    }

    /// Shows these drops around the pet, whose bottom-left corner is `pet`.
    /// Hides the window when there are none.
    pub fn update(&self, drops: &[SweatDrop], pet: Point) {
        if drops.is_empty() {
            self.hide();
            return;
        }
        self.panel
            .setFrameOrigin(NSPoint::new(pet.x - SWEAT_REACH, pet.y - SWEAT_REACH));
        self.view.ivars().replace(drops.to_vec());
        self.view.setNeedsDisplay(true);
        if !self.panel.isVisible() {
            self.panel.orderFrontRegardless();
        }
    }

    pub fn hide(&self) {
        if self.panel.isVisible() {
            self.panel.orderOut(None);
        }
    }
}

define_class!(
    /// The contents of the window: the drops on show.
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Vec<SweatDrop>>]
    struct SweatView;

    impl SweatView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            for drop in self.ivars().borrow().iter() {
                draw(drop);
            }
        }
    }
);

impl SweatView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RefCell::new(Vec::new()));
        let side = PET_SIZE + 2.0 * SWEAT_REACH;
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(side, side));
        // SAFETY: this is NSView's normal way to be created.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

/// Draws one drop from three blocks, to match the speech bubble's pixel
/// style: a square body, a narrow tip on top and a highlight in one corner.
fn draw(drop: &SweatDrop) {
    // Everything is in whole points, which keeps the square edges crisp.
    let x = (drop.position.x + SWEAT_REACH).round();
    let y = (drop.position.y + SWEAT_REACH).round();
    let fill = |left: f64, bottom: f64, width: f64, height: f64| {
        NSBezierPath::fillRect(NSRect::new(
            NSPoint::new(x + left, y + bottom),
            NSSize::new(width, height),
        ));
    };
    // The widths of the body, tip and highlight. The tip is centred.
    let (body, tip, shine) = if drop.small {
        (3.0, 1.0, 1.0)
    } else {
        (4.0, 2.0, 2.0)
    };
    Colour::Sweat.with_alpha(drop.opacity()).setFill();
    fill(0.0, 0.0, body, body);
    fill((body - tip) / 2.0, body, tip, 2.0);
    Colour::SweatShine.with_alpha(drop.opacity()).setFill();
    fill(0.0, body - shine, shine, shine);
}
