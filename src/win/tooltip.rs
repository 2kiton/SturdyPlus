//! A tooltip: the small note that appears when the mouse rests on part of
//! a window. Used for the greyed-out pet button, to say why it can't be
//! pressed, as on the Mac, and for the days in the Stats window.
//!
//! A greyed-out ("disabled") control gets no mouse messages; Windows sends
//! them to the window it is in instead. So the tooltip watches an area of
//! that window rather than the control itself.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TOOLTIPS_CLASSW, TTF_SUBCLASS,
    TOOLTIP_FLAGS, TTM_ACTIVATE, TTM_ADDTOOLW, TTM_NEWTOOLRECTW, TTM_SETMAXTIPWIDTH, TTS_ALWAYSTIP,
    TTM_UPDATETIPTEXTW, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, SendMessageW, WINDOW_STYLE, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PWSTR, w};

/// The tooltip's number for its one area. Any number works.
const AREA_ID: usize = 1;
/// The widest the note gets before its words wrap, in pixels.
const MAX_WIDTH: isize = 300;

pub struct Tooltip {
    hwnd: HWND,
    owner: HWND,
    /// The words, kept alive and ending in a zero, as Windows reads them
    /// from here.
    text: RefCell<Vec<u16>>,
}

impl Tooltip {
    /// A tooltip saying `text` over part of `owner`, switched off. Returns
    /// `None` if Windows can't make it, which only loses the note.
    pub fn new(owner: HWND, text: &str) -> Option<Self> {
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES, // The group tooltips are in.
        };
        // SAFETY: plain calls with valid arguments. The tooltip belongs to
        // `owner`, so Windows removes it with that window.
        let hwnd = unsafe {
            let _ = InitCommonControlsEx(&controls);
            CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                w!(""),
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                Some(owner),
                None,
                GetModuleHandleW(None).ok().map(Into::into),
                None,
            )
            .ok()?
        };
        let tooltip = Self {
            hwnd,
            owner,
            text: RefCell::new(text.encode_utf16().chain([0]).collect()),
        };
        // `TTF_SUBCLASS` makes the tooltip watch the mouse over `owner` by
        // itself.
        tooltip.send(TTM_ADDTOOLW, TTF_SUBCLASS, RECT::default());
        tooltip.message(TTM_SETMAXTIPWIDTH, 0, MAX_WIDTH);
        tooltip.set_active(false);
        Some(tooltip)
    }

    /// Changes the area of the owner the tooltip watches, in pixels.
    pub fn set_area(&self, area: RECT) {
        self.send(TTM_NEWTOOLRECTW, TOOLTIP_FLAGS(0), area);
    }

    /// Changes what the note says.
    pub fn set_text(&self, text: &str) {
        self.text.replace(text.encode_utf16().chain([0]).collect());
        self.send(TTM_UPDATETIPTEXTW, TOOLTIP_FLAGS(0), RECT::default());
    }

    /// Switches the note on or off.
    pub fn set_active(&self, active: bool) {
        self.message(TTM_ACTIVATE, usize::from(active), 0);
    }

    /// Sends a message that describes the tooltip's area.
    fn send(&self, message: u32, flags: TOOLTIP_FLAGS, rect: RECT) {
        let info = TTTOOLINFOW {
            // The size Windows' older tooltips expect, without the last
            // field. Newer ones accept it too. (The app uses the older
            // version, as it has no manifest asking for the newer one.)
            cbSize: (size_of::<TTTOOLINFOW>() - size_of::<*mut core::ffi::c_void>()) as u32,
            uFlags: flags,
            hwnd: self.owner,
            uId: AREA_ID,
            rect,
            lpszText: PWSTR(self.text.borrow().as_ptr().cast_mut()),
            ..Default::default()
        };
        self.message(message, 0, (&raw const info) as isize);
    }

    fn message(&self, message: u32, wparam: usize, lparam: isize) {
        // SAFETY: a message to our own tooltip. Anything `lparam` points to
        // lives until it returns.
        unsafe {
            SendMessageW(
                self.hwnd,
                message,
                Some(WPARAM(wparam)),
                Some(LPARAM(lparam)),
            )
        };
    }
}
