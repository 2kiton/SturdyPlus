//! The Settings window on Windows: timer lengths, sound, the pet, and the
//! list of apps it chases. The Windows twin of `mac/settings_window.rs`,
//! with the wording and limits from `logic/settings_form.rs`.
//!
//! Every change counts as soon as it is made, as on the Mac, so there is no
//! Save button. This file keeps its own copy of the settings. After each
//! change it hands the whole copy to `app.rs`, which saves it to the file
//! and puts it into effect.
//!
//! `settings_page.rs` works out where everything goes and paints the words
//! and cards. What can be changed is a real control, drawn by `controls.rs`,
//! except the number boxes: those are Windows' own text boxes, so typing,
//! selecting and pasting work as usual. If the screen is too short for the
//! page, it scrolls (`scroller.rs`). Adding apps uses `app_picker.rs`. The
//! pet's picture is checked and copied by `pet_image.rs`, and a picture
//! file can be dropped anywhere on the window. Closing the window only
//! hides it.
//!
//! Windows can call back into this window during many of its own calls (for
//! example, changing a text box's words reports the change straight away),
//! so no `RefCell` here is kept borrowed across a Windows call.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, GetMonitorInfoW, HBRUSH, HDC, HFONT,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
    SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETSEL};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetFocus, ReleaseCapture, SetCapture, SetFocus, VK_DOWN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BN_CLICKED, BN_DOUBLECLICKED, BN_KILLFOCUS, BN_SETFOCUS, BS_NOTIFY,
    BS_OWNERDRAW, BeginDeferWindowPos, CREATESTRUCTW, CW_USEDEFAULT, CreatePopupMenu,
    CreateWindowExW, DefWindowProcW, DeferWindowPos, DestroyMenu, DestroyWindow, EN_CHANGE,
    EN_KILLFOCUS, EN_SETFOCUS, ES_AUTOHSCROLL, ES_CENTER, ES_NUMBER, EndDeferWindowPos,
    GWLP_USERDATA, GetClientRect, GetDlgCtrlID, GetParent, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, IDC_ARROW, IDCANCEL, IDOK, IsIconic, LoadCursorW, MF_CHECKED,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, RegisterClassExW, SPI_GETWHEELSCROLLLINES, SW_HIDE,
    SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, SystemParametersInfoW, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
    TrackPopupMenu, UIS_SET, UISF_HIDEFOCUS, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_ACTIVATE, WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_DPICHANGED,
    WM_DRAWITEM, WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETFOCUS, WM_SETFONT,
    WM_SETTINGCHANGE, WM_UPDATEUISTATE, WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::logic::pet::Facing;
use crate::logic::pet_files::FILE_TYPES;
use crate::logic::settings::{AddAppError, Settings, is_protected};
use crate::logic::settings_form::{
    self as form, CHASE_CHOICES, FACE_CHOICES, NUMBERS, number_mut, position_of, shown_number,
};
use crate::win::accessibility::{self, Role};
use crate::win::app;
use crate::win::app_icon;
use crate::win::app_picker::{self, Candidate};
use crate::win::dialogs::{self, FileChoice};
use crate::win::controls::{self, ButtonLook, FOCUS_ROOM, child, press_reliably, redraw, set_text};
use crate::win::draw;
use crate::win::draw::Painter;
use crate::win::pet_image::{self, PetPicture};
use crate::win::scroller::{BAR_GAP, BAR_WIDTH, BAR_ZONE, Scroller};
use crate::win::settings_page::{
    self, AppControls, FIELD_FONT, Layout, NumberControls, PAGE_WIDTH, Parts, SMALL_BUTTON_FONT,
    Switch,
};
use crate::win::theme::{self, Colour};

/// The name Windows knows this kind of window by.
const CLASS_NAME: PCWSTR = w!("SturdyPlusSettings");

/// The window is never taller than the screen less this much, in DIPs, as
/// on the Mac. If the page doesn't fit, it scrolls.
const SCREEN_MARGIN: f32 = 80.0;
/// At least this much of the page always shows.
const SMALLEST_VIEW: f32 = 200.0;
/// How far one line of the mouse wheel scrolls.
const WHEEL_LINE: f32 = 16.0;
/// Space kept above and below a control that Tab scrolls into view.
const FOCUS_MARGIN: f32 = 12.0;
/// The most digits a number box takes: enough for 1440, a whole day.
const FIELD_DIGITS: usize = 4;

/// Each control's number, which Windows passes back with its messages. The
/// number rows add their position in `NUMBERS`, and the app rows their
/// position in the list.
const ID_MINUS: u16 = 100;
const ID_FIELD: u16 = 110;
const ID_PLUS: u16 = 120;
const ID_SWITCH: u16 = 200;
const ID_CHASE: u16 = 210;
const ID_ADD: u16 = 220;
const ID_CHOOSE_PICTURE: u16 = 230;
const ID_USE_DEFAULT_PICTURE: u16 = 231;
const ID_FACES: u16 = 232;
const ID_APP_SWITCH: u16 = 1000;
const ID_APP_REMOVE: u16 = 3000;
/// The most apps the list has controls for, so their numbers don't run
/// into each other.
const MOST_APPS: usize = 2000;
/// What Windows sends when Enter or Escape is pressed.
const ID_ENTER: u16 = IDOK.0 as u16;
const ID_ESCAPE: u16 = IDCANCEL.0 as u16;
/// The last item in the "Add App…" menu. The open apps are numbered from 1.
const MENU_CHOOSE_FILE: usize = 10_000;

