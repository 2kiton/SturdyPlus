//! The box in the Settings window that previews the pet's picture. A
//! picture file dragged from Finder can be dropped onto it.
//!
//! What happens to a dropped file is up to `settings_window.rs`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBezierPath, NSDragOperation, NSDraggingDestination, NSDraggingInfo, NSPasteboardTypeFileURL,
    NSView,
};
use objc2_foundation::{NSArray, NSObjectProtocol, NSPoint, NSRect, NSSize, NSURL};

use crate::mac::pet_image::{FILE_TYPES, PetPicture};
use crate::mac::theme::{Colour, NsColour};

/// The box's width and height, in points.
pub const WELL_SIZE: f64 = 72.0;
/// Space between the box's edge and the picture.
const INSET: f64 = 8.0;
const CORNER_RADIUS: f64 = 14.0;

pub struct WellState {
    picture: RefCell<PetPicture>,
    /// Called with the file dropped onto the box.
    on_drop: Box<dyn Fn(PathBuf)>,
    /// Whether a picture is being dragged over the box, which outlines it.
    highlighted: Cell<bool>,
}

define_class!(
    // SAFETY: NSView allows subclasses, and this one has no custom clean-up
    // code.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WellState]
    pub struct PictureWell;

    impl PictureWell {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                bounds.inset(1.0),
                CORNER_RADIUS,
                CORNER_RADIUS,
            );
            Colour::Surface2.ns().setFill();
            shape.fill();
            // Outlined in green while a picture is dragged over it.
            if self.ivars().highlighted.get() {
                Colour::Moss.ns().setStroke();
                shape.setLineWidth(2.0);
            } else {
                Colour::Line.ns().setStroke();
            }
            shape.stroke();
            // Shown the way the picture faces, unflipped.
            self.ivars().picture.borrow().draw(bounds.inset(INSET), false);
        }
    }

    unsafe impl NSObjectProtocol for PictureWell {}

    // Dragging files onto the box. macOS calls these as the drag goes on.
    unsafe impl NSDraggingDestination for PictureWell {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if dragged_picture(sender).is_some() {
                self.set_highlighted(true);
                NSDragOperation::Copy // Shows a green "+" by the mouse.
            } else {
                NSDragOperation::None
            }
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _sender: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.set_highlighted(false);
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.set_highlighted(false);
            match dragged_picture(sender) {
                Some(path) => {
                    (self.ivars().on_drop)(path);
                    true
                }
                None => false,
            }
        }
    }
);

/// Shrinks a rectangle. (macOS's own version, NSInsetRect, is a C function
/// the Rust library doesn't include.)
trait Inset {
    fn inset(self, by: f64) -> Self;
}

impl Inset for NSRect {
    /// The rectangle made smaller by `by` on every side.
    fn inset(self, by: f64) -> Self {
        NSRect::new(
            NSPoint::new(self.origin.x + by, self.origin.y + by),
            NSSize::new(self.size.width - 2.0 * by, self.size.height - 2.0 * by),
        )
    }
}

impl PictureWell {
    pub fn new(
        picture: PetPicture,
        on_drop: impl Fn(PathBuf) + 'static,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(WellState {
            picture: RefCell::new(picture),
            on_drop: Box::new(on_drop),
            highlighted: Cell::new(false),
        });
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WELL_SIZE, WELL_SIZE));
        // SAFETY: this is NSView's normal way to be created.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        // Ask macOS to offer the box files dragged from Finder.
        // SAFETY: a constant provided by macOS.
        let file_type = unsafe { NSPasteboardTypeFileURL };
        this.registerForDraggedTypes(&NSArray::from_slice(&[file_type]));
        this
    }

    /// Shows a different picture.
    pub fn set_picture(&self, picture: PetPicture) {
        self.ivars().picture.replace(picture);
        self.setNeedsDisplay(true);
    }

    fn set_highlighted(&self, highlighted: bool) {
        self.ivars().highlighted.set(highlighted);
        self.setNeedsDisplay(true);
    }
}

/// The picture file being dragged, if it is one of the kinds allowed.
fn dragged_picture(drag: &ProtocolObject<dyn NSDraggingInfo>) -> Option<PathBuf> {
    // SAFETY: a constant provided by macOS.
    let file_type = unsafe { NSPasteboardTypeFileURL };
    // Finder gives the file as a link such as "file:///Users/…/cat.gif".
    let link = drag.draggingPasteboard().stringForType(file_type)?;
    let path = PathBuf::from(NSURL::URLWithString(&link)?.path()?.to_string());
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    FILE_TYPES.contains(&extension.as_str()).then_some(path)
}
