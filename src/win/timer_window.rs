//! The small timer window on Windows: phase name, countdown, progress and
//! buttons. The Windows twin of `mac/timer_window.rs`, and laid out the same.
//!
//! Each part is a real Windows control that we draw ourselves ("owner
//! drawn"). Being real controls means Tab, Enter and Space work, and screen
//! readers such as Narrator read out each part's text.
//!
//! This file only displays things. Clicks go to `app.rs` as a `Command`.
//! Closing the window only hides it; the app keeps running in the tray.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, HBRUSH,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FLAGS, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BM_CLICK, BS_OWNERDRAW, CallWindowProcW, GWLP_WNDPROC, GetDlgCtrlID,
    GetParent, WNDPROC, CREATESTRUCTW, CW_USEDEFAULT, CreateWindowExW,
    DefWindowProcW, FindWindowW, GWLP_USERDATA, GetWindowLongPtrW, GetWindowThreadProcessId,
    HMENU, IDC_ARROW, IDOK, IsIconic, LoadCursorW, PostMessageW, RegisterClassExW, SW_HIDE,
    SW_RESTORE, SW_SHOW, SendMessageW, UIS_SET, UISF_HIDEFOCUS, WM_UPDATEUISTATE, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_ACTIVATE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DPICHANGED, WM_DRAWITEM, WM_ENDSESSION,
    WM_ERASEBKGND, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_QUERYENDSESSION, WM_SETFOCUS,
    WM_SETTINGCHANGE, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::logic::labels;
use crate::logic::timer::{Phase, PomodoroTimer, format_countdown};
use crate::win::accessibility::{self, Role};
use crate::win::app::{self, Command};
use crate::win::draw::{self, Align, Canvas, Font, Painter, Typeface};
use crate::win::theme::{self, Colour};
use crate::win::tooltip::Tooltip;

/// The name Windows knows this kind of window by. Also used to find a copy
/// of the app that's already running.
const CLASS_NAME: PCWSTR = w!("SturdyPlusTimer");

/// Sent by a second copy of the app, to ask this one to show its window.
const WM_SHOW_TIMER: u32 = WM_APP + 2;

// Sizes are in DIPs: 1/96 inch, Windows' equivalent of a macOS point. They
// match the Mac version's. On a high-resolution screen they're scaled up.
const WINDOW_WIDTH: f32 = 300.0;
const PADDING: f32 = 24.0;
const CONTENT_WIDTH: f32 = WINDOW_WIDTH - 2.0 * PADDING;

/// Where each row goes, from the top: (top, height).
const PILL_ROW: (f32, f32) = (PADDING, 24.0);
const COUNTDOWN_ROW: (f32, f32) = (PILL_ROW.0 + PILL_ROW.1 + 2.0, 80.0);
const BAR_ROW: (f32, f32) = (COUNTDOWN_ROW.0 + COUNTDOWN_ROW.1 + 14.0, 8.0);
const PROGRESS_ROW: (f32, f32) = (BAR_ROW.0 + BAR_ROW.1 + 10.0, 16.0);
const BUTTON_ROW: (f32, f32) = (PROGRESS_ROW.0 + PROGRESS_ROW.1 + 20.0, 36.0);
/// The small "Hide Pet" button, under the others.
const PET_ROW: (f32, f32) = (BUTTON_ROW.0 + BUTTON_ROW.1 + 12.0, 26.0);
const WINDOW_HEIGHT: f32 = PET_ROW.0 + PET_ROW.1 + PADDING;

/// Each button's control is this much bigger than the pill drawn in it on
/// every side, to leave room for the ring that shows keyboard focus.
const FOCUS_ROOM: f32 = 3.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_PADDING: f32 = 18.0;
/// Wide enough for "Resume", so the buttons don't shift when the text changes.
const START_BUTTON_WIDTH: f32 = 104.0;
/// The same, for "Hide Pet" and "Show Pet".
const PET_BUTTON_WIDTH: f32 = 84.0;
const PET_BUTTON_PADDING: f32 = 12.0;
/// Shown when hovering over the pet button while it is greyed out.
const PET_LOCKED_HINT: &str =
    "The pet stays out from the start of a focus session until your break is over.";
