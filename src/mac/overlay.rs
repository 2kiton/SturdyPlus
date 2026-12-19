//! Creates the see-through windows for the pet, its speech bubble and its
//! drops of sweat.
//!
//! They float above other apps' windows, even full-screen ones. They have no
//! title bar or background, so only what is drawn in them can be seen.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSStatusWindowLevel, NSView, NSWindowAnimationBehavior,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};

/// Creates a hidden overlay window that is the same size as `contents`.
pub fn new(contents: &NSView, mtm: MainThreadMarker) -> Retained<NSPanel> {
    // "Nonactivating" means that clicking the pet doesn't take the keyboard
    // away from the app you are working in.
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        contents.frame(),
        style,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setContentView(Some(contents));

    // See-through. macOS lets clicks on fully transparent parts pass through
    // to whatever is underneath.
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(false);

    // Above normal windows, but below open menus.
    panel.setLevel(NSStatusWindowLevel);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces // On every desktop.
            | NSWindowCollectionBehavior::FullScreenAuxiliary // Over full-screen apps.
            | NSWindowCollectionBehavior::Stationary // Stays put in Mission Control.
            | NSWindowCollectionBehavior::IgnoresCycle, // Skipped by Cmd+`.
    );

    // Panels normally hide when you switch to another app.
    panel.setHidesOnDeactivate(false);
    // Hiding the app with Cmd+H puts the timer window away but leaves the pet
    // out. Without this, the pet's next words would bring the whole app back.
    panel.setCanHide(false);
    // Appear and disappear instantly, without macOS's zoom effect.
    panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
    // SAFETY: the `Retained` we return owns the window and frees it normally.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel
}
