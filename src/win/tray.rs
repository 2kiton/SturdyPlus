//! The icon in the notification area (the "system tray", at the right of the
//! taskbar) and its menu. The Windows twin of `mac/menu_bar.rs`.
//!
//! The icon shows the minutes left on a square in the phase's colour: filled
//! while the timer runs, outlined while it's stopped. Pointing at it shows
//! the exact countdown. Clicking it shows the timer window; right-clicking
//! opens a menu.
//!
//! Like `timer_window.rs`, this only displays things. Menu choices go to
//! `app.rs` as a `Command`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    GWLP_USERDATA, GetSystemMetrics, GetWindowLongPtrW, HICON, ICONINFO, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON,
    SM_MENUDROPALIGNMENT, SetForegroundWindow, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_NULL, WM_SETTINGCHANGE, WNDCLASSEXW, CreateIconIndirect,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::logic::labels;
use crate::logic::timer::{Phase, PomodoroTimer, format_countdown};
use crate::win::app::{self, Command};
use crate::win::draw::{self, Align, Font, Painter, Typeface};
use crate::win::theme::{self, Colour};

const CLASS_NAME: PCWSTR = w!("SturdyPlusTray");

/// The message Windows sends us when something happens to the icon.
const WM_TRAY: u32 = WM_APP + 1;
/// Our icon's number. We only have one.
const ICON_ID: u32 = 1;
/// Windows sends this when the icon is chosen with the keyboard. Its name
/// isn't in the library: it's `NIN_SELECT` with the "keyboard" flag.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// The menu's items, by number. 0 means nothing was chosen.
const MENU_START: usize = 1;
const MENU_SKIP: usize = 2;
const MENU_RESET: usize = 3;
const MENU_SHOW: usize = 4;
const MENU_QUIT: usize = 5;
const MENU_PET: usize = 6;
const MENU_SETTINGS: usize = 7;
const MENU_STATS: usize = 8;

/// Everything the icon and its menu show.
#[derive(Clone, PartialEq)]
pub struct Shown {
    phase: Phase,
    running: bool,
    /// What's written on the icon.
    minutes: String,
    /// Shown when pointing at the icon, and read out by screen readers.
    tooltip: String,
    /// The first line of the menu.
    status: String,
    start_text: &'static str,
    /// Whether the pet is out, and whether the user may put it away now.
    pet_visible: bool,
    pet_can_hide: bool,
    /// Whether the taskbar is dark, which decides the icon's colours.
    dark: bool,
}

impl Shown {
    /// What the icon and menu should show for the timer at `now`.
    ///
    /// `app.rs` works this out while it holds the timer, then lets go of it
    /// before calling `update`. That matters: telling the taskbar about the
    /// icon waits on Explorer, and Windows may deliver other messages to the
    /// app meanwhile, such as "the PC is shutting down", which needs the
    /// timer.
    pub fn of(timer: &PomodoroTimer, pet_visible: bool, now: Duration) -> Self {
        let remaining = timer.remaining(now);
        let started = timer.is_running() || timer.is_paused();
        let phase_name = labels::phase_name(timer.phase());
        let mut tooltip = format!("Sturdy+, {phase_name}");
        if timer.is_paused() {
            tooltip.push_str(", paused");
        }
        if started {
            tooltip.push_str(&format!(", {}", format_countdown(remaining)));
        }
        Self {
            phase: timer.phase(),
            running: timer.is_running(),
            minutes: minutes_text(remaining),
            tooltip,
            status: format!("{phase_name}: {}", labels::progress_text(timer)),
            start_text: labels::start_button_text(timer),
            pet_visible,
            pet_can_hide: timer.pet_can_hide(),
            dark: theme::taskbar_is_dark(),
        }
    }
}

pub struct Tray {
    /// A hidden window that receives the icon's messages.
    hwnd: Cell<HWND>,
    painter: Rc<Painter>,
    /// What is shown now. See `update`.
    shown: RefCell<Option<Shown>>,
    /// The icon's current picture, kept until it's replaced.
    icon: Cell<HICON>,
    /// Whether the icon is in the tray.
    added: Cell<bool>,
    /// Windows broadcasts this when the taskbar restarts, for example after
    /// Explorer crashes. Every app must then add its icon again.
    taskbar_created: u32,
}

