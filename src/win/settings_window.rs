//! The Settings window on Windows: timer lengths, sound, and the pet. The
//! Windows twin of `mac/settings_window.rs`, laid out the same, with the
//! wording and limits from `logic/settings_form.rs`.
//!
//! Every change counts as soon as it is made, as on the Mac, so there is no
//! Save button. This file keeps its own copy of the settings. After each
//! change it hands the whole copy to `app.rs`, which saves it to the file
//! and puts it into effect.
//!
//! The words and cards are painted onto the window itself (with `page.rs`).
//! What can be changed is a real control, drawn by `controls.rs`, except
//! the number boxes: those are Windows' own text boxes, so typing,
//! selecting and pasting work as usual. Closing the window only hides it.
//!
//! Windows can call back into this window during many of its own calls (for
//! example, changing a text box's words reports the change straight away),
//! so no `RefCell` here is kept borrowed across a Windows call.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, GetMonitorInfoW, HBRUSH, HDC, HFONT,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
    SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETSEL};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_DOWN, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BN_CLICKED, BN_DOUBLECLICKED, BN_KILLFOCUS, BN_SETFOCUS, BS_NOTIFY,
    BS_OWNERDRAW, CREATESTRUCTW, CW_USEDEFAULT, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyMenu, EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS, ES_AUTOHSCROLL, ES_CENTER,
    ES_NUMBER, GWLP_USERDATA, GetClientRect, GetDlgCtrlID, GetParent, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextW, IDC_ARROW, IDCANCEL, IDOK, IsIconic, LoadCursorW,
    MF_CHECKED, MF_STRING, RegisterClassExW, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN, TrackPopupMenu, UIS_SET,
    UISF_HIDEFOCUS, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CLOSE,
    WM_COMMAND, WM_CTLCOLOREDIT, WM_DPICHANGED, WM_DRAWITEM, WM_ERASEBKGND, WM_KEYDOWN,
    WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETFOCUS, WM_SETFONT, WM_SETTINGCHANGE,
    WM_UPDATEUISTATE, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::logic::settings::Settings;
use crate::logic::settings_form::{
    self as form, CHASE_CHOICES, NUMBERS, RowText, number_mut, position_of, shown_number,
};
use crate::win::accessibility::{self, Role};
use crate::win::app;
use crate::win::controls::{
    self, ButtonLook, FOCUS_ROOM, MENU_ARROW_ROOM, MENU_BUTTON_PADDING, SWITCH_SIZE, child,
    place_at, press_reliably, redraw, set_text,
};
use crate::win::draw::{self, Align, Canvas, Font, Painter, Typeface};
use crate::win::page::{
    self, CARD_INSET, Card, HEADING_FONT, NOTE_FONT, PAGE_PADDING, ROW_TITLE_FONT,
    SUBTITLE_FONT, TITLE_FONT,
};
use crate::win::theme::{self, Colour};

/// The name Windows knows this kind of window by.
const CLASS_NAME: PCWSTR = w!("SturdyPlusSettings");

// Sizes are in DIPs (1/96 inch), matching the Mac's points.
const CARD_WIDTH: f32 = 420.0;
const WINDOW_WIDTH: f32 = CARD_WIDTH + 2.0 * PAGE_PADDING;
/// Space above the heading. Less than the sides, as the title bar is
/// already above it.
const TOP_PADDING: f32 = 16.0;
/// Space above and below the words in a row of a card.
const ROW_PADDING: f32 = 10.0;
/// The widest a note under a row's title gets before wrapping.
const NOTE_WIDTH: f32 = 230.0;
/// The least space between a row's words and its controls.
const WORDS_GAP: f32 = 12.0;
/// Space between one section's card and the next section's title.
const SECTION_SPACING: f32 = 22.0;
/// Space between a section's title and its card.
const HEADING_GAP: f32 = 8.0;

/// The parts of a number row: [−] [ 25 ] [+] minutes
const STEP_SIZE: f32 = 26.0;
const FIELD_WIDTH: f32 = 48.0;
const FIELD_HEIGHT: f32 = 26.0;
const PART_GAP: f32 = 4.0;
const UNIT_GAP: f32 = 10.0;
/// The width of the word after a number box ("minutes"), so the boxes line
/// up, as on the Mac.
const UNIT_WIDTH: f32 = 92.0;
const NUMBER_ROW_WIDTH: f32 =
    STEP_SIZE + PART_GAP + FIELD_WIDTH + PART_GAP + STEP_SIZE + UNIT_GAP + UNIT_WIDTH;