/// The style of the window: a title bar with a close button, but no
/// resizing, as on the Mac. `WS_CLIPCHILDREN` stops the page being painted
/// over the controls, which would flicker.
const WINDOW_STYLE_FLAGS: WINDOW_STYLE =
    WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);

/// The controls that are always there.
struct Controls {
    numbers: Vec<NumberControls>,
    /// In the order of `Switch::ALL`.
    switches: Vec<HWND>,
    chase: HWND,
    choose_picture: HWND,
    use_default_picture: HWND,
    faces: HWND,
    add: HWND,
}

/// Where to put the window when it is sized.
#[derive(Clone, Copy, Debug)]
enum Placement {
    /// In the middle of its screen.
    Centre,
    /// Where Windows suggests, after moving to a screen with another scale.
    Suggested(RECT),
    /// Where it is, keeping its top edge in place, as on the Mac.
    KeepTop,
}

pub struct SettingsWindow {
    hwnd: Cell<HWND>,
    controls: OnceCell<Controls>,
    /// The rows of the app list. Made again whenever the list changes.
    apps: RefCell<Vec<AppControls>>,
    painter: Rc<Painter>,
    settings: RefCell<Settings>,
    layout: RefCell<Layout>,
    /// The pet's picture, for its preview box.
    picture: RefCell<Option<PetPicture>>,
    scroller: Cell<Scroller>,
    /// While the scroll bar is being dragged: where on it it was grabbed.
    dragging: Cell<Option<f32>>,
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
    /// True while the app rows are being made again, so moving focus out
    /// of the way doesn't scroll the page.
    rebuilding: Cell<bool>,
    /// When the app rows were last made again. A click on a row soon after
    /// is ignored: it is most likely the second half of a double-click on
    /// the Remove button that was there before, and would remove the next
    /// app, whose button is now in its place.
    rebuilt_at: Cell<Option<Instant>>,
}

impl SettingsWindow {
    /// Builds the window without showing it, showing `settings`.
    pub fn new(painter: Rc<Painter>, settings: Settings) -> Rc<Self> {
        let this = Rc::new(Self {
            hwnd: Cell::new(HWND::default()),
            controls: OnceCell::new(),
            apps: RefCell::new(Vec::new()),
            painter,
            settings: RefCell::new(settings),
            layout: RefCell::new(Layout::default()),
            picture: RefCell::new(None),
            scroller: Cell::new(Scroller::default()),
            dragging: Cell::new(None),
            dark: Cell::new(false),
            field_brush: Cell::new(HBRUSH::default()),
            field_font: Cell::new(HFONT::default()),
            dpi: Cell::new(96),
            focused_field: Cell::new(None),
            last_focus: Cell::new(HWND::default()),
            filling_in: Cell::new(false),
            rebuilding: Cell::new(false),
            rebuilt_at: Cell::new(None),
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
            // Files dragged from File Explorer can be dropped on the window,
            // arriving as WM_DROPFILES.
            DragAcceptFiles(hwnd, true);
        }
        this.describe_controls();
        this.make_app_rows();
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
        this.fit(Placement::Centre);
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

    /// Tells screen readers what each of the fixed controls is and what it
    /// is called. (The app rows are described in `make_app_rows`.)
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
        accessibility::set_role(controls.choose_picture, Role::Button);
        accessibility::set_description(controls.choose_picture, Some(form::PICTURE.note));
        accessibility::set_role(controls.use_default_picture, Role::Button);
        accessibility::set_role(controls.faces, Role::MenuButton);
        accessibility::set_description(controls.faces, Some(form::PICTURE_FACES.note));
        accessibility::set_role(controls.add, Role::Button);
    }

    /// Makes a Remove button and a switch for each app on the list, in
    /// place of the old ones, and lays the page out again to fit them.
    fn rebuild_app_list(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        // Which row had keyboard focus, to give it back to the same place.
        // While another app is in front (say, a screen reader pressed the
        // button), nothing here has focus, but the window remembers which
        // control to give it back to (see WM_ACTIVATE), so use that.
        // SAFETY: a plain call.
        let active_focus = unsafe { GetFocus() };
        let active = !active_focus.is_invalid();
        let focus = if active {
            active_focus
        } else {
            self.last_focus.get()
        };
        let old = self.apps.take();
        let focused = old
            .iter()
            .enumerate()
            .find(|(_, row)| row.remove == focus || row.switch == focus)
            .map(|(index, row)| (index, row.switch == focus));
        // The page stays where it is while the rows are swapped.
        self.rebuilding.set(true);
        // SAFETY: plain calls on our own controls. Focus is moved off a row
        // before it goes, so Windows doesn't lose track of it.
        unsafe {
            if focused.is_some() && active {
                let _ = SetFocus(Some(controls.add));
            }
            for row in &old {
                let _ = DestroyWindow(row.remove);
                let _ = DestroyWindow(row.switch);
            }
        }
        self.make_app_rows();
        self.fit(Placement::KeepTop);
        self.redraw_all();
        self.rebuilding.set(false);
        self.rebuilt_at.set(Some(Instant::now()));

        if let Some((index, was_switch)) = focused {
            let target = {
                let apps = self.apps.borrow();
                let row = apps.get(index).or(apps.last());
                row.map_or(controls.add, |row| if was_switch { row.switch } else { row.remove })
            };
            if active {
                // SAFETY: a plain call on one of our own controls.
                let _ = unsafe { SetFocus(Some(target)) };
            } else {
                // It gets focus when the window comes back to the front.
                self.last_focus.set(target);
            }
        }
    }

    /// Makes the app rows' controls, for `rebuild_app_list`.
    fn make_app_rows(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        let hwnd = self.hwnd.get();
        let apps = self.settings.borrow().hostile_apps.clone();
        let style = WINDOW_STYLE((BS_OWNERDRAW | BS_NOTIFY) as u32) | WS_TABSTOP;
        let mut rows = Vec::new();
        // Tab goes through controls in the order Windows keeps them, so each
        // new one is put after the one before it: after the "Picture faces"
        // menu and before "Add App…".
        let mut previous = controls.faces;
        // SAFETY: plain calls making our own controls, each subclassed once.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            for (index, app) in apps.iter().enumerate().take(MOST_APPS) {
                let index = index as u16;
                // In a control's text, "&" marks the next letter as a key
                // that presses it, so an "&" in a name is doubled to mean
                // just "&". Screen readers read "&&" as "&".
                let name = app.name.replace('&', "&&");
                // The button only says "Remove"; this says which app.
                let remove = child(
                    hwnd,
                    instance,
                    w!("BUTTON"),
                    &format!("{} {name}", form::REMOVE),
                    style,
                    ID_APP_REMOVE + index,
                );
                let switch = child(hwnd, instance, w!("BUTTON"), &name, style, ID_APP_SWITCH + index);
                for control in [remove, switch] {
                    press_reliably(control);
                    let _ = SetWindowPos(
                        control,
                        Some(previous),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    previous = control;
                }
                accessibility::set_role(remove, Role::Button);
                accessibility::set_role(switch, Role::Switch);
                accessibility::set_description(switch, Some(&app.bundle_id));
                rows.push(AppControls { remove, switch });
            }
        }
        self.apps.replace(rows);
        let settings = self.settings.borrow().clone();
        self.show_switches_and_menu(&settings);
    }

