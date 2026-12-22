//! The small timer window: phase name, countdown, progress and buttons.
//!
//! This file only builds the window and updates its text. Button clicks are
//! sent to `app.rs`, which owns the timer and decides what happens.

use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSLayoutAttribute, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView, NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSPoint, NSRect, NSSize, NSString, ns_string};

use crate::logic::timer::{PomodoroTimer, format_countdown};
use crate::logic::labels;
use crate::mac::theme::{self, Colour, NsColour, Typeface};
use crate::mac::widgets::{ButtonStyle, PhasePill, PillButton, ProgressBar};

// Sizes are in points, macOS's unit of length (1 point = 2 pixels on Retina).
const WINDOW_WIDTH: f64 = 300.0;
const PADDING: f64 = 24.0;
/// The title bar is see-through and the contents run up behind it, so the
/// top needs extra room to keep clear of the close and minimise buttons.
const TITLE_BAR_ROOM: f64 = 28.0;
const COUNTDOWN_FONT_SIZE: f64 = 60.0;
const PROGRESS_FONT_SIZE: f64 = 12.0;
/// Wide enough for "Resume", so the buttons don't shift when the text changes.
const START_BUTTON_WIDTH: f64 = 104.0;
/// The same, for "Hide Pet" and "Show Pet".
const PET_BUTTON_WIDTH: f64 = 84.0;
/// Shown when hovering over the pet button while it is greyed out.
const PET_LOCKED_HINT: &str =
    "The pet stays out from the start of a focus session until your break is over.";

/// The window, plus the parts of it whose contents change.
pub struct TimerWindow {
    window: Retained<NSWindow>,
    phase_pill: Retained<PhasePill>,
    countdown_label: Retained<NSTextField>,
    progress_bar: Retained<ProgressBar>,
    progress_label: Retained<NSTextField>,
    start_button: Retained<PillButton>,
    pet_button: Retained<PillButton>,
}

impl TimerWindow {
    /// Builds the window without showing it.
    ///
    /// `target` is the object that receives button clicks. It must have the
    /// methods `startOrPause:`, `skipPhase:`, `resetPhase:`, `togglePet:`,
    /// `showStats:` and `showSettings:`.
    pub fn new(target: &AnyObject, mtm: MainThreadMarker) -> Self {
        // --- What it shows ---
        let phase_pill = PhasePill::new(mtm);

        // The countdown's font, JetBrains Mono, has equally wide digits, so
        // it doesn't wobble as it changes. Its look is set in `update`.
        let countdown_label = label(mtm);

        let progress_bar = ProgressBar::new(mtm);

        let progress_label = label(mtm);
        progress_label.setFont(Some(&theme::font(
            Typeface::Text,
            PROGRESS_FONT_SIZE,
            theme::MEDIUM,
        )));
        progress_label.setTextColor(Some(&Colour::Muted.ns()));

        // --- Buttons ---
        // SAFETY: `target` has every action used here; see above.
        let (reset_button, start_button, skip_button, pet_button, stats_button, settings_button) = unsafe {
            (
                PillButton::new(
                    "Reset",
                    ButtonStyle::Outlined,
                    sel!(resetPhase:),
                    target,
                    mtm,
                ),
                PillButton::new(
                    "Start",
                    ButtonStyle::Filled(Colour::MossButton),
                    sel!(startOrPause:),
                    target,
                    mtm,
                ),
                PillButton::new("Skip", ButtonStyle::Outlined, sel!(skipPhase:), target, mtm),
                PillButton::new(
                    labels::pet_button_text(true),
                    ButtonStyle::Outlined,
                    sel!(togglePet:),
                    target,
                    mtm,
                ),
                // The same windows as "Stats…" and "Settings…" in the menu
                // bar countdown, easier to find here.
                PillButton::new(
                    "Stats",
                    ButtonStyle::Outlined,
                    sel!(showStats:),
                    target,
                    mtm,
                ),
                PillButton::new(
                    "Settings",
                    ButtonStyle::Outlined,
                    sel!(showSettings:),
                    target,
                    mtm,
                ),
            )
        };
        // "\r" is the Return key.
        start_button.setKeyEquivalent(ns_string!("\r"));
        start_button.set_min_width(START_BUTTON_WIDTH);
        pet_button.make_small();
        pet_button.set_min_width(PET_BUTTON_WIDTH);
        stats_button.make_small();
        settings_button.make_small();

        // --- Layout: two rows of buttons inside a column ---
        let buttons = NSStackView::stackViewWithViews(
            &NSArray::from_slice(&[
                as_view(&**reset_button),
                as_view(&**start_button),
                as_view(&**skip_button),
            ]),
            mtm,
        );
        buttons.setSpacing(8.0);
        // The smaller buttons, under the main ones.
        let small_buttons = NSStackView::stackViewWithViews(
            &NSArray::from_slice(&[
                as_view(&**pet_button),
                as_view(&**stats_button),
                as_view(&**settings_button),
            ]),
            mtm,
        );
        small_buttons.setSpacing(8.0);

        let column = NSStackView::stackViewWithViews(
            &NSArray::from_slice(&[
                as_view(&phase_pill),
                as_view(&countdown_label),
                as_view(&progress_bar),
                as_view(&progress_label),
                &buttons,
                &small_buttons,
            ]),
            mtm,
        );
        column.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        column.setAlignment(NSLayoutAttribute::CenterX);
        column.setSpacing(10.0);
        column.setCustomSpacing_afterView(2.0, &phase_pill);
        column.setCustomSpacing_afterView(14.0, &countdown_label);
        column.setCustomSpacing_afterView(20.0, &progress_label);
        column.setCustomSpacing_afterView(12.0, &buttons);
        column.setEdgeInsets(NSEdgeInsets {
            top: TITLE_BAR_ROOM + 4.0,
            left: PADDING,
            bottom: PADDING,
            right: PADDING,
        });
        column
            .widthAnchor()
            .constraintEqualToConstant(WINDOW_WIDTH)
            .setActive(true);
        // The bar stretches across the column, inside the padding.
        progress_bar
            .widthAnchor()
            .constraintEqualToConstant(WINDOW_WIDTH - 2.0 * PADDING)
            .setActive(true);

        let window = empty_window(mtm);
        window.setContentView(Some(&column));
        window.setContentSize(column.fittingSize());

        // Start in the middle of the screen, or where the window was last
        // time. macOS saves and restores the position under this name. With
        // several displays, it may use the matching spot on the active one.
        window.center();
        window.setFrameAutosaveName(ns_string!("TimerWindow"));

        Self {
            window,
            phase_pill,
            countdown_label,
            progress_bar,
            progress_label,
            start_button,
            pet_button,
        }
    }