/// How solid a greyed-out button is drawn.
const DISABLED_ALPHA: f32 = 0.4;

const COUNTDOWN_FONT: Font = Font {
    face: Typeface::Mono,
    size: 60.0,
    weight: draw::BOLD,
    // Big bold digits, pulled slightly closer together, as in Incline.
    spacing: -0.025 * 60.0,
};
const PROGRESS_FONT: Font = Font {
    face: Typeface::Text,
    size: 12.0,
    weight: draw::MEDIUM,
    spacing: 0.0,
};
const BUTTON_FONT: Font = Font {
    face: Typeface::Text,
    size: 13.0,
    weight: draw::SEMIBOLD,
    spacing: 0.0,
};
const PET_BUTTON_FONT: Font = Font {
    size: 12.0,
    ..BUTTON_FONT
};
/// The phase name: small capitals, spread out by 0.14 of their size.
const TAG_FONT: Font = Font {
    face: Typeface::Text,
    size: 11.0,
    weight: draw::BOLD,
    spacing: 0.14 * 11.0,
};
const TAG_PADDING: f32 = 10.0;
const DOT_SIZE: f32 = 6.0;
const DOT_GAP: f32 = 7.0;

/// Each control's number, which Windows passes back with its messages.
const ID_PILL: u16 = 10;
const ID_COUNTDOWN: u16 = 11;
const ID_BAR: u16 = 12;
const ID_PROGRESS: u16 = 13;
const ID_RESET: u16 = 20;
const ID_START: u16 = 22;
/// What Windows sends when Enter is pressed (its number for "OK").
const ID_ENTER: u16 = IDOK.0 as u16;
const ID_SKIP: u16 = 21;
const ID_PET: u16 = 23;

/// A text control that we draw ourselves. Windows' own name for the style
/// is in a part of the library we don't otherwise need.
const SS_OWNERDRAW: u32 = 0x0D;

/// The style of the window: a title bar with close and minimise buttons, but
/// no resizing. `WS_CLIPCHILDREN` stops the background being painted over
/// the controls, which would flicker.
const WINDOW_STYLE_FLAGS: WINDOW_STYLE = WINDOW_STYLE(
    WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0,
);

/// What the window shows. Kept so each part can be drawn whenever Windows
/// asks, and so only the parts that changed are redrawn.
#[derive(Clone, PartialEq)]
pub struct View {
    phase: Phase,
    running: bool,
    countdown: String,
    /// How much of the phase is done, from 0 to 1.
    fraction: f64,
    progress: String,
    start_text: &'static str,
    /// Whether the pet is out, and whether the user may put it away now.
    pet_visible: bool,
    pet_can_hide: bool,
}

impl View {
    /// What the window should show for the timer at `now`. Worked out
    /// separately from `update` for the same reason as `tray::Shown::of`.
    pub fn of(timer: &PomodoroTimer, pet_visible: bool, now: Duration) -> Self {
        Self {
            phase: timer.phase(),
            running: timer.is_running(),
            countdown: format_countdown(timer.remaining(now)),
            fraction: timer.fraction_done(now),
            progress: labels::progress_text(timer),
            start_text: labels::start_button_text(timer),
            pet_visible,
            pet_can_hide: timer.pet_can_hide(),
        }
    }

    /// What a screen reader says for the phase name, such as "Focus, timer
    /// running". The dot shows whether it is running, so that is said in
    /// words here.
    fn pill_label(&self) -> String {
        let state = if self.running {
            "timer running"
        } else {
            "timer stopped"
        };
        format!("{}, {state}", labels::phase_name(self.phase))
    }
}

/// The controls inside the window.
struct Controls {
    pill: HWND,
    countdown: HWND,
    bar: HWND,
    progress: HWND,
    reset: HWND,
    start: HWND,
    skip: HWND,
    pet: HWND,
}