    /// Makes every control show the current settings.
    fn fill_in(&self) {
        let settings = self.settings.borrow().clone();
        for index in 0..NUMBERS.len() {
            self.show_number(index, shown_number(&settings, index));
        }
        self.show_switches_and_menu(&settings);
        self.show_picture(&settings);
    }

    /// Loads the pet's picture again for its preview box, and redraws it.
    fn show_picture(&self, settings: &Settings) {
        self.picture.replace(PetPicture::load_still(settings));
        // SAFETY: a plain call on our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), None, false) };
    }

    /// Redraws the switches and the menu buttons, and tells screen readers
    /// their state.
    fn show_switches_and_menu(&self, settings: &Settings) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        // SAFETY: a plain call.
        let focus = unsafe { GetFocus() };
        let mut switches: Vec<(HWND, bool)> = Switch::ALL
            .iter()
            .zip(&controls.switches)
            .map(|(switch, &control)| (control, switch.is_on(settings)))
            .collect();
        // Copied out, so nothing is borrowed while Windows is called.
        let app_switches: Vec<HWND> = self.apps.borrow().iter().map(|row| row.switch).collect();
        switches.extend(
            app_switches
                .into_iter()
                .zip(&settings.hostile_apps)
                .map(|(control, app)| (control, app.enabled)),
        );
        for (control, on) in switches {
            accessibility::set_switch_state(control, on, control == focus);
            redraw(control);
        }
        let chosen = position_of(&CHASE_CHOICES, &settings.chase_apps);
        accessibility::set_value(controls.chase, CHASE_CHOICES[chosen].0);
        redraw(controls.chase);
        let faces = position_of(&FACE_CHOICES, &settings.pet_faces);
        accessibility::set_value(controls.faces, FACE_CHOICES[faces].0);
        redraw(controls.faces);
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

    /// The screen's scale: 1 at normal size, 1.5 at 150%, and so on.
    fn scale(&self) -> f32 {
        self.dpi.get() as f32 / 96.0
    }

