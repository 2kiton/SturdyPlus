//! Building blocks for a window that looks like a page, as on the Mac
//! (`mac/page.rs` and `mac/cards.rs`): a cream background with a big
//! heading, small capitalised section titles, and white rounded cards
//! holding rows, with thin lines between them.
//!
//! These only draw. `settings_window.rs` works out where everything goes.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::win::draw::{self, Align, Canvas, Font, Typeface};
use crate::win::theme::{self, Colour};

// Sizes are in DIPs, matching the Mac's points.

/// Space between the page's contents and the edges of the window.
pub const PAGE_PADDING: f32 = 24.0;
/// Space between a row's words and the card's left and right edges, which
/// the lines between rows also keep clear of.
pub const CARD_INSET: f32 = 16.0;
/// How round the cards' corners are.
const CORNER_RADIUS: f32 = 16.0;

/// The big heading at the top of the page.
pub const TITLE_FONT: Font = Font {
    face: Typeface::Display,
    size: 26.0,
    weight: draw::BOLD,
    spacing: 0.0,
};
/// The line under the heading.
pub const SUBTITLE_FONT: Font = Font {
    face: Typeface::Text,
    size: 13.0,
    weight: draw::REGULAR,
    spacing: 0.0,
};
/// A section's title above its card: small capitals, spread out by 0.14 of
/// their size, as Incline does.
pub const HEADING_FONT: Font = Font {
    face: Typeface::Text,
    size: 11.0,
    weight: draw::SEMIBOLD,
    spacing: 0.14 * 11.0,
};
/// A row's title, inside a card.
pub const ROW_TITLE_FONT: Font = Font {
    face: Typeface::Text,
    size: 13.0,
    weight: draw::SEMIBOLD,
    spacing: 0.0,
};
/// Small grey text, such as the note under a row's title.
pub const NOTE_FONT: Font = Font {
    face: Typeface::Text,
    size: 11.5,
    weight: draw::REGULAR,
    spacing: 0.0,
};

/// A card: where it goes, and where the lines between its rows go (as
/// distances from the top of the page).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub area: D2D_RECT_F,
    pub dividers: Vec<f32>,
}

/// Draws a white rounded card with a thin border, and the lines between its
/// rows.
pub fn draw_card(canvas: &Canvas, card: &Card, dark: bool) {
    canvas.rounded_rect(
        card.area,
        CORNER_RADIUS,
        theme::d2d(Colour::Surface, dark, 1.0),
    );
    // Moved in by half a DIP so the border isn't cut off.
    canvas.rounded_outline(
        draw::inset(card.area, 0.5),
        CORNER_RADIUS - 0.5,
        theme::d2d(Colour::Line, dark, 1.0),
        1.0,
    );
    let line = theme::d2d(Colour::LineSoft, dark, 1.0);
    for &y in &card.dividers {
        canvas.rect(
            draw::rect(
                card.area.left + CARD_INSET,
                y - 0.5,
                card.area.right - card.area.left - 2.0 * CARD_INSET,
                1.0,
            ),
            line,
        );
    }
}

/// A section's title, such as "TIMER", with its top left at `(x, y)`.
pub fn draw_heading(canvas: &Canvas, text: &str, x: f32, y: f32, height: f32, dark: bool) {
    canvas.text(
        &text.to_uppercase(),
        HEADING_FONT,
        theme::d2d(Colour::Muted, dark, 1.0),
        draw::rect(x, y, canvas.width - x, height),
        Align::Left,
    );
}
