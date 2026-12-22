//! The Stats window on Windows: how much the user focused on each day of a
//! week. The Windows twin of `mac/stats_window.rs` and `mac/day_bar.rs`.
//!
//! It only displays things. `app.rs` gives it the history from the focus log
//! whenever that changes, and `logic/stats.rs` works out the numbers and the
//! wording.
//!
//! The page (heading, card and note) is painted here. What a screen reader
//! needs to read, or the keyboard to reach, is a real control: the two arrow
//! buttons, and text controls for the week, each day, each number and the
//! note at the bottom, which are drawn here too (owner-drawn). Each day's control is named with the
//! whole day in words, which screen readers read and its tooltip shows.
//! Closing the window only hides it.
//!
//! Windows can call back into this window during its own calls, so no
//! `RefCell` here is kept borrowed across one.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BN_DOUBLECLICKED, BS_OWNERDRAW, CREATESTRUCTW, CW_USEDEFAULT, CreateWindowExW,
    DefWindowProcW, GWLP_USERDATA, GetClientRect, GetWindowLongPtrW, IDC_ARROW, IDCANCEL, IDOK,
    IsIconic, IsWindowVisible, KillTimer, LoadCursorW, RegisterClassExW, SW_HIDE, SW_RESTORE,
    SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, UIS_SET, UISF_HIDEFOCUS, WA_INACTIVE,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CLOSE, WM_COMMAND, WM_DPICHANGED,
    WM_DRAWITEM, WM_ERASEBKGND, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETFOCUS,
    WM_SETTINGCHANGE, WM_TIMER, WM_UPDATEUISTATE, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
};
use windows::core::{PCWSTR, w};

use crate::logic::day::Day;
use crate::logic::stats::{
    self, EARLIER_WEEK, EXPLANATION, History, LATER_WEEK, NUMBER_NAMES, WEEKDAYS, Week,
};
use crate::win::accessibility::{self, Role};
use crate::win::controls::{
    self, ButtonLook, FOCUS_ROOM, SS_OWNERDRAW, child, place_at, press_reliably, redraw, set_text,
};
use crate::win::draw::{self, Align, Canvas, Font, Painter, Typeface};
use crate::win::page::{self, CARD_INSET, Card, NOTE_FONT, PAGE_PADDING, TITLE_FONT};
use crate::win::settings_page::SMALL_BUTTON_FONT;
use crate::win::theme::{self, Colour};
use crate::win::tooltip::Tooltip;
use crate::win::{app, app_icon, clock};

/// The name Windows knows this kind of window by.
const CLASS_NAME: PCWSTR = w!("SturdyPlusStats");

/// A title bar with a close button, but no resizing, as on the Mac.
/// `WS_CLIPCHILDREN` stops the page being painted over the controls.
const WINDOW_STYLE_FLAGS: WINDOW_STYLE =
    WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);

/// Each control's number. The days add their place in the week (Monday is
/// 0), and the numbers their place in `NUMBER_NAMES`.
const ID_EARLIER: u16 = 10;
const ID_LATER: u16 = 11;
const ID_WEEK: u16 = 20;
const ID_DAY: u16 = 30;
const ID_NUMBER: u16 = 40;
const ID_EXPLANATION: u16 = 50;
/// What Windows sends when Enter or Escape is pressed.
const ID_ENTER: u16 = IDOK.0 as u16;
const ID_ESCAPE: u16 = IDCANCEL.0 as u16;
/// The timer that brings the window up to date when a new day begins.
const MIDNIGHT_ID: usize = 1;
/// It also goes off at least this often, as a day isn't always 24 hours
/// long: the clocks change twice a year in many places.
const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);

// ----- Sizes, in DIPs, matching the Mac's points -----

/// One day's column of the chart.
const DAY_WIDTH: f32 = 54.0;
const CARD_WIDTH: f32 = 7.0 * DAY_WIDTH + 2.0 * CARD_INSET;
const PAGE_WIDTH: f32 = CARD_WIDTH + 2.0 * PAGE_PADDING;
/// Space above the heading. Less than the sides, as the title bar is
/// already above it.
const TOP_PADDING: f32 = 16.0;
const TITLE_GAP: f32 = 16.0;
/// Space between the week's name, the card and the note.
const GAP: f32 = 12.0;
/// The arrows: their height, the room either side of the arrow, and the
/// space between them.
const ARROW_HEIGHT: f32 = 26.0;
const ARROW_PADDING: f32 = 12.0;
const ARROW_GAP: f32 = 8.0;