impl Tray {
    /// Gets ready to show the icon. It appears on the first `update`.
    pub fn new(painter: Rc<Painter>) -> Rc<Self> {
        // SAFETY: a plain call with a valid name.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let this = Rc::new(Self {
            hwnd: Cell::new(HWND::default()),
            painter,
            shown: RefCell::new(None),
            icon: Cell::new(HICON::default()),
            added: Cell::new(false),
            taskbar_created,
        });
        // SAFETY: the class and window settings are valid. The window keeps
        // a pointer to `this`, which lives as long as the app.
        unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default().into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            RegisterClassExW(&class);
            // A plain window that's never shown. (A "message-only" window
            // would miss the TaskbarCreated broadcast.)
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS_NAME,
                w!("Sturdy+ tray"),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
            .expect("Windows could not make the tray icon's window");
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&this) as isize);
            this.hwnd.set(hwnd);
        }
        this
    }

    /// Makes the icon and menu show `new`, from `Shown::of`.
    ///
    /// This runs four times a second but the icon changes far less often,
    /// so it remembers what is shown and skips the work if nothing is new.
    pub fn update(&self, new: Shown) {
        let old = self.shown.replace(Some(new.clone()));
        if old.as_ref() == Some(&new) && self.added.get() {
            return;
        }
        // Only draw a new picture if the picture changed.
        let same_picture = old.as_ref().is_some_and(|old| {
            (old.phase, old.running, &old.minutes, old.dark)
                == (new.phase, new.running, &new.minutes, new.dark)
        });
        if !same_picture || self.icon.get().is_invalid() {
            self.redraw_icon(&new);
        }
        self.show(&new);
    }

    /// Draws a new picture for the icon, replacing the old one. `show`
    /// puts it on screen.
    fn redraw_icon(&self, shown: &Shown) {
        if let Some(icon) = self.draw_icon(shown) {
            let old = self.icon.replace(icon);
            if !old.is_invalid() {
                // SAFETY: the old picture was ours, and is no longer used.
                let _ = unsafe { DestroyIcon(old) };
            }
        }
    }

    /// Takes the icon out of the tray. Call before quitting, or it lingers
    /// until the mouse passes over it.
    pub fn remove(&self) {
        if self.added.replace(false) {
            let data = self.data();
            // SAFETY: `data` is valid and lives during the call.
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        }
    }

    /// The details Windows needs to find our icon.
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd.get(),
            uID: ICON_ID,
            ..Default::default()
        }
    }

    /// Adds the icon to the tray, or updates it if it's there already.
    fn show(&self, shown: &Shown) {
        let mut data = self.data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = self.icon.get();
        // The tooltip has room for 127 characters and an ending zero.
        for (slot, unit) in data.szTip.iter_mut().take(127).zip(shown.tooltip.encode_utf16()) {
            *slot = unit;
        }
        // SAFETY: `data` is valid and lives during each call.
        unsafe {
            if self.added.get() {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            } else if Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                self.added.set(true);
                // Version 4 is the modern way icons talk to their app.
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
            }
        }
    }

    /// Draws the icon's picture: the minutes left on a rounded square.
    fn draw_icon(&self, shown: &Shown) -> Option<HICON> {
        // SAFETY: plain calls. Everything made here is freed here, except
        // the icon, which is returned.
        unsafe {
            // Small icons are 16 pixels at normal scale, more on sharper
            // screens. The taskbar follows the main screen's scale.
            let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()).max(16);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size,
                    biHeight: -size, // Negative: rows go from the top down.
                    biPlanes: 1,
                    biBitCount: 32, // Blue, green, red and see-through-ness.
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let colour = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let dc = CreateCompatibleDC(None);
            let previous = SelectObject(dc, colour.into());
            let area = RECT {
                left: 0,
                top: 0,
                right: size,
                bottom: size,
            };
            if let Some(canvas) = self.painter.begin_picture(dc, &area, 96) {
                paint_icon(&canvas, shown, size as f32);
                canvas.finish();
            }
            SelectObject(dc, previous);
            let _ = DeleteDC(dc);
            // Make sure the drawing has reached the pixels before reading them.
            let _ = GdiFlush();
            // SAFETY: the bitmap is `size` × `size` pixels of 4 bytes each,
            // and stays alive until it's deleted below.
            let pixels =
                std::slice::from_raw_parts_mut(bits.cast::<u8>(), (size * size * 4) as usize);
            unpremultiply(pixels);

            // Icons also need a black-and-white "mask". With a see-through
            // picture Windows ignores it, but it must still exist.
            let mask_bytes = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
            let mask = CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr().cast()));
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: colour,
            });
            let _ = DeleteObject(mask.into());
            let _ = DeleteObject(colour.into());
            icon.ok()
        }
    }

    /// Opens the menu at the given point on the screen.
    fn show_menu(&self, x: i32, y: i32) {
        // Copied, so nothing is borrowed while the menu is open: the timer
        // keeps updating the icon in the meantime.
        let Some(shown) = self.shown.borrow().clone() else {
            return;
        };
        let hwnd = self.hwnd.get();
        // SAFETY: plain calls. The menu is destroyed before returning.
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let item = |flags, id: usize, text: &str| {
                let _ = AppendMenuW(menu, flags, id, &HSTRING::from(text));
            };
            let separator = || {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            };
            // Greyed out: it's information, not something to click.
            item(MF_STRING | MF_GRAYED, 0, &shown.status);
            separator();
            item(MF_STRING, MENU_START, shown.start_text);
            item(MF_STRING, MENU_SKIP, "Skip");
            item(MF_STRING, MENU_RESET, "Reset");
            separator();
            // Greyed out while the pet has to stay out, as on the Mac.
            let pet_flags = if shown.pet_can_hide {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            item(pet_flags, MENU_PET, labels::pet_button_text(shown.pet_visible));
            item(MF_STRING, MENU_SHOW, "Show Timer");
            item(MF_STRING, MENU_STATS, "Stats…");
            item(MF_STRING, MENU_SETTINGS, "Settings…");
            item(MF_STRING, MENU_QUIT, "Quit Sturdy+");

            // Line the menu up the way the user's Windows prefers (it
            // differs for right-to-left languages, and for left-handed
            // tablet settings).
            let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 {
                TPM_RIGHTALIGN
            } else {
                TPM_LEFTALIGN
            };
            // Without this, the menu wouldn't close when clicking elsewhere.
            let _ = SetForegroundWindow(hwnd);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | side,
                x,
                y,
                None,
                hwnd,
                None,
            );
            // Microsoft's advice, so the menu works properly next time.
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            chosen.0 as usize
        };
        let command = match chosen {
            MENU_START => Command::StartOrPause,
            MENU_SKIP => Command::Skip,
            MENU_RESET => Command::Reset,
            MENU_SHOW => Command::ShowTimer,
            MENU_PET => Command::TogglePet,
            MENU_SETTINGS => Command::ShowSettings,
            MENU_STATS => Command::ShowStats,
            MENU_QUIT => Command::Quit,
            _ => return,
        };
        app::handle(command);
    }

    /// Handles a message, or returns `None` to let Windows handle it.
    fn handle(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        if message == WM_TRAY {
            // With version 4, the low half of `lparam` says what happened,
            // and `wparam` holds where on the screen.
            match (lparam.0 & 0xffff) as u32 {
                NIN_SELECT | NIN_KEYSELECT => app::handle(Command::ShowTimer),
                WM_CONTEXTMENU => {
                    let x = (wparam.0 & 0xffff) as i16;
                    let y = ((wparam.0 >> 16) & 0xffff) as i16;
                    self.show_menu(x.into(), y.into());
                }
                _ => {}
            }
            return Some(LRESULT(0));
        }
        if message == self.taskbar_created {
            self.added.set(false);
            let current = self.shown.borrow().clone();
            if let Some(shown) = current {
                self.show(&shown);
            }
            return Some(LRESULT(0));
        }
        if message == WM_SETTINGCHANGE && theme::is_theme_change(lparam) {
            // The taskbar may have changed colour. Redraw now, in case the
            // timer isn't running to do it.
            let current = self.shown.borrow().clone();
            if let Some(mut shown) = current {
                shown.dark = theme::taskbar_is_dark();
                self.redraw_icon(&shown);
                self.show(&shown);
                *self.shown.borrow_mut() = Some(shown);
            }
        }
        None
    }
}

