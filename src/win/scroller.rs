//! Scrolling a page that is taller than its window, and the thin bar at
//! the window's right edge that shows how far down it is.
//!
//! Windows' own scroll bars would look old-fashioned here, and stay light
//! in Dark Mode, as the app has no "manifest" asking for the modern look.
//! So, like the Mac's overlay scroll bars, a thin rounded bar is drawn over
//! the page. The page scrolls with the mouse wheel, by dragging the bar,
//! and by itself to show whatever Tab moves to (see `settings_window.rs`).
//!
//! This file only works out numbers, in DIPs; it is tested below.

/// The narrowest the bar gets, so it can always be grabbed.
const SMALLEST_THUMB: f32 = 30.0;
/// The bar's width, and the gap between it and the window's edge.
pub const BAR_WIDTH: f32 = 5.0;
pub const BAR_GAP: f32 = 3.0;
/// How far from the right edge a click counts as on the bar's track.
pub const BAR_ZONE: f32 = 14.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroller {
    /// How tall the whole page is.
    content: f32,
    /// How much of it the window shows.
    view: f32,
    /// How far down the page the window's top edge is.
    offset: f32,
}

impl Scroller {
    /// Changes the page's and window's heights, keeping as near to the same
    /// place as they allow.
    pub fn set_sizes(&mut self, content: f32, view: f32) {
        self.content = content;
        self.view = view;
        self.offset = self.clamp(self.offset);
    }

    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// How much of the page the window shows.
    pub fn view(&self) -> f32 {
        self.view
    }

    /// Whether the page is taller than the window.
    pub fn can_scroll(&self) -> bool {
        self.content > self.view
    }

    /// Moves down by `by` (up if negative). Returns whether it moved.
    pub fn scroll_by(&mut self, by: f32) -> bool {
        self.scroll_to(self.offset + by)
    }

    /// Moves so the window's top edge is at `offset`. Returns whether it
    /// moved.
    pub fn scroll_to(&mut self, offset: f32) -> bool {
        let new = self.clamp(offset);
        let moved = new != self.offset;
        self.offset = new;
        moved
    }

    /// Moves as little as needed to show the part of the page from `top` to
    /// `bottom`. Returns whether it moved.
    pub fn scroll_to_show(&mut self, top: f32, bottom: f32) -> bool {
        if top < self.offset {
            self.scroll_to(top)
        } else if bottom > self.offset + self.view {
            // If it is taller than the window, its top is what shows.
            self.scroll_to((bottom - self.view).min(top))
        } else {
            false
        }
    }

    /// The bar's top and height, measured from the window's top, or `None`
    /// if the page fits.
    pub fn thumb(&self) -> Option<(f32, f32)> {
        if !self.can_scroll() {
            return None;
        }
        let height = (self.view * self.view / self.content)
            .max(SMALLEST_THUMB)
            .min(self.view);
        let room = self.view - height;
        let top = room * self.offset / (self.content - self.view);
        Some((top, height))
    }

    /// Where the page should be for the bar's top to be at `thumb_top`, for
    /// dragging it.
    pub fn offset_for_thumb(&self, thumb_top: f32) -> f32 {
        let Some((_, height)) = self.thumb() else {
            return 0.0;
        };
        let room = self.view - height;
        if room <= 0.0 {
            return 0.0;
        }
        self.clamp(thumb_top / room * (self.content - self.view))
    }

    fn clamp(&self, offset: f32) -> f32 {
        offset.clamp(0.0, (self.content - self.view).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(content: f32, view: f32) -> Scroller {
        let mut scroller = Scroller::default();
        scroller.set_sizes(content, view);
        scroller
    }

    #[test]
    fn a_page_that_fits_does_not_scroll() {
        let mut scroller = page(500.0, 600.0);
        assert!(!scroller.can_scroll());
        assert!(!scroller.scroll_by(50.0));
        assert_eq!(scroller.thumb(), None);
    }

    #[test]
    fn scrolling_stops_at_the_ends() {
        let mut scroller = page(1000.0, 400.0);
        assert!(!scroller.scroll_by(-10.0));
        assert!(scroller.scroll_by(5000.0));
        assert_eq!(scroller.offset(), 600.0);
    }

    #[test]
    fn shrinking_the_page_pulls_the_view_back() {
        let mut scroller = page(1000.0, 400.0);
        scroller.scroll_to(600.0);
        scroller.set_sizes(700.0, 400.0);
        assert_eq!(scroller.offset(), 300.0);
    }

    #[test]
    fn only_moves_as_far_as_needed_to_show_something() {
        let mut scroller = page(1000.0, 400.0);
        // Already in view.
        assert!(!scroller.scroll_to_show(100.0, 150.0));
        // Below: its bottom comes to the window's bottom.
        assert!(scroller.scroll_to_show(500.0, 550.0));
        assert_eq!(scroller.offset(), 150.0);
        // Above: its top comes to the window's top.
        assert!(scroller.scroll_to_show(20.0, 60.0));
        assert_eq!(scroller.offset(), 20.0);
    }

    #[test]
    fn the_bar_shows_how_much_is_in_view_and_where() {
        let mut scroller = page(800.0, 400.0);
        assert_eq!(scroller.thumb(), Some((0.0, 200.0)));
        scroller.scroll_to(400.0);
        assert_eq!(scroller.thumb(), Some((200.0, 200.0)));
        // Dragging it back to the middle goes halfway down the page.
        assert_eq!(scroller.offset_for_thumb(100.0), 200.0);
    }

    #[test]
    fn the_bar_never_gets_too_small_to_grab() {
        let scroller = page(100_000.0, 400.0);
        assert_eq!(scroller.thumb().map(|(_, height)| height), Some(SMALLEST_THUMB));
    }
}
