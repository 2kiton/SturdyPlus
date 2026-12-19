//! The Stats window: how much the user focused on each day of a week.
//!
//! It only displays things. `app.rs` gives it the history from the focus log
//! whenever that changes, and `logic/stats.rs` works out the numbers.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSLayoutAttribute, NSStackView, NSStackViewDistribution,
    NSStackViewGravity, NSTextField, NSView, NSWindow,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSObject, NSString, ns_string};

use crate::logic::day::Day;
use crate::logic::stats::{self, History, WEEKDAYS, Week};
use crate::mac::cards::{CARD_INSET, Card};
use crate::mac::day_bar::{DAY_BAR_WIDTH, DayBar, DayBarContents};
use crate::mac::page::{self, PAGE_PADDING, column, fixed_width, label, note, page_title};
use crate::mac::theme::{self, Colour, Typeface};
use crate::mac::widgets::{ButtonStyle, PillButton};

const CARD_WIDTH: f64 = 7.0 * DAY_BAR_WIDTH + 2.0 * CARD_INSET;

/// The numbers under the chart.
const NUMBERS: [&str; 3] = ["Focus time", "Sessions finished", "Average active day"];

const EXPLANATION: &str = "Only time with the focus timer running counts, not pauses or breaks.";

pub struct StatsState {
    history: RefCell<History>,
    /// Set by `update`, which is always called before the window is shown.
    today: Cell<Option<Day>>,
    /// Which week is on show: 0 is this week, 1 is last week, and so on.
    weeks_back: Cell<u32>,
    /// Set straight after creation, as the buttons need to refer back to
    /// this object to send it their clicks.
    parts: OnceCell<Parts>,
}

/// The window, and the parts of it that change.
struct Parts {
    window: Retained<NSWindow>,
    week_label: Retained<NSTextField>,
    dates_label: Retained<NSTextField>,
    earlier: Retained<PillButton>,
    later: Retained<PillButton>,
    /// Monday first.
    bars: Vec<Retained<DayBar>>,
    /// In the order of `NUMBERS`.
    numbers: Vec<Retained<NSTextField>>,
}

define_class!(
    // SAFETY: NSObject has no special rules for subclasses, and this type
    // has no custom clean-up code.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = StatsState]
    pub struct StatsWindow;

    // Clicks on the arrows.
    impl StatsWindow {
        #[unsafe(method(showEarlier:))]
        fn show_earlier(&self, _sender: Option<&AnyObject>) {
            let weeks_back = &self.ivars().weeks_back;
            weeks_back.set(weeks_back.get() + 1);
            self.refresh();
        }

        #[unsafe(method(showLater:))]
        fn show_later(&self, _sender: Option<&AnyObject>) {
            let weeks_back = &self.ivars().weeks_back;
            weeks_back.set(weeks_back.get().saturating_sub(1));
            self.refresh();
        }
    }
);