/// Draws the picture: a rounded square in the phase's colour, filled while
/// running and outlined while stopped, with the minutes left on it.
fn paint_icon(canvas: &draw::Canvas, shown: &Shown, size: f32) {
    let colour = theme::phase_colour(shown.phase);
    let unit = size / 16.0;
    let radius = 3.5 * unit;
    let words_colour = if shown.running {
        canvas.rounded_rect(
            draw::rect(0.0, 0.0, size, size),
            radius,
            theme::d2d(colour, shown.dark, 1.0),
        );
        Colour::Canvas
    } else {
        let line = 1.5 * unit;
        canvas.rounded_outline(
            draw::inset(draw::rect(0.0, 0.0, size, size), line / 2.0),
            radius,
            theme::d2d(colour, shown.dark, 1.0),
            line,
        );
        Colour::Ink
    };
    // Smaller text when three characters need to fit, such as "24h".
    let font_size = if shown.minutes.len() > 2 { 7.0 } else { 9.5 } * unit;
    let font = Font {
        face: Typeface::Text,
        size: font_size,
        weight: draw::BOLD,
        spacing: -0.03 * font_size,
    };
    canvas.text(
        &shown.minutes,
        font,
        theme::d2d(words_colour, shown.dark, 1.0),
        draw::rect(0.0, 0.0, size, size),
        Align::Centre,
    );
}