/// How round a number box's corners are.
const FIELD_RADIUS: f32 = 7.0;
/// The most digits a number box takes: enough for 1440, a whole day.
const FIELD_DIGITS: usize = 4;

const MENU_HEIGHT: f32 = 26.0;

/// The number boxes' text, and the words on the menu button.
const FIELD_FONT: Font = Font {
    face: Typeface::Text,
    size: 13.0,
    weight: draw::MEDIUM,
    spacing: 0.0,
};

/// Each control's number, which Windows passes back with its messages. The
/// number rows add their position in `NUMBERS`.
const ID_MINUS: u16 = 100;
const ID_FIELD: u16 = 110;
const ID_PLUS: u16 = 120;
const ID_CHASE: u16 = 210;
/// What Windows sends when Enter or Escape is pressed.
const ID_ENTER: u16 = IDOK.0 as u16;
const ID_ESCAPE: u16 = IDCANCEL.0 as u16;

/// The style of the window: a title bar with a close button, but no
/// resizing, as on the Mac. `WS_CLIPCHILDREN` stops the page being painted
/// over the controls, which would flicker.
const WINDOW_STYLE_FLAGS: WINDOW_STYLE =
    WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);

/// The on/off switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    AutoStart,
    Sound,
    ShowPet,
}

impl Switch {
    const ALL: [Self; 3] = [Self::AutoStart, Self::Sound, Self::ShowPet];

    fn id(self) -> u16 {
        200 + self as u16
    }

    fn with_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|switch| switch.id() == id)
    }

    fn is_on(self, settings: &Settings) -> bool {
        match self {
            Self::AutoStart => settings.auto_start,
            Self::Sound => settings.sound,
            Self::ShowPet => settings.show_pet,
        }
    }

    fn set(self, settings: &mut Settings, on: bool) {
        match self {
            Self::AutoStart => settings.auto_start = on,
            Self::Sound => settings.sound = on,
            Self::ShowPet => settings.show_pet = on,
        }
    }

    fn text(self) -> RowText {
        match self {
            Self::AutoStart => form::AUTO_START,
            Self::Sound => form::SOUND,
            Self::ShowPet => form::SHOW_PET,
        }
    }

    /// What a screen reader calls it.
    fn name(self) -> &'static str {
        match self {
            Self::AutoStart => form::AUTO_START_SWITCH,
            Self::Sound => form::SOUND_SWITCH,
            Self::ShowPet => form::SHOW_PET.title,
        }
    }
}

/// What a row of a card holds on its right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKind {
    /// A number box, by its position in `NUMBERS`.
    Number(usize),
    Switch(Switch),
    /// The "Chase apps" menu.
    Chase,
}

/// The sections, top to bottom: their title and their rows.
const SECTIONS: [(&str, &[RowKind]); 2] = [
    (
        form::TIMER_HEADING,
        &[
            RowKind::Number(0),
            RowKind::Number(1),
            RowKind::Number(2),
            RowKind::Number(3),
            RowKind::Switch(Switch::AutoStart),
            RowKind::Switch(Switch::Sound),
        ],
    ),
    (
        form::PET_HEADING,
        &[RowKind::Switch(Switch::ShowPet), RowKind::Chase],
    ),
];

/// One number row's controls.
struct NumberControls {
    minus: HWND,
    field: HWND,
    plus: HWND,
}

/// The controls inside the window.
struct Controls {
    numbers: Vec<NumberControls>,
    /// In the order of `Switch::ALL`.
    switches: Vec<HWND>,
    chase: HWND,
}

/// Words painted onto the page.
#[derive(Clone, Debug)]
struct Words {
    text: &'static str,
    font: Font,
    colour: Colour,
    area: D2D_RECT_F,
    /// Whether it wraps onto more lines, starting at the top. Otherwise it
    /// is one line, centred up and down.
    wraps: bool,
}