// Inside a day's column, measured from its top.
const COLUMN_HEIGHT: f32 = 172.0;
/// Room for the weekday, which the bars stand on top of.
const WEEKDAY_ROOM: f32 = 32.0;
const PILL_HEIGHT: f32 = 20.0;
const PILL_PADDING: f32 = 8.0;
const TALLEST_BAR: f32 = 112.0;
const BAR_WIDTH: f32 = 22.0;
const BAR_CORNER: f32 = 4.0;
/// Even a very short day shows at least this much.
const SHORTEST_BAR: f32 = 3.0;
const TEXT_GAP: f32 = 5.0;
/// Space between the chart and the numbers below it, either side of the
/// line between them.
const CHART_BOTTOM: f32 = CARD_INSET - 2.0;
const NUMBERS_PADDING: f32 = 14.0;
const NUMBERS_GAP: f32 = 12.0;

const WEEK_FONT: Font = Font {
    face: Typeface::Text,
    size: 15.0,
    weight: draw::SEMIBOLD,
    spacing: 0.0,
};
const NUMBER_FONT: Font = Font {
    face: Typeface::Display,
    size: 22.0,
    weight: draw::BOLD,
    spacing: 0.0,
};
/// The time and weekday in a day's column.
fn day_font(weight: u16) -> Font {
    Font {
        face: Typeface::Text,
        size: 11.0,
        weight,
        spacing: 0.0,
    }
}

/// Where everything goes, in DIPs from the top left of the window's inside.
#[derive(Clone, Debug, Default)]
struct Layout {
    title: D2D_RECT_F,
    week: D2D_RECT_F,
    earlier: D2D_RECT_F,
    later: D2D_RECT_F,
    card: Card,
    days: [D2D_RECT_F; 7],
    numbers: [D2D_RECT_F; 3],
    explanation: D2D_RECT_F,
    /// How tall the page is.
    height: f32,
}

/// What one day's column shows.
#[derive(Clone, Debug, Default, PartialEq)]
struct DayContents {
    /// Such as "Mon".
    weekday: &'static str,
    /// Such as "1h 5m". Empty when there was no focus time.
    time: String,
    /// From 0 (nothing) to 1 (full height).
    height: f32,
    is_today: bool,
    /// The whole day in words, for the tooltip and screen readers.
    description: String,
}

/// Everything the window shows for the week chosen.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    week: String,
    dates: String,
    /// Monday first.
    days: Vec<DayContents>,
    /// In the order of `NUMBER_NAMES`.
    numbers: [String; 3],
    has_earlier: bool,
    has_later: bool,
}

struct Controls {
    earlier: HWND,
    later: HWND,
    week: HWND,
    /// Monday first.
    days: Vec<HWND>,
    numbers: Vec<HWND>,
    explanation: HWND,
}

pub struct StatsWindow {
    hwnd: Cell<HWND>,
    controls: OnceCell<Controls>,
    /// One for each day, over its column.
    tooltips: OnceCell<Vec<Tooltip>>,
    painter: Rc<Painter>,
    history: RefCell<History>,
    /// Set by `update`, which is always called before the window is shown.
    today: Cell<Option<Day>>,
    /// Which week is on show: 0 is this week, 1 is last week, and so on.
    weeks_back: Cell<u32>,
    shown: RefCell<Shown>,
    layout: RefCell<Layout>,
    dark: Cell<bool>,
    /// The screen's dots per inch: 96 at normal size, 144 at 150%, and so on.
    dpi: Cell<u32>,
    /// The arrow that had keyboard focus when the user switched away.
    last_focus: Cell<HWND>,
}

