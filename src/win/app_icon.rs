//! The app's icon, for the title bars of the timer, Settings and Stats
//! windows and for Alt+Tab. `build.rs` builds it into the .exe file from
//! `assets/AppIcon.ico`. (The tray icon is drawn separately, in `tray.rs`.)
//!
//! Windows doesn't give a program's windows its icon by itself: each kind of
//! window ("class") names the icons it uses when it is registered.

use windows::Win32::Foundation::{HANDLE, HINSTANCE};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HICON, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON,
    SM_CYICON, SM_CYSMICON, SYSTEM_METRICS_INDEX,
};
use windows::core::PCWSTR;

/// The icon's number inside the .exe, as set in `build.rs`.
const ICON_ID: u16 = 1;

/// The large icon (Alt+Tab) and the small one (title bars), for a window
/// class's `hIcon` and `hIconSm`. Each is picked from the .ico's sizes for
/// the screen's scale. Missing icons are left empty, which shows Windows'
/// plain program icon, so a build without one still works.
pub fn icons(instance: HINSTANCE) -> (HICON, HICON) {
    (
        load(instance, SM_CXICON, SM_CYICON),
        load(instance, SM_CXSMICON, SM_CYSMICON),
    )
}

/// Loads the icon at the size Windows uses for `width` and `height`.
fn load(instance: HINSTANCE, width: SYSTEM_METRICS_INDEX, height: SYSTEM_METRICS_INDEX) -> HICON {
    // SAFETY: `instance` is this program. A number written as a pointer is
    // how Windows names resources by number (MAKEINTRESOURCE). `LR_SHARED`
    // lets Windows keep the icon for as long as the program runs, so it is
    // never destroyed here, and loading it again gives the same one.
    unsafe {
        LoadImageW(
            Some(instance),
            PCWSTR(ICON_ID as usize as *const u16),
            IMAGE_ICON,
            GetSystemMetrics(width),
            GetSystemMetrics(height),
            LR_SHARED,
        )
    }
    .map(|handle: HANDLE| HICON(handle.0))
    .unwrap_or_default()
}