/// Direct2D stores see-through pixels with their colour already dimmed by
/// how see-through they are ("premultiplied"). Icons expect the full colour,
/// and dim it themselves, so without this the soft edges would come out too
/// dark. Each pixel is blue, green, red, then alpha.
fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = (u16::from(*channel) * 255 / alpha).min(255) as u8;
            }
        }
    }
}

/// The minutes left, rounded up, so a fresh 25 minute session says "25"
/// and the last seconds say "1". Over 99 minutes, it's hours instead.
fn minutes_text(remaining: Duration) -> String {
    let minutes = remaining.as_secs().div_ceil(60);
    if minutes > 99 {
        format!("{}h", minutes.div_ceil(60))
    } else {
        minutes.to_string()
    }
}

/// Where Windows sends the hidden window's messages.
extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer is set right after the window is made, and the
    // `Tray` lives as long as the app. Before that, it's zero.
    unsafe {
        let this = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Tray;
        if let Some(this) = this.as_ref()
            && let Some(result) = this.handle(message, wparam, lparam)
        {
            return result;
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

// Tests: run with `cargo test` on Windows. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_round_up() {
        assert_eq!(minutes_text(Duration::from_secs(25 * 60)), "25");
        assert_eq!(minutes_text(Duration::from_secs(24 * 60 + 1)), "25");
        assert_eq!(minutes_text(Duration::from_secs(1)), "1");
        assert_eq!(minutes_text(Duration::ZERO), "0");
    }

    #[test]
    fn unpremultiply_restores_full_colour() {
        // Half see-through mid-grey, stored dimmed, and untouched extremes.
        let mut pixels = [64, 64, 64, 128, 10, 20, 30, 255, 0, 0, 0, 0];
        unpremultiply(&mut pixels);
        assert_eq!(pixels, [127, 127, 127, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn long_phases_show_hours() {
        assert_eq!(minutes_text(Duration::from_secs(99 * 60)), "99");
        assert_eq!(minutes_text(Duration::from_secs(100 * 60)), "2h");
        assert_eq!(minutes_text(Duration::from_secs(24 * 3600)), "24h");
    }
}