    /// Works out where everything goes, places the controls, and sizes the
    /// window for the screen's scale: as tall as the page, unless the screen
    /// is too short, in which case the page scrolls.
    fn fit(&self, placement: Placement) {
        let hwnd = self.hwnd.get();
        let Some(controls) = self.controls.get() else {
            return;
        };
        // SAFETY: a plain call on our own window.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        self.dpi.set(dpi);
        let scale = self.scale();
        let px = |dips: f32| (dips * scale).round() as i32;

        let layout = {
            let apps = self.apps.borrow();
            let parts = Parts {
                numbers: &controls.numbers,
                switches: &controls.switches,
                chase: controls.chase,
                choose_picture: controls.choose_picture,
                use_default_picture: controls.use_default_picture,
                faces: controls.faces,
                apps: &apps,
                add: controls.add,
            };
            settings_page::lay_out(&self.painter, &parts, &self.settings.borrow())
        };
        let page_height = layout.height;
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
            // The title bar and border, to leave room for them.
            let mut frame = RECT::default();
            let _ = AdjustWindowRectExForDpi(
                &mut frame,
                WINDOW_STYLE_FLAGS,
                false,
                WINDOW_EX_STYLE::default(),
                dpi,
            );
            let border_height = frame.bottom - frame.top;
            let room = work.bottom - work.top - border_height - px(SCREEN_MARGIN);
            let view = px(page_height).min(room.max(px(SMALLEST_VIEW)));

            // If the whole page fits, the window shows exactly all of it.
            // (Turning whole pixels back into DIPs could come out a hair
            // short at some scales, which would show a scroll bar.)
            let shown = if view >= px(page_height) {
                page_height
            } else {
                view as f32 / scale
            };
            let mut scroller = self.scroller.get();
            scroller.set_sizes(page_height, shown);
            self.scroller.set(scroller);
            self.place_controls();

            let width = px(PAGE_WIDTH) + frame.right - frame.left;
            let height = view + border_height;
            let (x, y) = match placement {
                Placement::Suggested(rect) => (rect.left, rect.top),
                Placement::Centre => (
                    work.left + (work.right - work.left - width) / 2,
                    work.top + (work.bottom - work.top - height) / 2,
                ),
                Placement::KeepTop => {
                    let mut now = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut now);
                    (now.left, now.top)
                }
            };
            // Never with its bottom below the screen's, nor its title bar
            // above the top.
            let y = y.min(work.bottom - height).max(work.top);
            let _ = SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// Moves every control to where the page puts it, given how far it is
    /// scrolled. Each control gets room around it for its focus ring; the
    /// text boxes sit inside the boxes drawn for them instead.
    fn place_controls(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        let scale = self.scale();
        let px = |dips: f32| (dips * scale).round() as i32;
        let offset = self.scroller.get().offset();
        let placed = self.layout.borrow().controls.clone();
        // SAFETY: plain calls on our own controls. Moving them all at once
        // stops the page flickering while it scrolls.
        unsafe {
            let Ok(mut batch) = BeginDeferWindowPos(placed.len() as i32) else {
                return;
            };
            for (control, area) in placed {
                let room = if controls.numbers.iter().any(|n| n.field == control) {
                    0.0
                } else {
                    FOCUS_ROOM
                };
                let (left, top) = (px(area.left - room), px(area.top - offset - room));
                let (right, bottom) = (px(area.right + room), px(area.bottom - offset + room));
                match DeferWindowPos(
                    batch,
                    control,
                    None,
                    left,
                    top,
                    right - left,
                    bottom - top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                ) {
                    Ok(next) => batch = next,
                    Err(_) => return,
                }
            }
            let _ = EndDeferWindowPos(batch);
        }
    }

    fn all_controls(&self) -> Vec<HWND> {
        let Some(c) = self.controls.get() else {
            return Vec::new();
        };
        let mut all: Vec<HWND> = c
            .numbers
            .iter()
            .flat_map(|n| [n.minus, n.field, n.plus])
            .collect();
        all.extend(&c.switches);
        all.extend([c.chase, c.choose_picture, c.use_default_picture, c.faces]);
        all.extend(self.apps.borrow().iter().flat_map(|row| [row.remove, row.switch]));
        all.push(c.add);
        all
    }

    // ----- Scrolling -----

    /// Scrolls down by `by` DIPs (up if negative).
    fn scroll_by(&self, by: f32) {
        let mut scroller = self.scroller.get();
        if scroller.scroll_by(by) {
            self.scroller.set(scroller);
            self.scrolled();
        }
    }

    fn scroll_to(&self, offset: f32) {
        let mut scroller = self.scroller.get();
        if scroller.scroll_to(offset) {
            self.scroller.set(scroller);
            self.scrolled();
        }
    }

    /// Scrolls just enough to show `control`, such as one Tab moved to.
    fn show_control(&self, control: HWND) {
        let Some(area) = self.layout.borrow().area_of(control) else {
            return;
        };
        let mut scroller = self.scroller.get();
        if scroller.scroll_to_show(area.top - FOCUS_MARGIN, area.bottom + FOCUS_MARGIN) {
            self.scroller.set(scroller);
            self.scrolled();
        }
    }

    fn scrolled(&self) {
        self.place_controls();
        // SAFETY: a plain call on our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), None, false) };
    }

    /// The mouse was pressed on the page (not on a control). On the scroll
    /// bar, it grabs it; elsewhere along the bar's track, it moves a page.
    fn mouse_down(&self, x: f32, y: f32) {
        let scroller = self.scroller.get();
        let Some((thumb_top, thumb_height)) = scroller.thumb() else {
            return;
        };
        if x < PAGE_WIDTH - BAR_ZONE {
            return;
        }
        // Clicking the track above or below the bar moves most of a window's
        // height, keeping a little of what was showing in view.
        let page = scroller.view() * 0.9;
        if y < thumb_top {
            self.scroll_by(-page);
        } else if y > thumb_top + thumb_height {
            self.scroll_by(page);
        } else {
            self.dragging.set(Some(y - thumb_top));
            // SAFETY: a plain call on our own window: the mouse is followed
            // even outside it until let go.
            unsafe { SetCapture(self.hwnd.get()) };
            self.redraw_bar();
        }
    }

