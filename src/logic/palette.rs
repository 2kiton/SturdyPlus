//! Sturdy+'s colours, borrowed from Incline: each has a light and a dark
//! version, as hex codes.
//!
//! Only the values live here, so the Mac and Windows versions share them.
//! `mac/theme.rs` and `win/theme.rs` turn them into colours each system can
//! draw with, and pick the light or dark version.
//!
//! The values come from Incline's `src/app/globals.css`.

use crate::logic::timer::Phase;

/// Incline's colours.
// Not every colour is used on every system yet.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    /// The window background: warm cream, or green-tinted charcoal.
    Canvas,
    /// Cards on top of the background.
    Surface,
    /// Tracks, chips and quiet fills.
    Surface2,
    /// Borders.
    Line,
    /// Dividers inside a card.
    LineSoft,
    /// Main text.
    Ink,
    /// Secondary text.
    Muted,
    /// The quietest text, such as small labels.
    Faint,
    /// The main accent: sage green, used for focus.
    Moss,
    /// A darker moss, for pressed buttons.
    MossDeep,
    /// Warm gold, used for breaks.
    Citrus,
    /// Moss and Citrus as a filled button's background. In Light Mode they
    /// are deeper than the plain colours, so the button's light words stand
    /// out clearly (at least 4.5 to 1, the usual rule for readable text).
    MossButton,
    CitrusButton,
    /// Terracotta, for warnings and removing things.
    Clay,
    /// The pet's drops of sweat, and the highlight on them. They float over
    /// other apps, so they are strong enough to see on white and on black.
    Sweat,
    SweatShine,
}

impl Colour {
    /// (light, dark) as 0xRRGGBB.
    pub fn hex(self) -> (u32, u32) {
        match self {
            Self::Canvas => (0xfaf6ef, 0x101412),
            Self::Surface => (0xffffff, 0x18201c),
            Self::Surface2 => (0xf1eadd, 0x222b26),
            Self::Line => (0xe5dcca, 0x303b34),
            Self::LineSoft => (0xeee6d7, 0x28332d),
            Self::Ink => (0x2e2a24, 0xedf3ee),
            Self::Muted => (0x7c7268, 0xa4b3a9),
            Self::Faint => (0xa89c8c, 0x728178),
            Self::Moss => (0x4f9e74, 0x72cf8c),
            Self::MossDeep => (0x2e6b4c, 0x3f8856),
            Self::Citrus => (0xcf9a34, 0xc4da84),
            Self::MossButton => (0x2e6b4c, 0x72cf8c),
            Self::CitrusButton => (0x8f6214, 0xc4da84),
            Self::Clay => (0xcf6a50, 0xf08d73),
            Self::Sweat => (0x3d9be0, 0x3d9be0),
            Self::SweatShine => (0xbfe4fb, 0xbfe4fb),
        }
    }

    /// The light or dark version.
    pub fn pick(self, dark: bool) -> u32 {
        let (light, dark_hex) = self.hex();
        if dark { dark_hex } else { light }
    }
}

/// The colour that goes with a timer phase: moss for focus, citrus for
/// breaks.
pub fn phase_colour(phase: Phase) -> Colour {
    match phase {
        Phase::Focus => Colour::Moss,
        Phase::ShortBreak | Phase::LongBreak => Colour::Citrus,
    }
}

/// The background for the main button in a timer phase: a readable
/// version of `phase_colour`.
pub fn phase_button_colour(phase: Phase) -> Colour {
    match phase {
        Phase::Focus => Colour::MossButton,
        Phase::ShortBreak | Phase::LongBreak => Colour::CitrusButton,
    }
}

/// How easy one colour is to read on another, from 1 (not at all) to 21
/// (black on white). The usual rule for text is at least 4.5.
#[cfg(test)]
fn contrast(a: u32, b: u32) -> f64 {
    let luminance = |hex: u32| {
        let channel = |shift: u32| {
            let c = f64::from((hex >> shift) & 0xff) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    };
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_words_are_readable_in_both_modes() {
        // A filled button writes its words in the Canvas colour.
        for dark in [false, true] {
            let canvas = Colour::Canvas.pick(dark);
            for button in [Colour::MossButton, Colour::CitrusButton] {
                assert!(
                    contrast(canvas, button.pick(dark)) >= 4.5,
                    "{button:?}, dark: {dark}"
                );
            }
        }
    }

    #[test]
    fn contrast_matches_known_values() {
        assert!((contrast(0x000000, 0xffffff) - 21.0).abs() < 0.01);
        assert!((contrast(0x777777, 0x777777) - 1.0).abs() < 0.01);
    }

    #[test]
    fn pick_chooses_the_right_version() {
        assert_eq!(Colour::Canvas.pick(false), 0xfaf6ef);
        assert_eq!(Colour::Canvas.pick(true), 0x101412);
    }
}