/// Where everything goes, in DIPs from the top left of the window's inside.
/// Worked out by `fit` and used to paint the page.
#[derive(Clone, Debug, Default)]
struct Layout {
    words: Vec<Words>,
    headings: Vec<(&'static str, D2D_RECT_F)>,
    cards: Vec<Card>,
    /// The box drawn around each number's text box.
    fields: Vec<D2D_RECT_F>,
    /// Where each control goes, without its room for the focus ring.
    controls: Vec<(HWND, D2D_RECT_F)>,
    height: f32,
}

pub struct SettingsWindow {
    hwnd: Cell<HWND>,
    controls: OnceCell<Controls>,
    painter: Rc<Painter>,
    settings: RefCell<Settings>,
    layout: RefCell<Layout>,
    /// Whether it's drawn in Dark Mode.
    dark: Cell<bool>,
    /// The number boxes' background colour and font, for Windows' own text
    /// boxes, which draw with the older GDI system.
    field_brush: Cell<HBRUSH>,
    field_font: Cell<HFONT>,
    /// The screen's dots per inch: 96 at normal size, 144 at 150%, and so on.
    dpi: Cell<u32>,
    /// Which number box is being typed in, to draw its box highlighted.
    focused_field: Cell<Option<usize>>,
    /// The control that had keyboard focus when the user switched away.
    last_focus: Cell<HWND>,
    /// True while this file itself changes a number box's text, so that
    /// isn't mistaken for typing.
    filling_in: Cell<bool>,
}

impl SettingsWindow {
    /// Builds the window without showing it, showing `settings`.
    pub fn new(painter: Rc<Painter>, settings: Settings) -> Rc<Self> {
        let this = Rc::new(Self {
            hwnd: Cell::new(HWND::default()),
            controls: OnceCell::new(),
            painter,
            settings: RefCell::new(settings),
            layout: RefCell::new(Layout::default()),
            dark: Cell::new(false),
            field_brush: Cell::new(HBRUSH::default()),
            field_font: Cell::new(HFONT::default()),
            dpi: Cell::new(96),
            focused_field: Cell::new(None),
            last_focus: Cell::new(HWND::default()),
            filling_in: Cell::new(false),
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
                w!("Sturdy+ Settings"),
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
            .expect("Windows could not make the Settings window");
            this.hwnd.set(hwnd);
            let _ = this.controls.set(make_controls(hwnd, instance));
        }
        this.describe_controls();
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

    /// Shows the window in front, filled in with the current settings.
    pub fn show(&self) {
        self.fill_in();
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

    // ----- Building the window -----

    /// Tells screen readers what each control is and what it is called.
    fn describe_controls(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        for (number, parts) in NUMBERS.iter().zip(&controls.numbers) {
            accessibility::set_name(parts.field, &number.spoken_name());
            for button in [parts.minus, parts.plus] {
                accessibility::set_role(button, Role::Button);
            }
        }
        for (switch, &control) in Switch::ALL.iter().zip(&controls.switches) {
            accessibility::set_role(control, Role::Switch);
            accessibility::set_description(control, Some(switch.text().note));
        }
        accessibility::set_role(controls.chase, Role::MenuButton);
        accessibility::set_description(controls.chase, Some(form::CHASE_APPS.note));
    }

    /// Makes every control show the current settings.
    fn fill_in(&self) {
        let settings = self.settings.borrow().clone();
        for index in 0..NUMBERS.len() {
            self.show_number(index, shown_number(&settings, index));
        }
        self.show_switches_and_menu(&settings);
    }

    /// Redraws the switches and the menu button, and tells screen readers
    /// their state.
    fn show_switches_and_menu(&self, settings: &Settings) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        // SAFETY: a plain call.
        let focus = unsafe { GetFocus() };
        for (switch, &control) in Switch::ALL.iter().zip(&controls.switches) {
            accessibility::set_switch_state(control, switch.is_on(settings), control == focus);
            redraw(control);
        }
        let chosen = position_of(&CHASE_CHOICES, &settings.chase_apps);
        accessibility::set_value(controls.chase, CHASE_CHOICES[chosen].0);
        redraw(controls.chase);
    }

    /// Writes a number into its box, without that counting as typing.
    fn show_number(&self, index: usize, value: u32) {
        let Some(parts) = self.controls.get().and_then(|c| c.numbers.get(index)) else {
            return;
        };
        let text = value.to_string();
        if read_text(parts.field) != text {
            self.filling_in.set(true);
            set_text(parts.field, &text);
            self.filling_in.set(false);
        }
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
            let brush = CreateSolidBrush(theme::colorref(Colour::Surface2, dark));
            let old = self.field_brush.replace(brush);
            if !old.is_invalid() {
                let _ = DeleteObject(old.into());
            }
        }
        self.redraw_all();
    }

    /// Paints the page and every control again.
    fn redraw_all(&self) {
        // SAFETY: a plain call on our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), None, false) };
        // `InvalidateRect` doesn't reach the controls, so redraw them too.
        for control in self.all_controls() {
            redraw(control);
        }
    }

    /// Works out where everything goes, places the controls and sizes the
    /// window for the screen's scale. `suggested` is where Windows wants
    /// the window after it moves to a screen with another scale; otherwise
    /// it's centred on its screen.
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

        let layout = lay_out(&self.painter, controls);
        // Each control gets room around it for its focus ring. The text
        // boxes are placed inside the boxes drawn for them instead.
        for (control, area) in &layout.controls {
            let room = if controls.numbers.iter().any(|n| n.field == *control) {
                0.0
            } else {
                FOCUS_ROOM
            };
            let (left, top) = (px(area.left - room), px(area.top - room));
            let (right, bottom) = (px(area.right + room), px(area.bottom + room));
            place_at(*control, left, top, right - left, bottom - top);
        }
        let height = layout.height;
        self.layout.replace(layout);

        // The number boxes' font, at this scale.
        let font = draw::text_box_font(px(FIELD_FONT.size));
        for parts in &controls.numbers {
            // SAFETY: a plain message to our own control. The `1` asks it to
            // redraw with the new font.
            unsafe {
                SendMessageW(
                    parts.field,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
        }
        let old = self.field_font.replace(font);
        if !old.is_invalid() {
            // SAFETY: no control uses the old font any more.
            let _ = unsafe { DeleteObject(old.into()) };
        }

        // The window: the contents' size plus the title bar and border.
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: px(WINDOW_WIDTH),
            bottom: px(height),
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
                    // The middle of the screen, leaving out the taskbar, but
                    // never with the title bar off the top.
                    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    let _ = GetMonitorInfoW(monitor, &mut info);
                    let area = info.rcWork;
                    (
                        area.left + (area.right - area.left - width) / 2,
                        (area.top + (area.bottom - area.top - height) / 2).max(area.top),
                    )
                }
            };
            let _ = SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    fn all_controls(&self) -> Vec<HWND> {
        self.controls.get().map_or_else(Vec::new, |c| {
            let mut all: Vec<HWND> = c
                .numbers
                .iter()
                .flat_map(|n| [n.minus, n.field, n.plus])
                .collect();
            all.extend(&c.switches);
            all.push(c.chase);
            all
        })
    }

    // ----- Changing the settings -----

    /// Changes the settings with `edit`, then passes them on to `app.rs`.
    fn change(&self, edit: impl FnOnce(&mut Settings)) {
        let new = {
            let mut settings = self.settings.borrow_mut();
            edit(&mut settings);
            settings.clone()
        };
        app::apply_settings(&new);
    }

    /// Something was typed into a number box. The setting follows it, kept
    /// within its limits; the box is tidied up when the user moves on.
    fn number_typed(&self, index: usize) {
        if self.filling_in.get() {
            return;
        }
        let Some(parts) = self.controls.get().and_then(|c| c.numbers.get(index)) else {
            return;
        };
        if let (Some(value), Some(number)) =
            (form::parse_number(&read_text(parts.field)), NUMBERS.get(index))
        {
            let value = value.clamp(1, number.max);
            self.change(|settings| *number_mut(settings, index) = value);
        }
    }

    /// Shows the value actually used in a number box, for example 1 if 0
    /// was typed, or the old value if the box was emptied.
    fn tidy_number(&self, index: usize) {
        let value = shown_number(&self.settings.borrow(), index);
        self.show_number(index, value);
    }

    /// The − or + button next to a number box, or the down or up arrow key
    /// in it.
    fn step(&self, index: usize, up: bool) {
        let Some(number) = NUMBERS.get(index) else {
            return;
        };
        let old = shown_number(&self.settings.borrow(), index);
        let new = if up { old + 1 } else { old.saturating_sub(1) }.clamp(1, number.max);
        if new != old {
            self.change(|settings| *number_mut(settings, index) = new);
        }
        self.show_number(index, new);
        // When stepping with the arrow keys, keep the number selected, so
        // typing replaces it.
        if let Some(parts) = self.controls.get().and_then(|c| c.numbers.get(index))
            // SAFETY: a plain call.
            && unsafe { GetFocus() } == parts.field
        {
            // SAFETY: a plain message to our own control: select it all.
            unsafe { SendMessageW(parts.field, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
        }
    }

    fn flip(&self, switch: Switch) {
        self.change(|settings| switch.set(settings, !switch.is_on(settings)));
        let settings = self.settings.borrow().clone();
        self.show_switches_and_menu(&settings);
    }

    /// Opens the "Chase apps" menu under its button, and uses the choice.
    fn choose_chase(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        let chosen = position_of(&CHASE_CHOICES, &self.settings.borrow().chase_apps);
        let mut button = RECT::default();
        // SAFETY: plain calls. The menu is destroyed before returning.
        let picked = unsafe {
            let _ = GetWindowRect(controls.chase, &mut button);
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            for (index, (title, _)) in CHASE_CHOICES.iter().enumerate() {
                let flags = if index == chosen {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                // Menu items are numbered from 1, as 0 means nothing was
                // picked.
                let _ = AppendMenuW(menu, flags, index + 1, &HSTRING::from(*title));
            }
            // A menu only opens for the window in front, which this may
            // not be if a screen reader pressed the button.
            let _ = SetForegroundWindow(self.hwnd.get());
            let picked = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
                button.left,
                button.bottom,
                None,
                self.hwnd.get(),
                None,
            );
            let _ = DestroyMenu(menu);
            picked.0 as usize
        };
        if let Some((_, choice)) = picked.checked_sub(1).and_then(|i| CHASE_CHOICES.get(i)) {
            self.change(|settings| settings.chase_apps = *choice);
            let settings = self.settings.borrow().clone();
            self.show_switches_and_menu(&settings);
        }
    }

    // ----- Messages from Windows -----

    /// Handles a message, or returns `None` to let Windows handle it.
    fn handle(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let hwnd = self.hwnd.get();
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
            WM_CTLCOLOREDIT => {
                // A number box is about to draw: give it our colours.
                let hdc = HDC(wparam.0 as *mut _);
                let dark = self.dark.get();
                // SAFETY: `hdc` is the box's, for the length of this message.
                unsafe {
                    SetTextColor(hdc, theme::colorref(Colour::Ink, dark));
                    SetBkColor(hdc, theme::colorref(Colour::Surface2, dark));
                }
                Some(LRESULT(self.field_brush.get().0 as isize))
            }
            WM_PAINT => {
                self.paint();
                Some(LRESULT(0))
            }
            // WM_PAINT covers the whole page, so skip Windows' own clearing,
            // which would flash white.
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
                // Remember which control had focus, to give it back later.
                if (wparam.0 & 0xffff) as u32 == WA_INACTIVE {
                    // SAFETY: a plain call.
                    self.last_focus.set(unsafe { GetFocus() });
                }
                None
            }
            WM_SETFOCUS => {
                let last = self.last_focus.get();
                let all = self.all_controls();
                // The first number box, the first time.
                let first = self.controls.get().and_then(|c| c.numbers.first()).map(|n| n.field);
                let target = if all.contains(&last) { Some(last) } else { first };
                // SAFETY: plain calls on one of our own controls.
                unsafe {
                    let _ = SetFocus(target);
                    // In a number box, select the number, so typing
                    // replaces it, as Tab does.
                    if let Some(target) = target
                        && self.controls.get().is_some_and(|c| c.numbers.iter().any(|n| n.field == target))
                    {
                        SendMessageW(target, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                    }
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// A control was used, or Enter or Escape pressed.
    fn command(&self, id: u16, event: u32) {
        let clicked = event == BN_CLICKED || event == BN_DOUBLECLICKED;
        let number = |base: u16| {
            id.checked_sub(base)
                .map(usize::from)
                .filter(|&index| index < NUMBERS.len())
        };
        if id == ID_ESCAPE {
            // SAFETY: a plain call on our own window.
            let _ = unsafe { ShowWindow(self.hwnd.get(), SW_HIDE) };
        } else if id == ID_ENTER {
            self.press_focused();
        } else if let Some(index) = number(ID_FIELD) {
            match event {
                EN_CHANGE => self.number_typed(index),
                EN_SETFOCUS => self.set_focused_field(Some(index)),
                EN_KILLFOCUS => {
                    self.tidy_number(index);
                    self.set_focused_field(None);
                }
                _ => {}
            }
        } else if let Some(index) = number(ID_MINUS).filter(|_| clicked) {
            self.step(index, false);
        } else if let Some(index) = number(ID_PLUS).filter(|_| clicked) {
            self.step(index, true);
        } else if let Some(switch) = Switch::with_id(id) {
            if clicked {
                self.flip(switch);
            } else if event == BN_SETFOCUS || event == BN_KILLFOCUS {
                // Screen readers are told which switch has focus.
                let settings = self.settings.borrow().clone();
                self.show_switches_and_menu(&settings);
            }
        } else if id == ID_CHASE && clicked {
            self.choose_chase();
        }
    }

    /// Enter: presses the button that has keyboard focus. In a number box,
    /// it tidies the number.
    fn press_focused(&self) {
        // SAFETY: a plain call.
        let focus = unsafe { GetFocus() };
        if focus.is_invalid() || !self.all_controls().contains(&focus) {
            return;
        }
        // SAFETY: a plain call on one of our own controls.
        let id = unsafe { GetDlgCtrlID(focus) } as u16;
        if let Some(index) = id.checked_sub(ID_FIELD).map(usize::from)
            && index < NUMBERS.len()
        {
            self.tidy_number(index);
        } else {
            self.command(id, BN_CLICKED);
        }
    }

    /// Highlights the box of the number being typed in.
    fn set_focused_field(&self, index: Option<usize>) {
        let old = self.focused_field.replace(index);
        let scale = self.dpi.get() as f32 / 96.0;
        let fields = self.layout.borrow().fields.clone();
        for area in [old, index].into_iter().flatten().filter_map(|i| fields.get(i)) {
            // A little bigger than the box, to cover its outline.
            let area = draw::inset(*area, -2.0);
            let rect = RECT {
                left: (area.left * scale).floor() as i32,
                top: (area.top * scale).floor() as i32,
                right: (area.right * scale).ceil() as i32,
                bottom: (area.bottom * scale).ceil() as i32,
            };
            // SAFETY: a plain call on our own window.
            let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), Some(&rect), false) };
        }
    }

    // ----- Drawing -----

    /// Paints the page: the background, headings, cards and words.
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
                self.paint_page(&canvas, dark);
                canvas.finish();
            }
            let _ = EndPaint(hwnd, &paint);
        }
    }

