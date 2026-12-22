//! The self-drawn controls the Windows windows share: making them, placing
//! them, and drawing buttons, on/off switches and menu buttons in Incline's
//! style. The Windows twin of `mac/widgets.rs`.
//!
//! Each is a real Windows control that the window draws itself ("owner
//! drawn"). Being real controls means Tab, Enter and Space work, and screen
//! readers such as Narrator find each one (`accessibility.rs` tells them
//! what kind of control it is).

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FLAGS, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, CallWindowProcW, CreateWindowExW, GWLP_USERDATA, GWLP_WNDPROC, GetDlgCtrlID,
    GetParent, GetWindowLongPtrW, HMENU, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND,
    WNDPROC, WS_CHILD, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR};

use crate::win::draw::{self, Align, Canvas, Font};
use crate::win::theme::{self, Colour};

/// Each control is this much bigger than the shape drawn in it on every
/// side, in DIPs, to leave room for the ring that shows keyboard focus.
pub const FOCUS_ROOM: f32 = 3.0;
/// How solid a greyed-out control is drawn.
const DISABLED_ALPHA: f32 = 0.4;

/// A text control that we draw ourselves. Windows' own name for the style
/// is in a part of the library we don't otherwise need.
pub const SS_OWNERDRAW: u32 = 0x0D;

/// The size of an on/off switch's track, in DIPs, as on the Mac.
pub const SWITCH_SIZE: (f32, f32) = (34.0, 20.0);
/// Space between the switch's round knob and the edge of its track.
const KNOB_GAP: f32 = 2.0;
/// Space either side of a menu button's words, in DIPs.
pub const MENU_BUTTON_PADDING: f32 = 12.0;
/// Room for the arrow at the right of a menu button.
pub const MENU_ARROW_ROOM: f32 = 14.0;

/// The state a control is drawn in.
#[derive(Clone, Copy, Debug)]
pub struct ButtonLook {
    pub pressed: bool,
    /// Whether to show the keyboard focus ring.
    pub focused: bool,
    /// False while greyed out.
    pub enabled: bool,
    pub dark: bool,
}

impl ButtonLook {
    /// Reads the state Windows passes with a request to draw a control.
    pub fn of(item: &DRAWITEMSTRUCT, dark: bool) -> Self {
        let state = |flag: ODS_FLAGS| item.itemState.0 & flag.0 != 0;
        Self {
            pressed: state(ODS_SELECTED),
            // Windows only shows the ring once the keyboard has been used.
            focused: state(ODS_FOCUS) && !state(ODS_NOFOCUSRECT),
            enabled: !state(ODS_DISABLED),
            dark,
        }
    }
}

/// The whole of a control's canvas, less the room left for the focus ring.
fn shape_area(canvas: &Canvas) -> D2D_RECT_F {
    draw::inset(
        draw::rect(0.0, 0.0, canvas.width, canvas.height),
        FOCUS_ROOM,
    )
}

/// The ring that shows which control Tab has reached.
fn draw_focus_ring(canvas: &Canvas, look: ButtonLook) {
    if look.focused {
        canvas.pill_outline(
            draw::inset(draw::rect(0.0, 0.0, canvas.width, canvas.height), 1.0),
            theme::d2d(Colour::Ink, look.dark, 1.0),
            2.0,
        );
    }
}