pub struct TimerWindow {
    hwnd: Cell<HWND>,
    controls: OnceCell<Controls>,
    /// Says why the pet button is greyed out.
    pet_hint: OnceCell<Tooltip>,
    painter: Rc<Painter>,
    view: RefCell<Option<View>>,
    /// Whether it's drawn in Dark Mode.
    dark: Cell<bool>,
    /// The background colour, for the older drawing system.
    background: Cell<HBRUSH>,
    /// The screen's dots per inch: 96 at normal size, 144 at 150%, and so on.
    dpi: Cell<u32>,
    /// The control that had keyboard focus when the user switched away.
    last_focus: Cell<HWND>,
}

impl TimerWindow {
    /// Builds the window without showing it.
    pub fn new(painter: Rc<Painter>) -> Rc<Self> {
        let this = Rc::new(Self {
            hwnd: Cell::new(HWND::default()),
            controls: OnceCell::new(),
            pet_hint: OnceCell::new(),
            painter,
            view: RefCell::new(None),
            dark: Cell::new(false),
            background: Cell::new(HBRUSH::default()),
            dpi: Cell::new(96),
            last_focus: Cell::new(HWND::default()),
        });
        // SAFETY: the class and window settings are valid. The window keeps
        // a pointer to `this`, which lives as long as the app (see `app.rs`),
        // and forgets it when the window is destroyed.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            RegisterClassExW(&class);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS_NAME,
                w!("Sturdy+"),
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
            .expect("Windows could not make the timer window");
            this.hwnd.set(hwnd);

            let button = WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP;
            let text = WINDOW_STYLE(SS_OWNERDRAW);
            let _ = this.controls.set(Controls {
                pill: child(hwnd, instance, w!("STATIC"), "", text, ID_PILL),
                countdown: child(hwnd, instance, w!("STATIC"), "", text, ID_COUNTDOWN),
                // The bar's text isn't drawn; it's its name for screen readers.
                bar: child(
                    hwnd,
                    instance,
                    w!("STATIC"),
                    "Progress through this phase",
                    text,
                    ID_BAR,
                ),
                progress: child(hwnd, instance, w!("STATIC"), "", text, ID_PROGRESS),
                reset: child(hwnd, instance, w!("BUTTON"), "Reset", button, ID_RESET),
                start: child(hwnd, instance, w!("BUTTON"), "Start", button, ID_START),
                skip: child(hwnd, instance, w!("BUTTON"), "Skip", button, ID_SKIP),
                pet: child(
                    hwnd,
                    instance,
                    w!("BUTTON"),
                    labels::pet_button_text(true),
                    button,
                    ID_PET,
                ),
            });
        }
        if let Some(controls) = this.controls.get() {
            for control in [controls.pill, controls.countdown, controls.progress] {
                accessibility::set_role(control, Role::Text);
            }
            accessibility::set_role(controls.bar, Role::ProgressBar);
            for control in [controls.reset, controls.start, controls.skip, controls.pet] {
                accessibility::set_role(control, Role::Button);
                // SAFETY: `control` is one of our own buttons, made above.
                unsafe { press_reliably(control) };
            }
            if let Some(hint) = Tooltip::new(this.hwnd.get(), PET_LOCKED_HINT) {
                let _ = this.pet_hint.set(hint);
            }
        }
        // Hide the keyboard focus ring until the keyboard is used, as dialog
        // boxes do. (Tab or Enter brings it back.)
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
        this.apply_theme();
        this.fit(None);
        this
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd.get()
    }

    /// Shows the window in front of others, reopening it if it was closed or
    /// minimised.
    pub fn show(&self) {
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
    }

    /// Shows `new`, from `View::of`.
    ///
    /// This runs four times a second, so only the parts that changed are
    /// redrawn. Their text is updated too, for screen readers.
    pub fn update(&self, new: View) {
        let old = self.view.replace(Some(new.clone()));
        let Some(controls) = self.controls.get() else {
            return;
        };
        let changed = |same: fn(&View, &View) -> bool| old.as_ref().is_none_or(|old| !same(old, &new));

        // The phase sets the colours of the pill, bar and Start button.
        if changed(|a, b| a.phase == b.phase && a.running == b.running) {
            set_text(controls.pill, &new.pill_label());
            redraw(controls.pill);
            redraw(controls.bar);
            redraw(controls.start);
        }
        if changed(|a, b| a.countdown == b.countdown) {
            set_text(controls.countdown, &new.countdown);
            redraw(controls.countdown);
        }
        if changed(|a, b| a.fraction == b.fraction) {
            redraw(controls.bar);
        }
        // Screen readers hear whole percents, so only those are passed on.
        if changed(|a, b| percent(a.fraction) == percent(b.fraction)) {
            let value = format!("{}% done", percent(new.fraction));
            accessibility::set_value(controls.bar, &value);
        }
        if changed(|a, b| a.progress == b.progress) {
            set_text(controls.progress, &new.progress);
            redraw(controls.progress);
        }
        if changed(|a, b| a.start_text == b.start_text) {
            set_text(controls.start, new.start_text);
            redraw(controls.start);
        }
        if changed(|a, b| a.pet_visible == b.pet_visible) {
            set_text(controls.pet, labels::pet_button_text(new.pet_visible));
            redraw(controls.pet);
        }
        if changed(|a, b| a.pet_can_hide == b.pet_can_hide) {
            self.set_pet_button_usable(new.pet_can_hide);
        }
    }

    /// Greys the pet button out while the pet has to stay out, and says why
    /// when the mouse rests on it, and to screen readers.
    fn set_pet_button_usable(&self, usable: bool) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        // SAFETY: plain calls on our own controls.
        unsafe {
            // A greyed-out button can't keep the keyboard, so pass it on.
            if !usable && GetFocus() == controls.pet {
                let _ = SetFocus(Some(controls.start));
            }
            let _ = EnableWindow(controls.pet, usable);
        }
        let hint = (!usable).then_some(PET_LOCKED_HINT);
        accessibility::set_description(controls.pet, hint);
        if let Some(tooltip) = self.pet_hint.get() {
            tooltip.set_active(!usable);
        }
        redraw(controls.pet);
    }

    // ----- Look and size -----

    /// Reads Light or Dark Mode and recolours everything to match.
    fn apply_theme(&self) {
        let dark = theme::apps_are_dark();
        self.dark.set(dark);
        let hwnd = self.hwnd.get();
        theme::style_title_bar(hwnd, dark);
        // SAFETY: the old brush was ours and is no longer used.
        unsafe {
            let brush = CreateSolidBrush(theme::colorref(Colour::Canvas, dark));
            let old = self.background.replace(brush);
            if !old.is_invalid() {
                let _ = DeleteObject(old.into());
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        // `InvalidateRect` doesn't reach the controls, so redraw them too.
        for control in self.all_controls() {
            redraw(control);
        }
    }

    /// Places the controls and sizes the window for the screen's scale.
    /// `suggested` is where Windows wants the window after it moves to a
    /// screen with another scale; otherwise it's centred on its screen.
    fn fit(&self, suggested: Option<RECT>) {
        let hwnd = self.hwnd.get();
        let Some(controls) = self.controls.get() else {
            return;
        };
        // SAFETY: a plain call on our own window.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        self.dpi.set(dpi);
        let scale = dpi as f32 / 96.0;
        let px = |dips: f32| (dips * scale).round() as i32;
        // Rows that stretch across the window.
        for (control, (top, height)) in [
            (controls.pill, PILL_ROW),
            (controls.countdown, COUNTDOWN_ROW),
            (controls.bar, BAR_ROW),
            (controls.progress, PROGRESS_ROW),
        ] {
            let left = px(PADDING);
            place_at(
                control,
                left,
                px(top),
                px(PADDING + CONTENT_WIDTH) - left,
                px(top + height) - px(top),
            );
        }

        // The buttons, side by side in the middle. Reset and Skip fit their
        // words; Start is fixed.
        let fit_words = |words: &str| self.painter.measure(words, BUTTON_FONT).0 + 2.0 * BUTTON_PADDING;
        let widths = [fit_words("Reset"), START_BUTTON_WIDTH, fit_words("Skip")];
        let total: f32 = widths.iter().sum::<f32>() + 2.0 * BUTTON_GAP;
        let mut x = (WINDOW_WIDTH - total) / 2.0;
        let (top, height) = BUTTON_ROW;
        for (control, width) in [controls.reset, controls.start, controls.skip]
            .into_iter()
            .zip(widths)
        {
            let width = width.ceil();
            let (left, right) = (px(x - FOCUS_ROOM), px(x + width + FOCUS_ROOM));
            let (upper, lower) = (px(top - FOCUS_ROOM), px(top + height + FOCUS_ROOM));
            place_at(control, left, upper, right - left, lower - upper);
            x += width + BUTTON_GAP;
        }

        // The pet button, centred under them, wide enough for either label.
        let fit_pet = |visible| {
            let words = labels::pet_button_text(visible);
            self.painter.measure(words, PET_BUTTON_FONT).0 + 2.0 * PET_BUTTON_PADDING
        };
        let width = fit_pet(true).max(fit_pet(false)).max(PET_BUTTON_WIDTH).ceil();
        let x = (WINDOW_WIDTH - width) / 2.0;
        let (top, height) = PET_ROW;
        let pet = RECT {
            left: px(x - FOCUS_ROOM),
            top: px(top - FOCUS_ROOM),
            right: px(x + width + FOCUS_ROOM),
            bottom: px(top + height + FOCUS_ROOM),
        };
        place_at(
            controls.pet,
            pet.left,
            pet.top,
            pet.right - pet.left,
            pet.bottom - pet.top,
        );
        if let Some(tooltip) = self.pet_hint.get() {
            tooltip.set_area(pet);
        }

        // The window: the contents' size plus the title bar and border.
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: px(WINDOW_WIDTH),
            bottom: px(WINDOW_HEIGHT),
        };
        // SAFETY: plain calls on our own window, with valid pointers.
        unsafe {
            let _ = AdjustWindowRectExForDpi(
                &mut frame,
                WINDOW_STYLE_FLAGS,
                false,
                WINDOW_EX_STYLE::default(),
                dpi,
            );
            let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
            let (x, y) = match suggested {
                Some(rect) => (rect.left, rect.top),
                None => {
                    // The middle of the screen, leaving out the taskbar.
                    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    let _ = GetMonitorInfoW(monitor, &mut info);
                    let area = info.rcWork;
                    (
                        area.left + (area.right - area.left - width) / 2,
                        area.top + (area.bottom - area.top - height) / 2,
                    )
                }
            };
            let _ = SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    fn all_controls(&self) -> Vec<HWND> {
        self.controls.get().map_or_else(Vec::new, |c| {
            vec![c.pill, c.countdown, c.bar, c.progress, c.reset, c.start, c.skip, c.pet]
        })
    }

    // ----- Messages from Windows -----

    /// Handles a message, or returns `None` to let Windows handle it.
    fn handle(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let hwnd = self.hwnd.get();
        match message {
            WM_COMMAND => {
                // The low half of `wparam` is the control's number.
                let id = (wparam.0 & 0xffff) as u16;
                // Enter arrives as "OK". Press the button that has keyboard
                // focus, or else Start.
                let id = if id == ID_ENTER {
                    self.focused_button().unwrap_or(ID_START)
                } else {
                    id
                };
                let command = match id {
                    ID_START => Command::StartOrPause,
                    ID_RESET => Command::Reset,
                    ID_SKIP => Command::Skip,
                    ID_PET => Command::TogglePet,
                    _ => return Some(LRESULT(0)),
                };
                app::handle(command);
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
                // Only the background; the controls draw themselves.
                let mut paint = PAINTSTRUCT::default();
                // SAFETY: every BeginPaint is matched by EndPaint.
                unsafe {
                    let hdc = BeginPaint(hwnd, &mut paint);
                    FillRect(hdc, &paint.rcPaint, self.background.get());
                    let _ = EndPaint(hwnd, &paint);
                }
                Some(LRESULT(0))
            }
            // WM_PAINT covers the whole background, so skip Windows' own
            // clearing, which would flash white.
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_CLOSE => {
                // SAFETY: a plain call on our own window.
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                // SAFETY: for this message, `lparam` points to where Windows
                // suggests the window goes.
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                self.fit(Some(suggested));
                self.apply_theme(); // Redraws everything at the new size.
                Some(LRESULT(0))
            }
            WM_SETTINGCHANGE => {
                if theme::is_theme_change(lparam) {
                    self.apply_theme();
                }
                None
            }
            WM_ACTIVATE => {
                // Remember which button had focus, to give it back later.
                if (wparam.0 & 0xffff) as u32 == WA_INACTIVE {
                    // SAFETY: a plain call.
                    self.last_focus.set(unsafe { GetFocus() });
                }
                None
            }
            WM_SETFOCUS => {
                let focus = self.last_focus.get();
                let start = self.controls.get().map(|c| c.start);
                // Not if it was greyed out meanwhile, as the pet button can
                // be when a session is started from the tray icon.
                // SAFETY: a plain call.
                let usable = unsafe { IsWindowEnabled(focus) }.as_bool();
                let target = if usable && self.all_controls().contains(&focus) {
                    Some(focus)
                } else {
                    start
                };
                // SAFETY: a plain call on one of our own controls.
                let _ = unsafe { SetFocus(target) };
                Some(LRESULT(0))
            }
            // Windows is shutting down or the user is signing out. Allow it,
            // and save before the app is closed.
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    app::handle(Command::Quit);
                }
                Some(LRESULT(0))
            }
            WM_SHOW_TIMER => {
                app::handle(Command::ShowTimer);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// The number of the button that has keyboard focus, if any.
    fn focused_button(&self) -> Option<u16> {
        let controls = self.controls.get()?;
        // SAFETY: a plain call.
        let focus = unsafe { GetFocus() };
        [
            (controls.reset, ID_RESET),
            (controls.start, ID_START),
            (controls.skip, ID_SKIP),
            (controls.pet, ID_PET),
        ]
        .into_iter()
        .find(|(control, _)| *control == focus)
        .map(|(_, id)| id)
    }

    // ----- Drawing -----

    /// Draws one control, when Windows asks.
    fn draw(&self, item: &DRAWITEMSTRUCT) {
        let dark = self.dark.get();
        let Some(canvas) = self.painter.begin(item.hDC, &item.rcItem, self.dpi.get()) else {
            return;
        };
        canvas.clear(theme::d2d(Colour::Canvas, dark, 1.0));
        if let Some(view) = self.view.borrow().as_ref() {
            let state = |flag: ODS_FLAGS| item.itemState.0 & flag.0 != 0;
            let look = ButtonLook {
                pressed: state(ODS_SELECTED),
                focused: state(ODS_FOCUS) && !state(ODS_NOFOCUSRECT),
                enabled: !state(ODS_DISABLED),
                dark,
            };
            match item.CtlID as u16 {
                ID_PILL => self.draw_pill(&canvas, view, dark),
                ID_COUNTDOWN => canvas.text(
                    &view.countdown,
                    COUNTDOWN_FONT,
                    theme::d2d(Colour::Ink, dark, 1.0),
                    draw::rect(0.0, 0.0, canvas.width, canvas.height),
                    Align::Centre,
                ),
                ID_BAR => draw_bar(&canvas, view, dark),
                ID_PROGRESS => canvas.text(
                    &view.progress,
                    PROGRESS_FONT,
                    theme::d2d(Colour::Muted, dark, 1.0),
                    draw::rect(0.0, 0.0, canvas.width, canvas.height),
                    Align::Centre,
                ),
                ID_START => {
                    let fill = Some(theme::phase_button_colour(view.phase));
                    draw_button(&canvas, view.start_text, BUTTON_FONT, fill, look);
                }
                ID_RESET => draw_button(&canvas, "Reset", BUTTON_FONT, None, look),
                ID_SKIP => draw_button(&canvas, "Skip", BUTTON_FONT, None, look),
                ID_PET => {
                    let words = labels::pet_button_text(view.pet_visible);
                    draw_button(&canvas, words, PET_BUTTON_FONT, None, look);
                }
                _ => {}
            }
        }
        canvas.finish();
    }

    /// The phase name in a soft tinted pill, with a dot that's filled while
    /// running and a ring while stopped.
    fn draw_pill(&self, canvas: &Canvas, view: &View, dark: bool) {
        let colour = theme::phase_colour(view.phase);
        let words = labels::phase_name(view.phase).to_uppercase();
        let (words_width, _) = self.painter.measure(&words, TAG_FONT);
        // Letter spacing adds space after the last letter too; take it back
        // off so the pill looks even.
        let width = TAG_PADDING + DOT_SIZE + DOT_GAP + words_width - TAG_FONT.spacing + TAG_PADDING;
        let left = ((canvas.width - width) / 2.0).round();
        let height = canvas.height;
        canvas.pill(
            draw::rect(left, 0.0, width, height),
            theme::d2d(colour, dark, 0.15),
        );

        let solid = theme::d2d(colour, dark, 1.0);
        let (dot_x, dot_y) = (left + TAG_PADDING + DOT_SIZE / 2.0, height / 2.0);
        if view.running {
            canvas.dot(dot_x, dot_y, DOT_SIZE / 2.0, solid);
        } else {
            canvas.ring(dot_x, dot_y, DOT_SIZE / 2.0 - 0.75, solid, 1.5);
        }
        let text_left = left + TAG_PADDING + DOT_SIZE + DOT_GAP;
        canvas.text(
            &words,
            TAG_FONT,
            solid,
            draw::rect(text_left, 0.0, words_width + TAG_PADDING, height),
            Align::Left,
        );
    }
}

/// How much of the phase is done, as a whole percent.
fn percent(fraction: f64) -> u32 {
    (fraction.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// A thin rounded bar showing how much of the phase is done.
fn draw_bar(canvas: &Canvas, view: &View, dark: bool) {
    let (width, height) = (canvas.width, canvas.height);
    canvas.pill(
        draw::rect(0.0, 0.0, width, height),
        theme::d2d(Colour::Surface2, dark, 1.0),
    );
    if view.fraction > 0.0 {
        // Never narrower than it is tall, so the start is a neat dot rather
        // than a squashed sliver.
        let done = (width * view.fraction as f32).max(height);
        canvas.pill(
            draw::rect(0.0, 0.0, done, height),
            theme::d2d(theme::phase_colour(view.phase), dark, 1.0),
        );
    }
}

/// The state a button is drawn in.
#[derive(Clone, Copy, Debug)]
struct ButtonLook {
    pressed: bool,
    /// Whether to show the keyboard focus ring.
    focused: bool,
    /// False while greyed out.
    enabled: bool,
    dark: bool,
}

/// A pill-shaped button. `fill` is its colour, or `None` for an outline.
fn draw_button(canvas: &Canvas, words: &str, font: Font, fill: Option<Colour>, look: ButtonLook) {
    let ButtonLook {
        pressed,
        focused,
        enabled,
        dark,
    } = look;
    // A greyed-out button is drawn faintly, as on the Mac.
    let alpha = if enabled { 1.0 } else { DISABLED_ALPHA };
    let shape = draw::inset(
        draw::rect(0.0, 0.0, canvas.width, canvas.height),
        FOCUS_ROOM,
    );
    let words_colour = match fill {
        Some(fill) => {
            canvas.pill(shape, theme::d2d(fill, dark, alpha));
            // A filled button darkens a little while pressed.
            if pressed {
                let shade = D2D1_COLOR_F {
                    a: 0.18,
                    ..Default::default()
                };
                canvas.pill(shape, shade);
            }
            Colour::Canvas
        }
        None => {
            if pressed {
                canvas.pill(shape, theme::d2d(Colour::Surface2, dark, 1.0));
            }
            // Moved in by half a DIP so the outline isn't cut off.
            canvas.pill_outline(
                draw::inset(shape, 0.5),
                theme::d2d(Colour::Line, dark, alpha),
                1.0,
            );
            Colour::Muted
        }
    };
    canvas.text(
        words,
        font,
        theme::d2d(words_colour, dark, alpha),
        shape,
        Align::Centre,
    );
    // The ring that shows which button Tab has reached. Windows only asks
    // for it once the keyboard has been used.
    if focused {
        canvas.pill_outline(
            draw::inset(draw::rect(0.0, 0.0, canvas.width, canvas.height), 1.0),
            theme::d2d(Colour::Ink, dark, 1.0),
            2.0,
        );
    }
}

// ----- Small helpers -----

/// Makes a control inside the window.
///
/// # Safety
/// `parent` and `instance` must be valid.
unsafe fn child(
    parent: HWND,
    instance: HINSTANCE,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    id: u16,
) -> HWND {
    // SAFETY: the caller promises the window and instance are valid. A
    // control's "menu" is really its number.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            &HSTRING::from(text),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(usize::from(id) as *mut _)),
            Some(instance),
            None,
        )
        .expect("Windows could not make a control")
    }
}

fn place_at(control: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: a plain call on one of our own controls.
    let _ = unsafe {
        SetWindowPos(
            control,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}

/// Changes a control's text, which screen readers read out.
fn set_text(control: HWND, text: &str) {
    // SAFETY: a plain call on one of our own controls.
    let _ = unsafe { SetWindowTextW(control, &HSTRING::from(text)) };
}

/// Asks Windows to draw a control again soon.
fn redraw(control: HWND) {
    // SAFETY: a plain call on one of our own controls.
    let _ = unsafe { InvalidateRect(Some(control), None, false) };
}

/// Makes a button click straight away when a screen reader presses it.
///
/// Screen readers press buttons with a `BM_CLICK` message, which Windows
/// turns into a pretend mouse click. That can be ignored if our window
/// isn't the active one. Here the button handles `BM_CLICK` itself, by
/// telling the window it was clicked, just as a real click does.
///
/// It works by putting `button_proc` in front of the button's own message
/// handler ("subclassing"), and keeping the original for everything else.
///
/// # Safety
/// `button` must be one of our own buttons, and this called once for it.
unsafe fn press_reliably(button: HWND) {
    // SAFETY: the caller promises it is our button. Its spare slot,
    // GWLP_USERDATA, holds the original handler.
    unsafe {
        let original = SetWindowLongPtrW(button, GWLP_WNDPROC, button_proc as *const () as isize);
        SetWindowLongPtrW(button, GWLP_USERDATA, original);
    }
}

extern "system" fn button_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: `press_reliably` stored the original handler, which is a valid
    // window procedure, before this could be called.
    unsafe {
        if message == BM_CLICK {
            if IsWindowEnabled(hwnd).as_bool()
                && let Ok(parent) = GetParent(hwnd)
            {
                // "Clicked" is 0, so the high half of `wparam` stays empty.
                let id = GetDlgCtrlID(hwnd) as usize & 0xffff;
                SendMessageW(parent, WM_COMMAND, Some(WPARAM(id)), Some(LPARAM(hwnd.0 as isize)));
            }
            return LRESULT(0);
        }
        let original: WNDPROC = std::mem::transmute(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
        CallWindowProcW(original, hwnd, message, wparam, lparam)
    }
}

/// If the app is already running, shows its window and returns `true`.
/// Saves having two tray icons and two timers.
pub fn show_running_copy() -> bool {
    // SAFETY: plain calls. The other copy's window may close at any moment,
    // in which case these calls fail harmlessly.
    unsafe {
        let Ok(other) = FindWindowW(CLASS_NAME, None) else {
            return false;
        };
        if other.is_invalid() {
            return false;
        }
        // Windows only lets an app bring itself to the front if the app in
        // front allows it. We were just opened, so we're allowed to pass
        // that on.
        let mut process = 0;
        GetWindowThreadProcessId(other, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        PostMessageW(Some(other), WM_SHOW_TIMER, WPARAM(0), LPARAM(0)).is_ok()
    }
}

/// Where Windows sends the window's messages. It finds the `TimerWindow`
/// from the pointer stored with the window.
extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer is stored on creation and cleared on destruction,
    // and the `TimerWindow` outlives the window (see `new`).
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let this = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TimerWindow;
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
