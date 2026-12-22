//! Creates the see-through windows for the pet, its speech bubble and its
//! drops of sweat. The Windows twin of `mac/overlay.rs`.
//!
//! They are "layered" windows: Windows shows a picture we give it, with its
//! see-through parts, instead of asking the window to paint itself. Clicks
//! on fully see-through pixels pass to whatever is underneath. They float
//! above other windows, aren't on the taskbar or in Alt+Tab, and clicking
//! them doesn't take the keyboard away from the app you're working in.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush,
    HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
    IDC_ARROW, LoadCursorW, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::win::draw::{Canvas, Painter};

const CLASS_NAME: PCWSTR = w!("SturdyPlusOverlay");

/// What a window does with a message from Windows. `None` lets Windows
/// handle it.
pub type Handler = Box<dyn Fn(u32, WPARAM, LPARAM) -> Option<LRESULT>>;

/// The picture Windows shows for the window: a bitmap in a device context.
struct Picture {
    dc: HDC,
    bitmap: HBITMAP,
    /// What was in the device context before, put back before deleting it.
    previous: HGDIOBJ,
    size: SIZE,
}

impl Picture {
    /// A see-through bitmap of this size, or `None` if Windows is out of
    /// memory for it.
    fn new(size: SIZE) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy, // Negative: rows go from the top down.
                biPlanes: 1,
                biBitCount: 32, // Blue, green, red and see-through-ness.
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: plain calls with valid arguments. What they make is freed
        // when the `Picture` is dropped.
        unsafe {
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let dc = CreateCompatibleDC(None);
            let previous = SelectObject(dc, bitmap.into());
            Some(Self {
                dc,
                bitmap,
                previous,
                size,
            })
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: these were made in `Picture::new` and are only freed here.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub struct Overlay {
    hwnd: HWND,
    picture: RefCell<Option<Picture>>,
    /// Where its top-left corner is, in pixels.
    position: Cell<POINT>,
    /// How solid the whole window is, from 0 (invisible) to 255.
    opacity: Cell<u8>,
    visible: Cell<bool>,
    /// Kept here and freed on drop. The window holds a pointer to it.
    handler: *mut Handler,
}

impl Overlay {
    /// Creates a hidden overlay. With `click_through`, every click passes
    /// through it. `handler` receives its messages.
    pub fn new(name: &str, click_through: bool, handler: Handler) -> Self {
        let mut style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if click_through {
            style |= WS_EX_TRANSPARENT;
        }
        let handler = Box::into_raw(Box::new(handler));
        // SAFETY: the class and window settings are valid. The window keeps
        // a pointer to `handler`, which lives until the window is destroyed
        // in `drop`.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default().into();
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
                style,
                CLASS_NAME,
                &HSTRING::from(name),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
            .expect("Windows could not make a window for the pet");
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, handler as isize);
            hwnd
        };
        Self {
            hwnd,
            picture: RefCell::new(None),
            position: Cell::new(POINT::default()),
            opacity: Cell::new(255),
            visible: Cell::new(false),
            handler,
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Draws a new picture for the window, `width` × `height` pixels, on a
    /// see-through background. The canvas is measured in pixels.
    pub fn draw(&self, painter: &Painter, width: i32, height: i32, paint: impl FnOnce(&Canvas)) {
        let size = SIZE {
            cx: width.max(1),
            cy: height.max(1),
        };
        // The same bitmap is drawn over while the size stays the same, as
        // the sweat is redrawn many times a second.
        let reuse = self
            .picture
            .borrow()
            .as_ref()
            .is_some_and(|picture| picture.size == size);
        if !reuse {
            let picture = Picture::new(size);
            self.picture.replace(picture);
        }
        if let Some(picture) = self.picture.borrow().as_ref() {
            let area = RECT {
                left: 0,
                top: 0,
                right: size.cx,
                bottom: size.cy,
            };
            // 96 dots per inch makes one unit one pixel.
            if let Some(canvas) = painter.begin_picture(picture.dc, &area, 96) {
                canvas.clear(D2D1_COLOR_F::default()); // See-through.
                paint(&canvas);
                canvas.finish();
            }
            // SAFETY: a plain call. Makes sure all the drawing has reached
            // the bitmap.
            let _ = unsafe { GdiFlush() };
        }
        self.present();
    }

    /// Moves the window's top-left corner to `position`, in pixels.
    pub fn move_to(&self, position: POINT) {
        if self.position.replace(position) != position {
            self.present();
        }
    }

    /// Makes the whole window more or less see-through.
    pub fn set_opacity(&self, opacity: u8) {
        if self.opacity.replace(opacity) != opacity {
            self.present();
        }
    }

    /// Changes the text screen readers read for the window.
    pub fn set_name(&self, name: &str) {
        // SAFETY: a plain call on our own window.
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(name)) };
    }

    pub fn is_visible(&self) -> bool {
        self.visible.get()
    }

    pub fn show(&self) {
        if !self.visible.replace(true) {
            // SAFETY: a plain call on our own window. "No activate" leaves
            // the keyboard with the app the user is in.
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
        }
    }

    pub fn hide(&self) {
        if self.visible.replace(false) {
            // SAFETY: a plain call on our own window.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// Hands Windows the current picture, position and opacity.
    fn present(&self) {
        let picture = self.picture.borrow();
        let Some(picture) = picture.as_ref() else {
            return;
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: self.opacity.get(),
            // Use each pixel's own see-through-ness too.
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let position = self.position.get();
        // SAFETY: every pointer is to a valid value that lives during the
        // call, and the picture's device context is valid.
        let _ = unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&position),
                Some(&picture.size),
                Some(picture.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        };
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: the window is ours. Once it's destroyed, nothing uses the
        // handler, so it can be freed.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
            drop(Box::from_raw(self.handler));
        }
    }
}

/// Where Windows sends every overlay's messages. Each finds its handler
/// from the pointer stored with the window.
extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer is set right after the window is made, and cleared
    // before the handler is freed. Before that, it's zero.
    unsafe {
        let handler = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Handler;
        if let Some(handler) = handler.as_ref()
            && let Some(result) = handler(message, wparam, lparam)
        {
            return result;
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}