/// A pill-shaped button. `fill` is its colour, or `None` for an outline.
pub fn draw_button(canvas: &Canvas, words: &str, font: Font, fill: Option<Colour>, look: ButtonLook) {
    let ButtonLook {
        pressed,
        enabled,
        dark,
        ..
    } = look;
    // A greyed-out button is drawn faintly, as on the Mac.
    let alpha = if enabled { 1.0 } else { DISABLED_ALPHA };
    let shape = shape_area(canvas);
    let words_colour = match fill {
        Some(fill) => {
            canvas.pill(shape, theme::d2d(fill, dark, alpha));
            // A filled button darkens a little while pressed.
            if pressed {
                canvas.pill(shape, shade(0.18));
            }
            Colour::Canvas
        }
        None => {
            draw_outline(canvas, shape, pressed, dark, alpha);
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
    draw_focus_ring(canvas, look);
}

/// An outlined pill, filled in while pressed.
fn draw_outline(
    canvas: &Canvas,
    shape: D2D_RECT_F,
    pressed: bool,
    dark: bool,
    alpha: f32,
) {
    if pressed {
        canvas.pill(shape, theme::d2d(Colour::Surface2, dark, 1.0));
    }
    // Moved in by half a DIP so the outline isn't cut off.
    canvas.pill_outline(
        draw::inset(shape, 0.5),
        theme::d2d(Colour::Line, dark, alpha),
        1.0,
    );
}

/// A small round outlined button with a minus or plus sign, for stepping a
/// number down or up.
pub fn draw_step_button(canvas: &Canvas, plus: bool, look: ButtonLook) {
    let shape = shape_area(canvas);
    draw_outline(canvas, shape, look.pressed, look.dark, 1.0);
    // The sign is drawn as lines, which stay sharper than a character.
    let colour = theme::d2d(Colour::Muted, look.dark, 1.0);
    let (x, y) = (canvas.width / 2.0, canvas.height / 2.0);
    let arm = 4.5;
    canvas.line((x - arm, y), (x + arm, y), colour, 1.5);
    if plus {
        canvas.line((x, y - arm), (x, y + arm), colour, 1.5);
    }
    draw_focus_ring(canvas, look);
}

/// An on/off switch: a green track with the knob on the right when on, a
/// grey one with the knob on the left when off, as on the Mac.
pub fn draw_switch(canvas: &Canvas, on: bool, look: ButtonLook) {
    let track = shape_area(canvas);
    // Faint rather than a paler grey, so the switch can still be made out
    // when it is off.
    let colour = if on { Colour::Moss } else { Colour::Faint };
    canvas.pill(track, theme::d2d(colour, look.dark, 1.0));
    if look.pressed {
        canvas.pill(track, shade(0.15));
    }
    let knob = (track.bottom - track.top) / 2.0 - KNOB_GAP;
    let x = if on {
        track.right - KNOB_GAP - knob
    } else {
        track.left + KNOB_GAP + knob
    };
    let white = D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
    canvas.dot(x, (track.top + track.bottom) / 2.0, knob, white);
    draw_focus_ring(canvas, look);
}

/// A button that opens a menu of choices, showing the one chosen and a
/// small arrow pointing down: Windows' version of the Mac's pop-up button.
pub fn draw_menu_button(canvas: &Canvas, words: &str, font: Font, look: ButtonLook) {
    let shape = shape_area(canvas);
    draw_outline(canvas, shape, look.pressed, look.dark, 1.0);
    let padding = MENU_BUTTON_PADDING;
    let mut words_area = shape;
    words_area.left += padding;
    words_area.right -= padding + MENU_ARROW_ROOM;
    canvas.text(
        words,
        font,
        theme::d2d(Colour::Ink, look.dark, 1.0),
        words_area,
        Align::Left,
    );
    // A small "v", drawn as two lines.
    let colour = theme::d2d(Colour::Muted, look.dark, 1.0);
    let x = shape.right - padding - MENU_ARROW_ROOM / 2.0;
    let y = (shape.top + shape.bottom) / 2.0;
    canvas.line((x - 4.0, y - 2.0), (x, y + 2.0), colour, 1.5);
    canvas.line((x, y + 2.0), (x + 4.0, y - 2.0), colour, 1.5);
    draw_focus_ring(canvas, look);
}

/// See-through black, to darken something while it's pressed.
fn shade(alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: alpha,
        ..Default::default()
    }
}

// ----- Making and changing controls -----

/// Makes a control inside a window.
///
/// # Safety
/// `parent` and `instance` must be valid.
pub unsafe fn child(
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

pub fn place_at(control: HWND, x: i32, y: i32, width: i32, height: i32) {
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
pub fn set_text(control: HWND, text: &str) {
    // SAFETY: a plain call on one of our own controls.
    let _ = unsafe { SetWindowTextW(control, &HSTRING::from(text)) };
}

/// Asks Windows to draw a control again soon.
pub fn redraw(control: HWND) {
    // SAFETY: a plain call on one of our own controls.
    let _ = unsafe { InvalidateRect(Some(control), None, false) };
}

/// Puts `handler` in front of a control's own message handler
/// ("subclassing"), so it sees the control's messages first. It passes on
/// what it doesn't handle with `call_original`.
///
/// # Safety
/// `control` must be one of our own controls that doesn't use its spare
/// slot (GWLP_USERDATA), which holds the original handler, and this must be
/// called once for it.
pub unsafe fn subclass(control: HWND, handler: WNDPROC) {
    let handler = handler.map_or(0, |handler| handler as usize as isize);
    // SAFETY: the caller promises it is our control, with the slot free.
    unsafe {
        let original = SetWindowLongPtrW(control, GWLP_WNDPROC, handler);
        SetWindowLongPtrW(control, GWLP_USERDATA, original);
    }
}

/// Hands a message to a subclassed control's own handler.
///
/// # Safety
/// `control` must have been passed to `subclass`.
pub unsafe fn call_original(control: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: `subclass` stored the original handler, a valid window
    // procedure, in this slot.
    unsafe {
        let original: WNDPROC = std::mem::transmute(GetWindowLongPtrW(control, GWLP_USERDATA));
        CallWindowProcW(original, control, message, wparam, lparam)
    }
}

/// Makes a button click straight away when a screen reader presses it.
///
/// Screen readers press buttons with a `BM_CLICK` message, which Windows
/// turns into a pretend mouse click. That can be ignored if our window
/// isn't the active one. Here the button handles `BM_CLICK` itself, by
/// telling the window it was clicked, just as a real click does.
///
/// # Safety
/// As for `subclass`.
pub unsafe fn press_reliably(button: HWND) {
    // SAFETY: passed on from the caller.
    unsafe { subclass(button, Some(button_proc)) };
}

extern "system" fn button_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: `press_reliably` subclassed this button before this could be
    // called.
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
        call_original(hwnd, message, wparam, lparam)
    }
}
