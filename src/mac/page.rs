//! Small helpers for building a window that looks like a page: a cream
//! background with a big heading, and columns of text and cards.
//!
//! Used by `settings_window.rs` and `stats_window.rs`.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSLayoutAttribute, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView, NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use crate::mac::theme::{self, Colour, NsColour, Typeface};

/// Space between the page's contents and the edges of the window, in points.
pub const PAGE_PADDING: f64 = 24.0;

/// Creates the window, with a title bar and close button only.
pub fn empty_window(title: &str, mtm: MainThreadMarker) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
    // The size is a placeholder, to be set once the contents are known.
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(400.0, 400.0));
    // SAFETY: a normal window with valid settings.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // Keep the window when closed, so it can be reopened. SAFETY:
    // whoever asked for the window owns it and frees it normally.
    unsafe { window.setReleasedWhenClosed(false) };
    // The title is kept for the Window menu but not shown, as the page has
    // its own big heading. The title bar takes the window's cream colour.
    window.setTitle(&NSString::from_str(title));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);
    window.setBackgroundColor(Some(&Colour::Canvas.ns()));
    window
}

/// A column of views, left-aligned.
pub fn column(views: &[&NSView], spacing: f64, mtm: MainThreadMarker) -> Retained<NSStackView> {
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(views), mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    stack.setAlignment(NSLayoutAttribute::Leading);
    stack.setSpacing(spacing);
    stack
}

pub fn label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    NSTextField::labelWithString(&NSString::from_str(text), mtm)
}

/// Small grey text that wraps onto more lines when needed.
pub fn note(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let note = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    note.setFont(Some(&theme::font(Typeface::Text, 11.5, theme::REGULAR)));
    note.setTextColor(Some(&Colour::Muted.ns()));
    note
}

pub fn fixed_width(view: &NSView, width: f64) {
    view.widthAnchor()
        .constraintEqualToConstant(width)
        .setActive(true);
}

/// The big heading at the top of the page.
pub fn page_title(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let title = label(text, mtm);
    title.setFont(Some(&theme::font(Typeface::Display, 26.0, theme::BOLD)));
    title.setTextColor(Some(&Colour::Ink.ns()));
    title
}