    fn paint_page(&self, canvas: &Canvas, dark: bool) {
        canvas.clear(theme::d2d(Colour::Canvas, dark, 1.0));
        let layout = self.layout.borrow();
        for (text, area) in &layout.headings {
            page::draw_heading(canvas, text, area.left, area.top, area.bottom - area.top, dark);
        }
        for card in &layout.cards {
            page::draw_card(canvas, card, dark);
        }
        for words in &layout.words {
            let colour = theme::d2d(words.colour, dark, 1.0);
            if words.wraps {
                canvas.paragraph(words.text, words.font, colour, words.area);
            } else {
                canvas.text(words.text, words.font, colour, words.area, Align::Left);
            }
        }
        for (index, area) in layout.fields.iter().enumerate() {
            let focused = self.focused_field.get() == Some(index);
            canvas.rounded_rect(*area, FIELD_RADIUS, theme::d2d(Colour::Surface2, dark, 1.0));
            // A green outline while typing in it, as Windows' own boxes have
            // a coloured line while in use.
            let (colour, width) = if focused {
                (Colour::Moss, 1.5)
            } else {
                (Colour::Line, 1.0)
            };
            canvas.rounded_outline(
                draw::inset(*area, width / 2.0),
                FIELD_RADIUS - width / 2.0,
                theme::d2d(colour, dark, 1.0),
                width,
            );
        }
    }