impl StatsWindow {
    /// Builds the window without showing it.
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(StatsState {
            history: RefCell::new(History::new()),
            today: Cell::new(None),
            weeks_back: Cell::new(0),
            parts: OnceCell::new(),
        });
        // SAFETY: calls NSObject's normal `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let parts = this.build();
        let _ = this.ivars().parts.set(parts);
        this
    }

    pub fn is_visible(&self) -> bool {
        self.parts().window.isVisible()
    }

    /// Gives it the latest history to show.
    pub fn update(&self, history: History, today: Day) {
        self.ivars().history.replace(history);
        self.ivars().today.set(Some(today));
        self.refresh();
    }

    /// Shows the window in front. Opening it always starts at this week.
    pub fn show(&self) {
        if !self.is_visible() {
            self.ivars().weeks_back.set(0);
            self.refresh();
        }
        self.parts().window.makeKeyAndOrderFront(None);
        NSApplication::sharedApplication(self.mtm()).activate();
    }

    fn parts(&self) -> &Parts {
        self.ivars().parts.get().expect("set in `new`")
    }

    // ----- Building the window -----

    fn build(&self) -> Parts {
        let mtm = self.mtm();

        // --- Which week, and the arrows ---
        let week_label = label("", mtm);
        week_label.setFont(Some(&theme::font(Typeface::Text, 15.0, theme::SEMIBOLD)));
        week_label.setTextColor(Some(&Colour::Ink.ns()));
        let dates_label = note("", mtm);
        let earlier = self.arrow("←", "Earlier week", sel!(showEarlier:));
        let later = self.arrow("→", "Later week", sel!(showLater:));

        let week = NSStackView::new(mtm);
        week.setAlignment(NSLayoutAttribute::CenterY);
        let words = column(&[&week_label, &dates_label], 2.0, mtm);
        week.addView_inGravity(&words, NSStackViewGravity::Leading);
        week.addView_inGravity(&earlier, NSStackViewGravity::Trailing);
        week.addView_inGravity(&later, NSStackViewGravity::Trailing);
        fixed_width(&week, CARD_WIDTH);

        // --- The chart ---
        let bars: Vec<_> = WEEKDAYS.iter().map(|_| DayBar::new(mtm)).collect();
        let views: Vec<&NSView> = bars.iter().map(|bar| &***bar).collect();
        let chart = NSStackView::stackViewWithViews(&NSArray::from_slice(&views), mtm);
        chart.setSpacing(0.0);
        chart.setEdgeInsets(NSEdgeInsets {
            top: CARD_INSET,
            left: CARD_INSET,
            bottom: CARD_INSET - 2.0,
            right: CARD_INSET,
        });

        // --- The three numbers ---
        let mut numbers = Vec::new();
        let mut tiles = Vec::new();
        for name in NUMBERS {
            let number = label("", mtm);
            number.setFont(Some(&theme::font(Typeface::Display, 22.0, theme::BOLD)));
            number.setTextColor(Some(&Colour::Ink.ns()));
            tiles.push(column(&[&number, &note(name, mtm)], 2.0, mtm));
            numbers.push(number);
        }
        let views: Vec<&NSView> = tiles.iter().map(|tile| &***tile).collect();
        let tiles = NSStackView::stackViewWithViews(&NSArray::from_slice(&views), mtm);
        tiles.setDistribution(NSStackViewDistribution::FillEqually);
        tiles.setAlignment(NSLayoutAttribute::Top);
        tiles.setSpacing(12.0);
        tiles.setEdgeInsets(NSEdgeInsets {
            top: 14.0,
            left: CARD_INSET,
            bottom: 14.0,
            right: CARD_INSET,
        });
        fixed_width(&tiles, CARD_WIDTH);

        let card = Card::new(CARD_WIDTH, mtm);
        card.set_rows(&[&chart, &tiles]);

        // --- Put it together ---
        let title = page_title("Stats", mtm);
        let explanation = note(EXPLANATION, mtm);
        explanation.setPreferredMaxLayoutWidth(CARD_WIDTH);
        let contents = column(&[&title, &week, &card, &explanation], 12.0, mtm);
        contents.setCustomSpacing_afterView(16.0, &title);
        contents.setEdgeInsets(NSEdgeInsets {
            // The title bar already leaves room above.
            top: 4.0,
            left: PAGE_PADDING,
            bottom: PAGE_PADDING,
            right: PAGE_PADDING,
        });
        // Set outright; see the note in `settings_window.rs`.
        fixed_width(&contents, CARD_WIDTH + 2.0 * PAGE_PADDING);

        let window = page::empty_window("Sturdy+ Stats", mtm);
        window.setContentView(Some(&contents));
        window.setContentSize(contents.fittingSize());
        // In the middle of the screen, or where it was last time.
        window.center();
        window.setFrameAutosaveName(ns_string!("StatsWindow"));

        Parts {
            window,
            week_label,
            dates_label,
            earlier,
            later,
            bars,
            numbers,
        }
    }

    /// One of the two arrow buttons. `name` is for VoiceOver and the tooltip.
    fn arrow(&self, title: &str, name: &str, action: objc2::runtime::Sel) -> Retained<PillButton> {
        let target: &AnyObject = self.as_ref();
        // SAFETY: both actions used are defined above.
        let button =
            unsafe { PillButton::new(title, ButtonStyle::Outlined, action, target, self.mtm()) };
        button.make_small();
        let name = NSString::from_str(name);
        button.setToolTip(Some(&name));
        button.setAccessibilityLabel(Some(&name));
        button
    }

    // ----- Showing a week -----

    /// Makes everything match the chosen week.
    fn refresh(&self) {
        let state = self.ivars();
        let parts = self.parts();
        let Some(today) = state.today.get() else {
            return;
        };
        let history = state.history.borrow();
        let back = state.weeks_back.get();
        let week = Week::new(&history, today, back);

        let name = match back {
            0 => "This week".to_owned(),
            1 => "Last week".to_owned(),
            _ => format!("{back} weeks ago"),
        };
        parts.week_label.setStringValue(&NSString::from_str(&name));
        parts
            .dates_label
            .setStringValue(&NSString::from_str(&week.dates(today)));
        set_enabled(&parts.earlier, stats::has_earlier(&history, today, back));
        set_enabled(&parts.later, back > 0);

        for ((day, total), bar) in week.days().zip(&parts.bars) {
            let empty = total.focus.is_zero();
            bar.set(DayBarContents {
                weekday: &WEEKDAYS[day.weekday()][..3],
                time: if empty {
                    String::new()
                } else {
                    stats::short_time(total.focus)
                },
                height: week.bar_height(total),
                is_today: day == today,
                description: stats::describe(day, total),
            });
        }

        let numbers = [
            stats::short_time(week.focus()),
            week.sessions().to_string(),
            stats::short_time(week.average()),
        ];
        for (text, field) in numbers.iter().zip(&parts.numbers) {
            field.setStringValue(&NSString::from_str(text));
        }
    }
}

/// Greys out a button that has nowhere to go.
fn set_enabled(button: &PillButton, enabled: bool) {
    button.setEnabled(enabled);
    button.setAlphaValue(if enabled { 1.0 } else { 0.4 });
}
