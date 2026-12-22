//! Light and Dark Mode on Windows, and turning the shared colours from
//! `logic/palette.rs` into ones Windows can draw with.
//!
//! Windows has two separate switches in Settings > Personalisation > Colours:
//! one for apps (our window) and one for Windows itself (the taskbar, where
//! the tray icon sits). Both are read here.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::{PCWSTR, w};

pub use crate::logic::palette::{Colour, phase_button_colour, phase_colour};

/// Whether apps should be dark.
pub fn apps_are_dark() -> bool {
    !read_light_switch(w!("AppsUseLightTheme"))
}

/// Whether the taskbar is dark.
pub fn taskbar_is_dark() -> bool {
    !read_light_switch(w!("SystemUsesLightTheme"))
}

/// Reads one of the two switches. Windows keeps them in the registry, as 1
/// for light and 0 for dark. Older versions of Windows don't have them, and
/// were always light.
fn read_light_switch(name: PCWSTR) -> bool {
    let mut value: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` has room for the number asked for, and `size` says so.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    result.is_err() || value != 0
}

/// Whether a `WM_SETTINGCHANGE` message means the user switched between
/// Light and Dark Mode. Windows names the change "ImmersiveColorSet".
pub fn is_theme_change(lparam: LPARAM) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    // SAFETY: for this message, a non-zero `lparam` is the text of the
    // setting's name, ending in a zero.
    let name = unsafe { PCWSTR(lparam.0 as *const u16).to_string() };
    name.is_ok_and(|name| name == "ImmersiveColorSet")
}

/// The colour for Direct2D, which draws the window's contents. `alpha` is
/// how solid it is, from 0 (invisible) to 1.
pub fn d2d(colour: Colour, dark: bool, alpha: f32) -> D2D1_COLOR_F {
    let hex = colour.pick(dark);
    let channel = |shift: u32| ((hex >> shift) & 0xff) as f32 / 255.0;
    D2D1_COLOR_F {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: alpha,
    }
}

/// The colour for older parts of Windows, which store it as 0x00BBGGRR:
/// the other way round from the hex codes in `palette.rs`.
pub fn colorref(colour: Colour, dark: bool) -> COLORREF {
    let hex = colour.pick(dark);
    let (r, g, b) = ((hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff);
    COLORREF(b << 16 | g << 8 | r)
}

/// Makes a window's title bar match its contents: the cream or charcoal of
/// the background, with dark title text and buttons in Light Mode and light
/// ones in Dark Mode.
///
/// The colours need Windows 11; Windows 10 just gets a dark or light bar.
pub fn style_title_bar(hwnd: HWND, dark: bool) {
    let dark_flag: u32 = dark.into();
    let caption = colorref(Colour::Canvas, dark);
    let text = colorref(Colour::Ink, dark);
    // SAFETY: each value is the type Windows expects for that setting, and
    // the size given matches it. Failures are harmless, so they're ignored.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark_flag).cast(),
            size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption).cast(),
            size_of::<COLORREF>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            (&raw const text).cast(),
            size_of::<COLORREF>() as u32,
        );
    }
}