    fn mouse_moved(&self, y: f32) {
        if let Some(grabbed_at) = self.dragging.get() {
            let offset = self.scroller.get().offset_for_thumb(y - grabbed_at);
            self.scroll_to(offset);
        }
    }

    fn mouse_up(&self) {
        if self.dragging.get().is_some() {
            // SAFETY: a plain call. It sends WM_CAPTURECHANGED, which ends
            // the drag (see `handle`).
            let _ = unsafe { ReleaseCapture() };
        }
    }

    fn redraw_bar(&self) {
        // SAFETY: a plain call on our own window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), None, false) };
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
            select_all(parts.field);
        }
    }

    fn flip(&self, switch: Switch) {
        self.change(|settings| switch.set(settings, !switch.is_on(settings)));
        self.show_state();
    }

    /// The switch next to an app: chase it or not.
    fn flip_app(&self, index: usize) {
        self.change(|settings| {
            if let Some(app) = settings.hostile_apps.get_mut(index) {
                app.enabled = !app.enabled;
            }
        });
        self.show_state();
    }

    fn remove_app(&self, index: usize) {
        self.change(|settings| {
            if index < settings.hostile_apps.len() {
                settings.hostile_apps.remove(index);
            }
        });
        self.rebuild_app_list();
    }

    /// Redraws the switches and menu for the settings now.
    fn show_state(&self) {
        let settings = self.settings.borrow().clone();
        self.show_switches_and_menu(&settings);
    }

    /// Opens a menu under `button` with `items` (each one's number and
    /// words, or `None` for a line between them), and returns the number of
    /// the one picked, or 0 if none was.
    fn pop_up_menu(&self, button: HWND, items: &[(usize, Option<&str>, bool, bool)]) -> usize {
        let mut area = RECT::default();
        // SAFETY: plain calls. The menu is destroyed before returning.
        unsafe {
            let _ = GetWindowRect(button, &mut area);
            let Ok(menu) = CreatePopupMenu() else {
                return 0;
            };
            for &(id, words, checked, usable) in items {
                match words {
                    None => {
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                    }
                    Some(words) => {
                        let mut flags = MF_STRING;
                        if checked {
                            flags |= MF_CHECKED;
                        }
                        if !usable {
                            flags |= MF_GRAYED;
                        }
                        let _ = AppendMenuW(menu, flags, id, &HSTRING::from(words));
                    }
                }
            }
            // A menu only opens for the window in front, which this may not
            // be if a screen reader pressed the button.
            let _ = SetForegroundWindow(self.hwnd.get());
            let picked = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
                area.left,
                area.bottom,
                None,
                self.hwnd.get(),
                None,
            );
            let _ = DestroyMenu(menu);
            picked.0 as usize
        }
    }

    /// Opens the "Chase apps" menu under its button, and uses the choice.
    fn choose_chase(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        let now = self.settings.borrow().chase_apps;
        if let Some(choice) = self.pick_choice(controls.chase, &CHASE_CHOICES, &now) {
            self.change(|settings| settings.chase_apps = choice);
            self.show_state();
        }
    }

    /// Opens the "Picture faces" menu under its button, and uses the choice.
    fn choose_faces(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        let now = self.settings.borrow().pet_faces;
        if let Some(choice) = self.pick_choice(controls.faces, &FACE_CHOICES, &now) {
            self.change(|settings| settings.pet_faces = choice);
            self.show_state();
        }
    }

    /// Opens a menu of `choices` under `button`, with a tick by `now`.
    /// Returns the one picked, if any.
    fn pick_choice<T: Copy + PartialEq>(
        &self,
        button: HWND,
        choices: &[(&str, T)],
        now: &T,
    ) -> Option<T> {
        let chosen = position_of(choices, now);
        // Numbered from 1, as 0 means nothing was picked.
        let items: Vec<_> = choices
            .iter()
            .enumerate()
            .map(|(index, (title, _))| (index + 1, Some(*title), index == chosen, true))
            .collect();
        let picked = self.pop_up_menu(button, &items);
        picked
            .checked_sub(1)
            .and_then(|index| choices.get(index))
            .map(|(_, choice)| *choice)
    }

    // ----- The pet's picture -----

    /// "Choose…": asks for a picture file, and uses it.
    fn choose_picture(&self) {
        let choice = FileChoice {
            title: form::CHOOSE_PICTURE_TITLE,
            button: form::USE_PICTURE,
            kind: "Pictures",
            extensions: &FILE_TYPES,
        };
        if let Some(path) = dialogs::choose_file(self.hwnd.get(), &choice) {
            self.use_picture(&path);
        }
    }

    /// Copies a picture in and makes it the pet, or explains why it can't.
    fn use_picture(&self, path: &std::path::Path) {
        match pet_image::import(path) {
            Ok(name) => {
                self.change(|settings| settings.pet_picture = Some(name.clone()));
                // The pet has loaded the new picture by now, so the old copy
                // can go.
                pet_image::remove_unused(Some(&name));
                let settings = self.settings.borrow().clone();
                self.show_picture(&settings);
            }
            Err(error) => {
                dialogs::show_problem(self.hwnd.get(), form::PICTURE_PROBLEM, &error.explain())
            }
        }
    }

    /// "Use Default": goes back to the built-in pet, facing the way it was
    /// drawn.
    fn use_default_picture(&self) {
        self.change(|settings| {
            settings.pet_picture = None;
            settings.pet_faces = Facing::Left;
        });
        pet_image::remove_unused(None);
        let settings = self.settings.borrow().clone();
        self.show_picture(&settings);
        self.show_switches_and_menu(&settings);
    }

    /// A file was dropped on the window: used as the pet's picture. If
    /// several were dropped, the first one.
    fn files_dropped(&self, drop: HDROP) {
        // SAFETY: `drop` is the one Windows just sent, and is finished with
        // (which frees it) before anything else happens.
        let path = unsafe {
            let length = DragQueryFileW(drop, 0, None) as usize;
            let mut buffer = vec![0u16; length + 1];
            let copied = DragQueryFileW(drop, 0, Some(&mut buffer)) as usize;
            DragFinish(drop);
            (copied > 0).then(|| std::path::PathBuf::from(String::from_utf16_lossy(&buffer[..copied])))
        };
        if let Some(path) = path {
            // Brought to the front, so its message isn't hidden behind
            // File Explorer.
            // SAFETY: a plain call on our own window.
            let _ = unsafe { SetForegroundWindow(self.hwnd.get()) };
            self.use_picture(&path);
        }
    }

    /// Opens a menu of the apps open now, plus a way to pick a program file.
    fn show_add_menu(&self) {
        let Some(controls) = self.controls.get() else {
            return;
        };
        let offered = {
            let settings = self.settings.borrow().clone();
            // Apps that are listed already, or protected, aren't offered.
            app_picker::open_apps(|program| settings.is_listed(program) || is_protected(program))
        };
        let mut items: Vec<(usize, Option<&str>, bool, bool)> = Vec::new();
        if offered.is_empty() {
            items.push((0, Some(form::NO_OTHER_APPS), false, false));
        }
        items.extend(
            offered
                .iter()
                .enumerate()
                .map(|(index, app)| (index + 1, Some(app.name.as_str()), false, true)),
        );
        items.push((0, None, false, true));
        items.push((MENU_CHOOSE_FILE, Some(form::CHOOSE_APP_FILE), false, true));
        let picked = self.pop_up_menu(controls.add, &items);
        if picked == MENU_CHOOSE_FILE {
            if let Some(app) = app_picker::choose_program(self.hwnd.get()) {
                self.add_app(app);
            }
        } else if let Some(app) = picked.checked_sub(1).and_then(|i| offered.get(i)) {
            self.add_app(app.clone());
        }
    }

    /// Adds an app to the list, or explains why it can't be.
    fn add_app(&self, app: Candidate) {
        let result = self
            .settings
            .borrow_mut()
            .add_hostile_app(&app.name, &app.program);
        let problem = match result {
            Ok(()) => {
                self.change(|_| {}); // Already added above; just pass it on.
                self.rebuild_app_list();
                // Show the new row.
                let newest = self.apps.borrow().last().map(|row| row.switch);
                if let Some(row) = newest {
                    self.show_control(row);
                }
                return;
            }
            Err(AddAppError::Protected) => form::protected_problem(&app.name),
            Err(AddAppError::AlreadyListed) => form::already_listed_problem(&app.name),
        };
        dialogs::show_problem(self.hwnd.get(), &problem.0, problem.1);
    }

    // ----- Messages from Windows -----

    /// Handles a message, or returns `None` to let Windows handle it.
    fn handle(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let hwnd = self.hwnd.get();
        // Where the mouse is, for mouse messages: the low and high halves of
        // `lparam`, each a signed number of pixels, turned into DIPs.
        let mouse_x = f32::from(lparam.0 as i16) / self.scale();
        let mouse_y = f32::from((lparam.0 >> 16) as i16) / self.scale();
        match message {
            WM_COMMAND => {
                // The low half of `wparam` is the control's number, the high
                // half what happened to it, and `lparam` the control.
                let id = (wparam.0 & 0xffff) as u16;
                let event = ((wparam.0 >> 16) & 0xffff) as u32;
                self.command(id, event, HWND(lparam.0 as *mut _));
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
            WM_MOUSEWHEEL => {
                // How far the wheel turned: 120 for each notch, up being
                // positive. Windows says how many lines a notch scrolls.
                let notches = f32::from((wparam.0 >> 16) as i16) / 120.0;
                self.scroll_by(-notches * wheel_lines() * WHEEL_LINE);
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                self.mouse_down(mouse_x, mouse_y);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                self.mouse_moved(mouse_y);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                self.mouse_up();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                self.dragging.set(None);
                self.redraw_bar();
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                // SAFETY: a plain call on our own window.
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                // SAFETY: for this message, `lparam` points to where Windows
                // suggests the window goes.
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                self.fit(Placement::Suggested(suggested));
                self.redraw_all();
                Some(LRESULT(0))
            }
            WM_DROPFILES => {
                self.files_dropped(HDROP(wparam.0 as *mut _));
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
                // The first number box, the first time.
                let first = self.controls.get().and_then(|c| c.numbers.first()).map(|n| n.field);
                let target = if self.all_controls().contains(&last) {
                    Some(last)
                } else {
                    first
                };
                // SAFETY: a plain call on one of our own controls.
                let _ = unsafe { SetFocus(target) };
                // In a number box, select the number, so typing replaces it,
                // as Tab does.
                if let Some(target) = target
                    && self.is_number_box(target)
                {
                    select_all(target);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// Whether the app rows were made again less than a double-click ago
    /// (see `rebuilt_at`).
    fn just_rebuilt(&self) -> bool {
        // SAFETY: a plain call.
        let double_click = Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }));
        self.rebuilt_at
            .get()
            .is_some_and(|at| at.elapsed() < double_click)
    }

    fn is_number_box(&self, control: HWND) -> bool {
        self.controls
            .get()
            .is_some_and(|c| c.numbers.iter().any(|n| n.field == control))
    }

    /// A control was used, or Enter or Escape pressed.
    fn command(&self, id: u16, event: u32, control: HWND) {
        let clicked = event == BN_CLICKED || event == BN_DOUBLECLICKED;
        let in_range = |base: u16, count: usize| {
            id.checked_sub(base)
                .map(usize::from)
                .filter(|&index| index < count)
        };
        let apps = self.apps.borrow().len();
        // Whatever Tab moves to is scrolled into view.
        if (event == BN_SETFOCUS || event == EN_SETFOCUS) && !self.rebuilding.get() {
            self.show_control(control);
        }
        if id == ID_ESCAPE {
            // SAFETY: a plain call on our own window.
            let _ = unsafe { ShowWindow(self.hwnd.get(), SW_HIDE) };
        } else if id == ID_ENTER {
            self.press_focused();
        } else if let Some(index) = in_range(ID_FIELD, NUMBERS.len()) {
            match event {
                EN_CHANGE => self.number_typed(index),
                EN_SETFOCUS => self.set_focused_field(Some(index)),
                EN_KILLFOCUS => {
                    self.tidy_number(index);
                    self.set_focused_field(None);
                }
                _ => {}
            }
        } else if let Some(index) = in_range(ID_MINUS, NUMBERS.len()).filter(|_| clicked) {
            self.step(index, false);
        } else if let Some(index) = in_range(ID_PLUS, NUMBERS.len()).filter(|_| clicked) {
            self.step(index, true);
        } else if let Some(index) = in_range(ID_SWITCH, Switch::ALL.len()) {
            if clicked {
                self.flip(Switch::ALL[index]);
            } else if event == BN_SETFOCUS || event == BN_KILLFOCUS {
                // Screen readers are told which switch has focus.
                self.show_state();
            }
        } else if let Some(index) = in_range(ID_APP_SWITCH, apps) {
            if clicked {
                self.flip_app(index);
            } else if event == BN_SETFOCUS || event == BN_KILLFOCUS {
                self.show_state();
            }
        } else if let Some(index) = in_range(ID_APP_REMOVE, apps).filter(|_| clicked) {
            if !self.just_rebuilt() {
                self.remove_app(index);
            }
        } else if id == ID_CHASE && clicked {
            self.choose_chase();
        } else if id == ID_CHOOSE_PICTURE && clicked {
            self.choose_picture();
        } else if id == ID_USE_DEFAULT_PICTURE && clicked {
            self.use_default_picture();
        } else if id == ID_FACES && clicked {
            self.choose_faces();
        } else if id == ID_ADD && clicked {
            self.show_add_menu();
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
            self.command(id, BN_CLICKED, focus);
        }
    }

    /// Highlights the box of the number being typed in.
    fn set_focused_field(&self, index: Option<usize>) {
        let old = self.focused_field.replace(index);
        let scale = self.scale();
        let offset = self.scroller.get().offset();
        let fields = self.layout.borrow().fields.clone();
        for area in [old, index].into_iter().flatten().filter_map(|i| fields.get(i)) {
            // A little bigger than the box, to cover its outline.
            let area = draw::inset(*area, -2.0);
            let rect = RECT {
                left: (area.left * scale).floor() as i32,
                top: ((area.top - offset) * scale).floor() as i32,
                right: (area.right * scale).ceil() as i32,
                bottom: ((area.bottom - offset) * scale).ceil() as i32,
            };
            // SAFETY: a plain call on our own window.
            let _ = unsafe { InvalidateRect(Some(self.hwnd.get()), Some(&rect), false) };
        }
    }

    // ----- Drawing -----

    /// Paints the page, scrolled, and the scroll bar over it.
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
                canvas.clear(theme::d2d(Colour::Canvas, dark, 1.0));
                let scroller = self.scroller.get();
                canvas.shift(0.0, -scroller.offset());
                settings_page::paint(
                    &canvas,
                    &self.layout.borrow(),
                    self.focused_field.get(),
                    self.picture.borrow().as_ref(),
                    dark,
                );
                canvas.shift(0.0, 0.0);
                if let Some((top, height)) = scroller.thumb() {
                    // Stronger while it is being dragged.
                    let alpha = if self.dragging.get().is_some() { 0.8 } else { 0.5 };
                    let left = canvas.width - BAR_GAP - BAR_WIDTH;
                    canvas.pill(
                        draw::rect(left, top + BAR_GAP, BAR_WIDTH, height - 2.0 * BAR_GAP),
                        theme::d2d(Colour::Faint, dark, alpha),
                    );
                }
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
        // Every control sits on a card, except the "Add App…" button.
        let background = if id == ID_ADD {
            Colour::Canvas
        } else {
            Colour::Surface
        };
        canvas.clear(theme::d2d(background, dark, 1.0));
        let look = ButtonLook::of(item, dark);
        let settings = self.settings.borrow();
        let numbers = NUMBERS.len() as u16;
        let apps = settings.hostile_apps.len().min(MOST_APPS) as u16;
        if (ID_SWITCH..ID_SWITCH + Switch::ALL.len() as u16).contains(&id) {
            let switch = Switch::ALL[usize::from(id - ID_SWITCH)];
            controls::draw_switch(&canvas, switch.is_on(&settings), look);
        } else if (ID_APP_SWITCH..ID_APP_SWITCH + apps).contains(&id) {
            let on = settings.hostile_apps[usize::from(id - ID_APP_SWITCH)].enabled;
            controls::draw_switch(&canvas, on, look);
        } else if (ID_APP_REMOVE..ID_APP_REMOVE + apps).contains(&id) {
            controls::draw_button(&canvas, form::REMOVE, SMALL_BUTTON_FONT, None, look);
        } else if id == ID_ADD {
            controls::draw_button(&canvas, form::ADD_APP, SMALL_BUTTON_FONT, None, look);
        } else if id == ID_CHASE {
            let chosen = position_of(&CHASE_CHOICES, &settings.chase_apps);
            controls::draw_menu_button(&canvas, CHASE_CHOICES[chosen].0, FIELD_FONT, look);
        } else if id == ID_FACES {
            let chosen = position_of(&FACE_CHOICES, &settings.pet_faces);
            controls::draw_menu_button(&canvas, FACE_CHOICES[chosen].0, FIELD_FONT, look);
        } else if id == ID_CHOOSE_PICTURE {
            controls::draw_button(&canvas, form::CHOOSE_PICTURE, SMALL_BUTTON_FONT, None, look);
        } else if id == ID_USE_DEFAULT_PICTURE {
            controls::draw_button(&canvas, form::USE_DEFAULT_PICTURE, SMALL_BUTTON_FONT, None, look);
        } else if (ID_MINUS..ID_MINUS + numbers).contains(&id) {
            controls::draw_step_button(&canvas, false, look);
        } else if (ID_PLUS..ID_PLUS + numbers).contains(&id) {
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

/// How many lines one notch of the mouse wheel scrolls, as set in Windows.
fn wheel_lines() -> f32 {
    let mut lines: u32 = 3;
    // SAFETY: `lines` is the kind of value this setting writes.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    // A huge number means "a screenful at a time"; a few lines will do.
    lines.min(10) as f32
}

/// Makes the window's fixed controls, in the order Tab moves through them.
///
/// # Safety
/// `parent` and `instance` must be valid.
unsafe fn make_controls(parent: HWND, instance: HINSTANCE) -> Controls {
    let button = WINDOW_STYLE(BS_OWNERDRAW as u32);
    // `BS_NOTIFY` makes a button report when it gains or loses focus, so it
    // can be scrolled into view and screen readers kept up to date.
    let tab_button = WINDOW_STYLE((BS_OWNERDRAW | BS_NOTIFY) as u32) | WS_TABSTOP;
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
            .enumerate()
            .map(|(index, switch)| {
                let id = ID_SWITCH + index as u16;
                let control = child(parent, instance, w!("BUTTON"), switch.name(), tab_button, id);
                press_reliably(control);
                control
            })
            .collect();
        let chase = child(
            parent,
            instance,
            w!("BUTTON"),
            form::CHASE_APPS.title,
            tab_button,
            ID_CHASE,
        );
        // The button only says "Choose…"; screen readers hear what for.
        let choose_picture = child(
            parent,
            instance,
            w!("BUTTON"),
            form::CHOOSE_PICTURE_TITLE,
            tab_button,
            ID_CHOOSE_PICTURE,
        );
        let use_default_picture = child(
            parent,
            instance,
            w!("BUTTON"),
            form::USE_DEFAULT_PICTURE,
            tab_button,
            ID_USE_DEFAULT_PICTURE,
        );
        let faces = child(
            parent,
            instance,
            w!("BUTTON"),
            form::PICTURE_FACES.title,
            tab_button,
            ID_FACES,
        );
        let add = child(parent, instance, w!("BUTTON"), form::ADD_APP, tab_button, ID_ADD);
        for control in [chase, choose_picture, use_default_picture, faces, add] {
            press_reliably(control);
        }
        Controls {
            numbers,
            switches,
            chase,
            choose_picture,
            use_default_picture,
            faces,
            add,
        }
    }
}

/// Selects all the text in a text box, so typing replaces it.
fn select_all(field: HWND) {
    // SAFETY: a plain message to one of our own controls.
    unsafe { SendMessageW(field, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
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
