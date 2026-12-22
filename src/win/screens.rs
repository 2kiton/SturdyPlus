//! Finds which display something is on, and converts between Windows'
//! screen pixels and the points the shared pet rules use.
//!
//! The Windows twin of `mac/screens.rs`. Two differences matter:
//! - Windows counts y DOWN from the top of the main display, while
//!   `logic/pet.rs` counts it UP, as macOS does. Points are simply y
//!   turned the other way.
//! - Windows works in real pixels, and each display can have its own scale
//!   (100%, 150% and so on). Points are pixels divided by the scale of the
//!   display the pet is on, so the pet is 96 points on every display, as on
//!   a Mac.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

use crate::logic::pet::{Area, Point};

/// One display: the part of it apps may use, and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// In pixels, without the taskbar.
    work: RECT,
    /// Dots per inch: 96 at 100%, 144 at 150%, and so on.
    pub dpi: u32,
}

impl Screen {
    /// The display that contains this pixel, or the nearest one.
    pub fn at(x: i32, y: i32) -> Self {
        // SAFETY: a plain call.
        let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        Self::of(monitor)
    }

    /// The main display, where the taskbar's clock is.
    pub fn main() -> Self {
        // SAFETY: a plain call. (0, 0) is always on the main display.
        let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        Self::of(monitor)
    }

    fn of(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Self {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut dpi_y) = (96, 96);
        // SAFETY: valid places for Windows to write the answers. If a call
        // fails, as while a display is being unplugged, the defaults stay.
        unsafe {
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        }
        Self {
            work: info.rcWork,
            dpi: dpi.max(48),
        }
    }

    /// How many pixels make one point.
    pub fn scale(self) -> f64 {
        f64::from(self.dpi) / 96.0
    }

    /// The display's usable part, in points.
    pub fn area(self) -> Area {
        self.area_in(self)
    }

    /// The display's usable part, in the points of display `units`. A chase
    /// to another display is worked out in the points of the one the pet is
    /// on, so both ends of it are measured alike.
    pub fn area_in(self, units: Screen) -> Area {
        let s = units.scale();
        let work = self.work;
        Area {
            x: f64::from(work.left) / s,
            // The bottom edge, as y counts up in points.
            y: -f64::from(work.bottom) / s,
            width: f64::from(work.right - work.left) / s,
            height: f64::from(work.bottom - work.top) / s,
        }
    }

    /// The bottom-right pixel of the usable part: just above the clock and
    /// the tray icons, on the main display. (The edges of a `RECT` are just
    /// outside it, so 1 is taken off.)
    pub fn bottom_right(self) -> POINT {
        POINT {
            x: self.work.right - 1,
            y: self.work.bottom - 1,
        }
    }

    /// A point on this display, in pixels.
    pub fn to_pixels(self, point: Point) -> POINT {
        let s = self.scale();
        POINT {
            x: (point.x * s).round() as i32,
            y: (-point.y * s).round() as i32,
        }
    }

    /// A pixel on this display, in points.
    pub fn to_points(self, pixel: POINT) -> Point {
        let s = self.scale();
        Point {
            x: f64::from(pixel.x) / s,
            y: -f64::from(pixel.y) / s,
        }
    }

    /// A length in points, in whole pixels.
    pub fn pixels(self, points: f64) -> i32 {
        (points * self.scale()).round() as i32
    }
}

// Tests: run with `cargo test` on Windows. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    /// A 1920 × 1080 display at 150%, with a 72-pixel taskbar at the bottom.
    const SCREEN: Screen = Screen {
        work: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1008,
        },
        dpi: 144,
    };

    #[test]
    fn the_area_is_in_points_with_y_going_up() {
        let area = SCREEN.area();
        assert_eq!((area.x, area.y), (0.0, -672.0));
        assert_eq!((area.width, area.height), (1280.0, 672.0));
    }

    #[test]
    fn another_display_can_be_measured_in_this_ones_points() {
        // A 100% display to the right of the 150% one.
        let right = Screen {
            work: RECT {
                left: 1920,
                top: 0,
                right: 3840,
                bottom: 1040,
            },
            dpi: 96,
        };
        let area = right.area_in(SCREEN);
        assert_eq!((area.x, area.width), (1280.0, 1280.0));
        // Its corner converts back to the same pixel by this display's rule.
        let corner = SCREEN.to_pixels(Point {
            x: area.x,
            y: area.y + area.height,
        });
        assert_eq!(corner, POINT { x: 1920, y: 0 });
    }

    #[test]
    fn converting_there_and_back_gives_the_same_pixel() {
        for pixel in [
            POINT { x: 0, y: 0 },
            POINT { x: 300, y: 900 },
            POINT { x: -15, y: 6 },
        ] {
            assert_eq!(SCREEN.to_pixels(SCREEN.to_points(pixel)), pixel);
        }
    }

    #[test]
    fn the_top_of_the_area_is_the_top_of_the_display() {
        let area = SCREEN.area();
        let top_left = Point {
            x: area.x,
            y: area.y + area.height,
        };
        assert_eq!(SCREEN.to_pixels(top_left), POINT { x: 0, y: 0 });
    }
}