impl StatsWindow {
    /// Builds the window without showing it.
    pub fn new(painter: Rc<Painter>) -> Rc<Self> {
        let this = Rc::new(Self {
            hwnd: Cell::new(HWND::default()),
            controls: OnceCell::new(),
            tooltips: OnceCell::new(),
            painter,
            history: RefCell::new(History::new()),
            today: Cell::new(None),
            weeks_back: Cell::new(0),
            shown: RefCell::new(Shown::default()),
            layout: RefCell::new(Layout::default()),
            dark: Cell::new(false),
            dpi: Cell::new(96),
            last_focus: Cell::new(HWND::default()),
        });
        // SAFETY: the class and window settings are valid. The window keeps
        // a pointer to `this`, which lives as long as the app (see `app.rs`),
        // and forgets it when the window is destroyed.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let (icon, small_icon) = app_icon::icons(instance);
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hIcon: icon,
                hIconSm: small_icon,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            RegisterClassExW(&class);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS_NAME,
                w!("Sturdy+ Stats"),
                WINDOW_STYLE_FLAGS,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                None,
                None,
                Some(instance),
                Some(Rc::as_ptr(&this).cast()),
            )
            .expect("Windows could not make the Stats window");
            this.hwnd.set(hwnd);
            let _ = this.controls.set(make_controls(hwnd, instance));
            // Each tooltip watches its day's column of this window. (The
            // day's own control lets the mouse through to the window.)
            let tooltips = (0..7).filter_map(|_| Tooltip::new(hwnd, "")).collect();
            let _ = this.tooltips.set(tooltips);
        }
        // Hide the keyboard focus ring until the keyboard is used, as dialog
        // boxes do. (Tab brings it back.)
        let hide_focus = (UISF_HIDEFOCUS << 16) | UIS_SET;
        // SAFETY: a plain call on our own window.
        unsafe {
            SendMessageW(
                this.hwnd.get(),
                WM_UPDATEUISTATE,
                Some(WPARAM(hide_focus as usize)),
                None,
            );
        }
        this.fit(None);
        this.apply_theme();
        this
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }

    pub fn is_visible(&self) -> bool {
        // SAFETY: a plain call on our own window.
        unsafe { IsWindowVisible(self.hwnd.get()) }.as_bool()
    }

    /// Gives it the latest history to show.
    pub fn update(&self, history: History, today: Day) {
        self.history.replace(history);
        self.today.set(Some(today));
        self.refresh();
    }

    /// Shows the window in front. Opening it always starts at this week.
    pub fn show(&self) {
        if !self.is_visible() {
            self.weeks_back.set(0);
            self.refresh();
        }
        let hwnd = self.hwnd.get();
        // SAFETY: plain calls on our own window.
        unsafe {
            let how = if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindow(hwnd, how);
            let _ = SetForegroundWindow(hwnd);
        }
        self.wait_for_midnight();
    }

    fn hide(&self) {
        // SAFETY: plain calls on our own window.
        unsafe {
            let _ = ShowWindow(self.hwnd.get(), SW_HIDE);
            // Nothing to keep up to date while hidden.
            let _ = KillTimer(Some(self.hwnd.get()), MIDNIGHT_ID);
        }
    }

    /// Sets a timer for just after midnight, when "today" moves on, or an
    /// hour from now if that is sooner. (The Mac has a notice for this;
    /// Windows doesn't.)
    fn wait_for_midnight(&self) {
        let day = Duration::from_secs(24 * 60 * 60);
        let since_midnight = clock::local_time(clock::now()).since_midnight;
        // A second late, so the clock has certainly reached the new day.
        let wait = (day.saturating_sub(since_midnight) + Duration::from_secs(1)).min(LONGEST_WAIT);
        // SAFETY: a plain call on our own window. The same number replaces
        // the old timer.
        unsafe {
            SetTimer(
                Some(self.hwnd.get()),
                MIDNIGHT_ID,
                wait.as_millis() as u32,
                None,
            )
        };
    }

    // ----- Showing a week -----

    /// Makes everything match the chosen week.
    fn refresh(&self) {
        let Some(today) = self.today.get() else {
            return;
        };
        let back = self.weeks_back.get();
        let new = {
            let history = self.history.borrow();
            let week = Week::new(&history, today, back);
            Shown {
                week: stats::week_name(back),
                dates: week.dates(today),
                days: week
                    .days()
                    .map(|(day, total)| DayContents {
                        weekday: &WEEKDAYS[day.weekday()][..3],
                        time: if total.focus.is_zero() {
                            String::new()
                        } else {
                            stats::short_time(total.focus)
                        },
                        height: week.bar_height(total) as f32,
                        is_today: day == today,
                        description: stats::describe(day, total),
                    })
                    .collect(),
                numbers: week.numbers(),
                has_earlier: stats::has_earlier(&history, today, back),
                has_later: back > 0,
            }
        };
        // Nothing changed: leave everything as it is, so a tooltip being
        // read isn't closed.
        let old = self.shown.replace(new.clone());
        if old == new {
            return;
        }

        let (Some(controls), Some(tooltips)) = (self.controls.get(), self.tooltips.get()) else {
            return;
        };
        // What screen readers read.
        set_text(controls.week, &format!("{}, {}", new.week, new.dates));
        for (index, day) in new.days.iter().enumerate() {
            if old.days.get(index) != Some(day) {
                set_text(controls.days[index], &day.description);
                if let Some(tooltip) = tooltips.get(index) {
                    tooltip.set_text(&day.description);
                }
            }
        }
        for ((name, number), &control) in NUMBER_NAMES.iter().zip(&new.numbers).zip(&controls.numbers)
        {
            set_text(control, &format!("{name}: {number}"));
        }

        // Greyed out when there is nowhere to go. If the arrow with focus
        // greys out, focus moves to the other one, or it would be lost.
        // SAFETY: plain calls on our own controls.
        unsafe {
            let focus = GetFocus();
            let _ = EnableWindow(controls.earlier, new.has_earlier);
            let _ = EnableWindow(controls.later, new.has_later);
            let other = if focus == controls.earlier {
                Some(controls.later)
            } else if focus == controls.later {
                Some(controls.earlier)
            } else {
                None
            };
            if let Some(other) = other
                && !IsWindowEnabled(focus).as_bool()
            {
                let target = IsWindowEnabled(other).as_bool().then_some(other);
                let _ = SetFocus(target.or(Some(self.hwnd.get())));
            }
        }
        self.redraw_all();
    }

    fn move_by(&self, weeks: i32) {
        let shown = self.shown.borrow().clone();
        let back = self.weeks_back.get();
        if weeks > 0 && shown.has_earlier {
            self.weeks_back.set(back + 1);
        } else if weeks < 0 && shown.has_later {
            self.weeks_back.set(back - 1);
        } else {
            return;
        }
        self.refresh();
    }

    // ----- Laying out -----

    /// Reads Light or Dark Mode and recolours everything to match.
    fn apply_theme(&self) {
        let dark = theme::apps_are_dark();
        self.dark.set(dark);
        theme::style_title_bar(self.hwnd.get(), dark);
        self.redraw_all();
    }

    fn redraw_all(&self) {
        // SAFETY: a plain call on our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), None, false) };
        if let Some(controls) = self.controls.get() {
            let all = [controls.earlier, controls.later, controls.week, controls.explanation];
            for &control in all.iter().chain(&controls.days).chain(&controls.numbers) {
                redraw(control);
            }
        }
    }

    /// Works out where everything goes.
    fn lay_out(&self) -> Layout {
        let painter = &self.painter;
        let height = |font| painter.measure("Ag", font).1;
        let left = PAGE_PADDING;
        let right = left + CARD_WIDTH;
        let mut layout = Layout::default();
        let mut y = TOP_PADDING;

        layout.title = draw::rect(left, y, CARD_WIDTH, height(TITLE_FONT));
        y += height(TITLE_FONT) + TITLE_GAP;

        // The week's name and dates, with the arrows on the right.
        let week_height = height(WEEK_FONT) + 2.0 + height(NOTE_FONT);
        let arrow_width = |arrow| {
            (painter.measure(arrow, SMALL_BUTTON_FONT).0 + 2.0 * ARROW_PADDING).ceil()
        };
        let arrow_top = y + (week_height - ARROW_HEIGHT) / 2.0;
        let later_width = arrow_width("→");
        layout.later = draw::rect(right - later_width, arrow_top, later_width, ARROW_HEIGHT);
        let earlier_width = arrow_width("←");
        let earlier_left = layout.later.left - ARROW_GAP - earlier_width;
        layout.earlier = draw::rect(earlier_left, arrow_top, earlier_width, ARROW_HEIGHT);
        layout.week = draw::rect(left, y, earlier_left - GAP - left, week_height);
        y += week_height + GAP;

        // The card: the chart, a line, then the three numbers.
        let card_top = y;
        let chart_top = card_top + CARD_INSET;
        for (index, area) in layout.days.iter_mut().enumerate() {
            let x = left + CARD_INSET + index as f32 * DAY_WIDTH;
            *area = draw::rect(x, chart_top, DAY_WIDTH, COLUMN_HEIGHT);
        }
        let divider = chart_top + COLUMN_HEIGHT + CHART_BOTTOM;
        let numbers_top = divider + NUMBERS_PADDING;
        let numbers_height = height(NUMBER_FONT) + 2.0 + height(NOTE_FONT);
        let inside = CARD_WIDTH - 2.0 * CARD_INSET;
        let tile_width = (inside - 2.0 * NUMBERS_GAP) / 3.0;
        for (index, area) in layout.numbers.iter_mut().enumerate() {
            let x = left + CARD_INSET + index as f32 * (tile_width + NUMBERS_GAP);
            *area = draw::rect(x, numbers_top, tile_width, numbers_height);
        }
        let card_bottom = numbers_top + numbers_height + NUMBERS_PADDING;
        layout.card = Card {
            area: D2D_RECT_F {
                left,
                top: card_top,
                right,
                bottom: card_bottom,
            },
            dividers: vec![divider],
        };
        y = card_bottom + GAP;

        let explanation_height = painter.measure_wrapped(EXPLANATION, NOTE_FONT, CARD_WIDTH);
        layout.explanation = draw::rect(left, y, CARD_WIDTH, explanation_height);
        y += explanation_height + PAGE_PADDING;
        layout.height = y.ceil();
        layout
    }

    /// Lays the page out, places the controls and sizes the window for the
    /// screen's scale. `suggested` is where Windows wants it after moving
    /// to a screen with another scale; otherwise it goes in the middle of
    /// the screen.
    fn fit(&self, suggested: Option<RECT>) {
        let hwnd = self.hwnd.get();
        // SAFETY: a plain call on our own window.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        self.dpi.set(dpi);
        let scale = dpi as f32 / 96.0;
        let px = |dips: f32| (dips * scale).round() as i32;
        let layout = self.lay_out();

        if let (Some(controls), Some(tooltips)) = (self.controls.get(), self.tooltips.get()) {
            // The arrows get room around them for their focus rings.
            for (control, area) in [(controls.earlier, layout.earlier), (controls.later, layout.later)]
            {
                let (left, top) = (px(area.left - FOCUS_ROOM), px(area.top - FOCUS_ROOM));
                let (right, bottom) = (px(area.right + FOCUS_ROOM), px(area.bottom + FOCUS_ROOM));
                place_at(control, left, top, right - left, bottom - top);
            }
            let place = |control, area: D2D_RECT_F| {
                // Each edge is rounded on its own, so the days' columns meet
                // without a gap between them.
                let (left, top) = (px(area.left), px(area.top));
                let (right, bottom) = (px(area.right), px(area.bottom));
                place_at(control, left, top, right - left, bottom - top);
                RECT {
                    left,
                    top,
                    right,
                    bottom,
                }
            };
            place(controls.week, layout.week);
            for (index, (&control, &area)) in controls.days.iter().zip(&layout.days).enumerate() {
                let pixels = place(control, area);
                if let Some(tooltip) = tooltips.get(index) {
                    tooltip.set_area(pixels);
                    tooltip.set_active(true);
                }
            }
            for (&control, &area) in controls.numbers.iter().zip(&layout.numbers) {
                place(control, area);
            }
            place(controls.explanation, layout.explanation);
        }

        // SAFETY: plain calls on our own window, with valid pointers.
        unsafe {
            // The room on the screen, leaving out the taskbar.
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let work = info.rcWork;
            // Room for the title bar and border.
            let mut frame = RECT::default();
            let _ = AdjustWindowRectExForDpi(
                &mut frame,
                WINDOW_STYLE_FLAGS,
                false,
                WINDOW_EX_STYLE::default(),
                dpi,
            );
            let width = px(PAGE_WIDTH) + frame.right - frame.left;
            let height = px(layout.height) + frame.bottom - frame.top;
            let (x, y) = match suggested {
                Some(rect) => (rect.left, rect.top),
                None => (
                    work.left + (work.right - work.left - width) / 2,
                    work.top + (work.bottom - work.top - height) / 2,
                ),
            };
            // Never with its title bar above the top of the screen.
            let y = y.min(work.bottom - height).max(work.top);
            let _ = SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        self.layout.replace(layout);
    }

    // ----- Messages from Windows -----

    fn handle(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => {
                // The low half of `wparam` is the control's number, the high
                // half what happened to it.
                let id = (wparam.0 & 0xffff) as u16;
                let event = ((wparam.0 >> 16) & 0xffff) as u32;
                self.command(id, event);
                Some(LRESULT(0))
            }
            WM_DRAWITEM => {
                // SAFETY: for this message, `lparam` points to a valid
                // description of what to draw.
                let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
                self.draw(item);
                Some(LRESULT(1))
            }
            WM_PAINT => {
                self.paint();
                Some(LRESULT(0))
            }
            // WM_PAINT covers the whole page, so skip Windows' own clearing,
            // which would flash white.
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_CLOSE => {
                self.hide();
                Some(LRESULT(0))
            }
            WM_TIMER if wparam.0 == MIDNIGHT_ID => {
                // Perhaps a new day: "today" moves on, and maybe to a new
                // week. (Nothing changes on screen if not.)
                app::update_stats();
                self.wait_for_midnight();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                // SAFETY: for this message, `lparam` points to where Windows
                // suggests the window goes.
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                self.fit(Some(suggested));
                self.redraw_all();
                Some(LRESULT(0))
            }
            WM_SETTINGCHANGE => {
                if theme::is_theme_change(lparam) {
                    self.apply_theme();
                }
                None
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xffff) as u32 == WA_INACTIVE {
                    // Remember which arrow had focus, to give it back later.
                    // SAFETY: a plain call.
                    self.last_focus.set(unsafe { GetFocus() });
                } else {
                    // The user came back. The window isn't kept up to date
                    // while another app is in front, so catch up, as on the
                    // Mac.
                    app::update_stats();
                }
                None
            }
            WM_SETFOCUS => {
                // The arrow that had focus last, if it can still be pressed.
                // Otherwise the window keeps focus, so Tab reaches the arrows.
                if let Some(controls) = self.controls.get() {
                    let last = self.last_focus.get();
                    // SAFETY: plain calls on our own controls.
                    unsafe {
                        if (last == controls.earlier || last == controls.later)
                            && IsWindowEnabled(last).as_bool()
                        {
                            let _ = SetFocus(Some(last));
                        }
                    }
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn command(&self, id: u16, event: u32) {
        // Owner-drawn buttons report fast clicks as double-clicks.
        let clicked = event == BN_CLICKED || event == BN_DOUBLECLICKED;
        match id {
            ID_EARLIER if clicked => self.move_by(1),
            ID_LATER if clicked => self.move_by(-1),
            ID_ENTER => {
                // Enter presses the arrow with focus, as Space does.
                let Some(controls) = self.controls.get() else {
                    return;
                };
                // SAFETY: a plain call.
                let focus = unsafe { GetFocus() };
                if focus == controls.earlier {
                    self.move_by(1);
                } else if focus == controls.later {
                    self.move_by(-1);
                }
            }
            ID_ESCAPE => self.hide(),
            _ => {}
        }
    }

    // ----- Drawing -----

    /// Paints the page: the heading and the card. (What is on the card, and
    /// the note under it, are controls, drawn in `draw`.)
    fn paint(&self) {
        let hwnd = self.hwnd.get();
        let dark = self.dark.get();
        let mut paint = PAINTSTRUCT::default();
        let mut client = RECT::default();
        // SAFETY: every BeginPaint is matched by EndPaint.
        unsafe {
            let hdc = BeginPaint(hwnd, &mut paint);
            let _ = GetClientRect(hwnd, &mut client);
            if let Some(canvas) = self.painter.begin(hdc, &client, self.dpi.get()) {
                let layout = self.layout.borrow();
                canvas.clear(theme::d2d(Colour::Canvas, dark, 1.0));
                let ink = theme::d2d(Colour::Ink, dark, 1.0);
                canvas.text("Stats", TITLE_FONT, ink, layout.title, Align::Left);
                page::draw_card(&canvas, &layout.card, dark);
                canvas.finish();
            }
            let _ = EndPaint(hwnd, &paint);
        }
    }

    /// Draws one control, when Windows asks.
    fn draw(&self, item: &DRAWITEMSTRUCT) {
        let dark = self.dark.get();
        let Some(canvas) = self.painter.begin(item.hDC, &item.rcItem, self.dpi.get()) else {
            return;
        };
        let id = item.CtlID as u16;
        let shown = self.shown.borrow();
        let on_card = (ID_DAY..ID_NUMBER + 3).contains(&id);
        let background = if on_card { Colour::Surface } else { Colour::Canvas };
        canvas.clear(theme::d2d(background, dark, 1.0));
        let look = ButtonLook::of(item, dark);
        match id {
            ID_EARLIER => controls::draw_button(&canvas, "←", SMALL_BUTTON_FONT, None, look),
            ID_LATER => controls::draw_button(&canvas, "→", SMALL_BUTTON_FONT, None, look),
            ID_WEEK => draw_week(&canvas, &self.painter, &shown, dark),
            ID_EXPLANATION => {
                let muted = theme::d2d(Colour::Muted, dark, 1.0);
                let area = draw::rect(0.0, 0.0, canvas.width, canvas.height);
                canvas.paragraph(EXPLANATION, NOTE_FONT, muted, area);
            }
            _ if (ID_DAY..ID_DAY + 7).contains(&id) => {
                if let Some(day) = shown.days.get(usize::from(id - ID_DAY)) {
                    draw_day(&canvas, &self.painter, day, dark);
                }
            }
            _ if (ID_NUMBER..ID_NUMBER + 3).contains(&id) => {
                let index = usize::from(id - ID_NUMBER);
                draw_number(&canvas, &self.painter, &shown.numbers[index], NUMBER_NAMES[index], dark);
            }
            _ => {}
        }
        drop(shown);
        canvas.finish();
    }
}

/// The week's name, with its dates under it.
fn draw_week(canvas: &Canvas, painter: &Painter, shown: &Shown, dark: bool) {
    let name_height = painter.measure("Ag", WEEK_FONT).1;
    let dates_height = painter.measure("Ag", NOTE_FONT).1;
    let ink = theme::d2d(Colour::Ink, dark, 1.0);
    let muted = theme::d2d(Colour::Muted, dark, 1.0);
    let width = canvas.width;
    canvas.text(&shown.week, WEEK_FONT, ink, draw::rect(0.0, 0.0, width, name_height), Align::Left);
    let dates = draw::rect(0.0, name_height + 2.0, width, dates_height);
    canvas.text(&shown.dates, NOTE_FONT, muted, dates, Align::Left);
}

/// One day's column: a bar standing on a line, the time above it, and the
/// weekday below, in a green pill for today. As `mac/day_bar.rs` draws it.
fn draw_day(canvas: &Canvas, painter: &Painter, day: &DayContents, dark: bool) {
    let width = canvas.width;
    // Where the bars stand, from the top of the column.
    let ground = COLUMN_HEIGHT - WEEKDAY_ROOM;

    // The line the bars stand on. The columns touch, so it runs unbroken
    // across the week.
    canvas.rect(draw::rect(0.0, ground, width, 1.0), theme::d2d(Colour::Line, dark, 1.0));

    let mut top = ground;
    if day.height > 0.0 {
        let height = (day.height * TALLEST_BAR).max(SHORTEST_BAR).round();
        top -= height;
        let bar = draw::rect((width - BAR_WIDTH) / 2.0, top, BAR_WIDTH, height);
        let moss = theme::d2d(Colour::Moss, dark, 1.0);
        // Round at the top only, so it stands flat on its line: a rounded
        // bar, with its bottom corners squared off.
        let corner = BAR_CORNER.min(height / 2.0);
        canvas.rounded_rect(bar, corner, moss);
        canvas.rect(draw::rect(bar.left, ground - corner, BAR_WIDTH, corner), moss);
    }
    let time_font = day_font(draw::SEMIBOLD);
    let time_height = painter.measure("Ag", time_font).1;
    let time = draw::rect(0.0, top - TEXT_GAP - time_height, width, time_height);
    canvas.text(&day.time, time_font, theme::d2d(Colour::Ink, dark, 1.0), time, Align::Centre);

    let (weight, colour) = if day.is_today {
        (draw::BOLD, Colour::Canvas)
    } else {
        (draw::MEDIUM, Colour::Muted)
    };
    let font = day_font(weight);
    let pill_top = COLUMN_HEIGHT - PILL_HEIGHT;
    if day.is_today {
        let pill = painter.measure(day.weekday, font).0 + 2.0 * PILL_PADDING;
        let shape = draw::rect((width - pill) / 2.0, pill_top, pill, PILL_HEIGHT);
        canvas.pill(shape, theme::d2d(Colour::MossButton, dark, 1.0));
    }
    let weekday = draw::rect(0.0, pill_top, width, PILL_HEIGHT);
    canvas.text(day.weekday, font, theme::d2d(colour, dark, 1.0), weekday, Align::Centre);
}

/// One of the numbers under the chart, with its name under it.
fn draw_number(canvas: &Canvas, painter: &Painter, number: &str, name: &str, dark: bool) {
    let number_height = painter.measure("Ag", NUMBER_FONT).1;
    let name_height = painter.measure("Ag", NOTE_FONT).1;
    let width = canvas.width;
    let ink = theme::d2d(Colour::Ink, dark, 1.0);
    let muted = theme::d2d(Colour::Muted, dark, 1.0);
    canvas.text(number, NUMBER_FONT, ink, draw::rect(0.0, 0.0, width, number_height), Align::Left);
    let below = draw::rect(0.0, number_height + 2.0, width, name_height);
    canvas.text(name, NOTE_FONT, muted, below, Align::Left);
}

/// Makes the window's controls, in the order Tab moves through them.
///
/// # Safety
/// `parent` and `instance` must be valid.
unsafe fn make_controls(parent: HWND, instance: HINSTANCE) -> Controls {
    let button = WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP;
    let text = WINDOW_STYLE(SS_OWNERDRAW);
    // SAFETY: the caller promises the window and instance are valid. Each
    // control is our own, made here, and subclassed once.
    unsafe {
        // The buttons show arrows; screen readers hear what they do.
        let earlier = child(parent, instance, w!("BUTTON"), EARLIER_WEEK, button, ID_EARLIER);
        let later = child(parent, instance, w!("BUTTON"), LATER_WEEK, button, ID_LATER);
        let week = child(parent, instance, w!("STATIC"), "", text, ID_WEEK);
        let days = (0..7)
            .map(|index| child(parent, instance, w!("STATIC"), "", text, ID_DAY + index))
            .collect::<Vec<_>>();
        let numbers = (0..3)
            .map(|index| child(parent, instance, w!("STATIC"), "", text, ID_NUMBER + index))
            .collect::<Vec<_>>();
        let explanation = child(parent, instance, w!("STATIC"), EXPLANATION, text, ID_EXPLANATION);
        for control in [earlier, later] {
            accessibility::set_role(control, Role::Button);
            press_reliably(control);
        }
        for &control in [week].iter().chain(&days).chain(&numbers).chain([&explanation]) {
            accessibility::set_role(control, Role::Text);
        }
        Controls {
            earlier,
            later,
            week,
            days,
            numbers,
            explanation,
        }
    }
}

/// Where Windows sends the window's messages. It finds the `StatsWindow`
/// from the pointer stored with the window.
extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer is stored on creation and cleared on destruction,
    // and the `StatsWindow` outlives the window (see `new`).
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let this = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const StatsWindow;
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        // Until `new` has saved the window's handle, it isn't ready.
        if let Some(this) = this.as_ref()
            && this.hwnd.get() == hwnd
            && let Some(result) = this.handle(message, wparam, lparam)
        {
            return result;
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}