    /// Draws one control, when Windows asks.
    fn draw(&self, item: &DRAWITEMSTRUCT) {
        let dark = self.dark.get();
        let Some(canvas) = self.painter.begin(item.hDC, &item.rcItem, self.dpi.get()) else {
            return;
        };
        // Every control sits on a card.
        canvas.clear(theme::d2d(Colour::Surface, dark, 1.0));
        let look = ButtonLook::of(item, dark);
        let id = item.CtlID as u16;
        let settings = self.settings.borrow();
        if let Some(switch) = Switch::with_id(id) {
            controls::draw_switch(&canvas, switch.is_on(&settings), look);
        } else if id == ID_CHASE {
            let chosen = position_of(&CHASE_CHOICES, &settings.chase_apps);
            controls::draw_menu_button(&canvas, CHASE_CHOICES[chosen].0, FIELD_FONT, look);
        } else if (ID_MINUS..ID_MINUS + NUMBERS.len() as u16).contains(&id) {
            controls::draw_step_button(&canvas, false, look);
        } else if (ID_PLUS..ID_PLUS + NUMBERS.len() as u16).contains(&id) {
            controls::draw_step_button(&canvas, true, look);
        }
        drop(settings);
        canvas.finish();
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        // SAFETY: the brush and font are ours; nothing uses them any more.
        unsafe {
            let _ = DeleteObject(self.field_brush.get().into());
            let _ = DeleteObject(self.field_font.get().into());
        }
    }
}

/// Makes the window's controls, in the order Tab moves through them.
///
/// # Safety
/// `parent` and `instance` must be valid.
unsafe fn make_controls(parent: HWND, instance: HINSTANCE) -> Controls {
    let button = WINDOW_STYLE(BS_OWNERDRAW as u32);
    // `BS_NOTIFY` makes a switch report when it gains or loses focus, so
    // screen readers can be kept up to date.
    let switch_style = WINDOW_STYLE((BS_OWNERDRAW | BS_NOTIFY) as u32) | WS_TABSTOP;
    let field_style =
        WINDOW_STYLE((ES_CENTER | ES_NUMBER | ES_AUTOHSCROLL) as u32) | WS_TABSTOP;
    // SAFETY: the caller promises the window and instance are valid. Each
    // control is our own, made here, and subclassed once.
    unsafe {
        let numbers = NUMBERS
            .iter()
            .enumerate()
            .map(|(index, number)| {
                let index = index as u16;
                // The − and + buttons aren't reached with Tab; the arrow
                // keys in the box do the same.
                let minus = child(
                    parent,
                    instance,
                    w!("BUTTON"),
                    &format!("Decrease {}", number.name),
                    button,
                    ID_MINUS + index,
                );
                let field = child(parent, instance, w!("EDIT"), "", field_style, ID_FIELD + index);
                let plus = child(
                    parent,
                    instance,
                    w!("BUTTON"),
                    &format!("Increase {}", number.name),
                    button,
                    ID_PLUS + index,
                );
                SendMessageW(field, EM_SETLIMITTEXT, Some(WPARAM(FIELD_DIGITS)), None);
                controls::subclass(field, Some(field_proc));
                press_reliably(minus);
                press_reliably(plus);
                NumberControls { minus, field, plus }
            })
            .collect();
        let switches = Switch::ALL
            .iter()
            .map(|switch| {
                let control = child(
                    parent,
                    instance,
                    w!("BUTTON"),
                    switch.name(),
                    switch_style,
                    switch.id(),
                );
                press_reliably(control);
                control
            })
            .collect();
        let chase = child(
            parent,
            instance,
            w!("BUTTON"),
            form::CHASE_APPS.title,
            button | WS_TABSTOP,
            ID_CHASE,
        );
        press_reliably(chase);
        Controls {
            numbers,
            switches,
            chase,
        }
    }
}

/// Works out where everything on the page goes, in DIPs.
fn lay_out(painter: &Painter, controls: &Controls) -> Layout {
    let mut layout = Layout::default();
    let left = PAGE_PADDING;
    let mut y = TOP_PADDING;
    let mut all_words = Vec::new();
    let mut words = |text, font, colour, area, wraps| {
        all_words.push(Words {
            text,
            font,
            colour,
            area,
            wraps,
        });
    };

    // The heading and the line under it.
    let title_height = painter.measure("Settings", TITLE_FONT).1;
    words(
        "Settings",
        TITLE_FONT,
        Colour::Ink,
        draw::rect(left, y, CARD_WIDTH, title_height),
        false,
    );
    y += title_height + 2.0;
    let subtitle_height = painter.measure(form::SUBTITLE, SUBTITLE_FONT).1;
    words(
        form::SUBTITLE,
        SUBTITLE_FONT,
        Colour::Muted,
        draw::rect(left, y, CARD_WIDTH, subtitle_height),
        false,
    );
    y += subtitle_height + SECTION_SPACING;

    // The menu button is as wide as its longest choice.
    let menu_width = CHASE_CHOICES
        .iter()
        .map(|(title, _)| painter.measure(title, FIELD_FONT).0)
        .fold(0.0, f32::max)
        + 2.0 * MENU_BUTTON_PADDING
        + MENU_ARROW_ROOM;
    let menu_width = menu_width.ceil();
    let heading_height = painter.measure("TIMER", HEADING_FONT).1;
    let title_line = painter.measure("Focus", ROW_TITLE_FONT).1;

    for (section, (heading, rows)) in SECTIONS.iter().enumerate() {
        if section > 0 {
            y += SECTION_SPACING;
        }
        layout
            .headings
            .push((heading, draw::rect(left, y, CARD_WIDTH, heading_height)));
        y += heading_height + HEADING_GAP;

        let mut card = Card {
            area: draw::rect(left, y, CARD_WIDTH, 0.0),
            dividers: Vec::new(),
        };
        let right = left + CARD_WIDTH - CARD_INSET;
        for (row, kind) in rows.iter().enumerate() {
            if row > 0 {
                card.dividers.push(y);
            }
            let (title, note) = match kind {
                RowKind::Number(index) => (NUMBERS[*index].name, None),
                RowKind::Switch(switch) => (switch.text().title, Some(switch.text().note)),
                RowKind::Chase => (form::CHASE_APPS.title, Some(form::CHASE_APPS.note)),
            };
            let (control_width, control_height) = match kind {
                RowKind::Number(_) => (NUMBER_ROW_WIDTH, FIELD_HEIGHT),
                RowKind::Switch(_) => SWITCH_SIZE,
                RowKind::Chase => (menu_width, MENU_HEIGHT),
            };
            let words_width = CARD_WIDTH - 2.0 * CARD_INSET - control_width - WORDS_GAP;
            let note_width = NOTE_WIDTH.min(words_width);
            let note_height = note.map_or(0.0, |note| painter.measure_wrapped(note, NOTE_FONT, note_width));
            let words_height = title_line + note.map_or(0.0, |_| 2.0 + note_height);
            let row_height = 2.0 * ROW_PADDING + words_height.max(control_height);

            // The words on the left and the controls on the right, both
            // centred up and down in the row.
            let words_top = y + (row_height - words_height) / 2.0;
            let words_left = left + CARD_INSET;
            words(
                title,
                ROW_TITLE_FONT,
                Colour::Ink,
                draw::rect(words_left, words_top, words_width, title_line),
                false,
            );
            if let Some(note) = note {
                words(
                    note,
                    NOTE_FONT,
                    Colour::Muted,
                    draw::rect(words_left, words_top + title_line + 2.0, note_width, note_height),
                    true,
                );
            }
            let middle = y + row_height / 2.0;
            let centred = |x: f32, width: f32, height: f32| draw::rect(x, middle - height / 2.0, width, height);
            match kind {
                RowKind::Number(index) => {
                    let parts = &controls.numbers[*index];
                    let mut x = right - NUMBER_ROW_WIDTH;
                    layout.controls.push((parts.minus, centred(x, STEP_SIZE, STEP_SIZE)));
                    x += STEP_SIZE + PART_GAP;
                    let field = centred(x, FIELD_WIDTH, FIELD_HEIGHT);
                    layout.fields.push(field);
                    // Windows' text box sits inside the box drawn for it,
                    // one line tall, so the number is centred in the box.
                    let line = painter.measure("0", FIELD_FONT).1.ceil();
                    layout
                        .controls
                        .push((parts.field, centred(x + 4.0, FIELD_WIDTH - 8.0, line)));
                    x += FIELD_WIDTH + PART_GAP;
                    layout.controls.push((parts.plus, centred(x, STEP_SIZE, STEP_SIZE)));
                    x += STEP_SIZE + UNIT_GAP;
                    words(
                        NUMBERS[*index].unit,
                        NOTE_FONT,
                        Colour::Muted,
                        centred(x, UNIT_WIDTH, row_height - 2.0 * ROW_PADDING),
                        false,
                    );
                }
                RowKind::Switch(switch) => {
                    let control = controls.switches[Switch::ALL
                        .iter()
                        .position(|s| s == switch)
                        .unwrap_or(0)];
                    let (width, height) = SWITCH_SIZE;
                    layout.controls.push((control, centred(right - width, width, height)));
                }
                RowKind::Chase => {
                    layout.controls.push((
                        controls.chase,
                        centred(right - menu_width, menu_width, MENU_HEIGHT),
                    ));
                }
            }
            y += row_height;
        }
        card.area.bottom = y;
        layout.cards.push(card);
    }
    layout.words = all_words;
    layout.height = (y + PAGE_PADDING).ceil();
    layout
}

/// The text in a control.
fn read_text(control: HWND) -> String {
    let mut buffer = [0u16; 16];
    // SAFETY: `buffer` is valid to write into, and its size is passed on.
    let length = unsafe { GetWindowTextW(control, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Sits in front of each number box's own message handler (see
/// `controls::subclass`), so the up and down arrow keys step the number,
/// as they do in Windows' own number boxes.
extern "system" fn field_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: `make_controls` subclassed this box before this could be
    // called. The message goes to the box's own window.
    unsafe {
        let key = (wparam.0 & 0xffff) as u16;
        if message == WM_KEYDOWN
            && (key == VK_UP.0 || key == VK_DOWN.0)
            && let Ok(parent) = GetParent(hwnd)
        {
            let index = (GetDlgCtrlID(hwnd) as u16).wrapping_sub(ID_FIELD);
            let button = if key == VK_UP.0 { ID_PLUS } else { ID_MINUS } + index;
            // As if the − or + button had been clicked ("clicked" is 0).
            SendMessageW(parent, WM_COMMAND, Some(WPARAM(usize::from(button))), None);
            return LRESULT(0);
        }
        controls::call_original(hwnd, message, wparam, lparam)
    }
}

/// Where Windows sends the window's messages. It finds the `SettingsWindow`
/// from the pointer stored with the window.
extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer is stored on creation and cleared on destruction,
    // and the `SettingsWindow` outlives the window (see `new`).
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let this = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const SettingsWindow;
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