    /// Shows the window in front of others, reopening it if it was closed.
    pub fn show(&self) {
        self.window.makeKeyAndOrderFront(None);
    }

    /// Updates everything to match the timer, and whether the pet is out.
    pub fn update(&self, timer: &PomodoroTimer, pet_visible: bool, now: Duration) {
        // Moss green for focus, citrus gold for breaks.
        let colour = theme::phase_colour(timer.phase());

        self.phase_pill.set(
            labels::phase_name(timer.phase()),
            colour,
            timer.is_running(),
        );

        // Big bold digits, pulled slightly closer together, as in Incline.
        // This runs several times a second, so the text is only rebuilt when
        // the time shown changes.
        let countdown = NSString::from_str(&format_countdown(timer.remaining(now)));
        if self.countdown_label.stringValue() != countdown {
            self.countdown_label
                .setAttributedStringValue(&theme::styled(
                    &countdown.to_string(),
                    &theme::font(Typeface::Mono, COUNTDOWN_FONT_SIZE, theme::BOLD),
                    &Colour::Ink.ns(),
                    -0.025 * COUNTDOWN_FONT_SIZE,
                ));
        }

        self.progress_bar.set(timer.fraction_done(now), colour);
        self.progress_label
            .setStringValue(&NSString::from_str(&labels::progress_text(timer)));

        self.start_button
            .set_title(labels::start_button_text(timer));
        self.start_button
            .set_style(ButtonStyle::Filled(theme::phase_button_colour(
                timer.phase(),
            )));

        self.pet_button
            .set_title(labels::pet_button_text(pet_visible));
        let can_hide = timer.pet_can_hide();
        // This runs several times a second, so leave the button alone unless
        // something changed.
        if self.pet_button.isEnabled() != can_hide {
            self.pet_button.set_usable(can_hide);
            let hint = (!can_hide).then(|| NSString::from_str(PET_LOCKED_HINT));
            self.pet_button.setToolTip(hint.as_deref());
        }
    }
}

// ----- Small helpers -----

/// Creates a window with a title bar but nothing in it.
fn empty_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    // Leaving out `Resizable` keeps the window at its fixed size.
    // `FullSizeContentView` lets the cream background run up behind the
    // title bar, so the window looks like one card.
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::FullSizeContentView;
    // The size is a placeholder; it is set once the contents are known.
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WINDOW_WIDTH, 200.0));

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
    // By default macOS destroys a window when it is closed. We keep it, so it
    // can be reopened. SAFETY: `TimerWindow` owns it and frees it normally.
    unsafe { window.setReleasedWhenClosed(false) };
    // The title is still set, for the Window menu and Mission Control, but
    // not shown, and the title bar takes the window's colour.
    window.setTitle(ns_string!("Sturdy+"));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);
    window.setBackgroundColor(Some(&Colour::Canvas.ns()));
    // With no visible title bar, let the window be dragged from anywhere
    // that isn't a button.
    window.setMovableByWindowBackground(true);
    window
}

/// Creates an empty piece of text that can't be edited.
fn label(mtm: MainThreadMarker) -> Retained<NSTextField> {
    NSTextField::labelWithString(ns_string!(""), mtm)
}

/// Labels and buttons are both kinds of view. A list needs all its items to
/// be the same type, so this treats each one as a plain view.
fn as_view<T: AsRef<NSView>>(item: &T) -> &NSView {
    item.as_ref()
}
