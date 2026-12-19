//! Sturdy+'s look, borrowed from Incline: its colours and fonts.
//!
//! Every window that draws in Incline's style takes its colours and fonts
//! from here, so they stay consistent. The colours switch by themselves
//! between macOS's Light and Dark Mode.
//!
//! The values come from Incline's `src/app/globals.css` and `layout.tsx`.

use std::cell::OnceCell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, Message};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor, NSFont,
    NSFontAttributeName, NSFontDescriptor, NSFontVariationAttribute,
    NSForegroundColorAttributeName, NSKernAttributeName,
};
use objc2_core_foundation::CFData;
use objc2_core_text::CTFontManagerCreateFontDescriptorFromData;
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSDictionary, NSNumber, NSString,
};

use crate::logic::timer::Phase;

// ----- Colours -----

/// Incline's colours. Each has a light and a dark version, as hex codes.
// Some colours are only used by the Settings window and speech bubble,
// which take on this style next.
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
    fn hex(self) -> (u32, u32) {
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

    /// The colour as AppKit uses it. It is worked out again each time it is
    /// drawn, so it always matches the current Light or Dark Mode.
    pub fn ns(self) -> Retained<NSColor> {
        self.with_alpha(1.0)
    }

    /// The colour, partly see-through. `alpha` 0.15 is a soft tint.
    pub fn with_alpha(self, alpha: f64) -> Retained<NSColor> {
        let (light, dark) = self.hex();
        let provider = RcBlock::new(move |appearance: NonNull<NSAppearance>| {
            // SAFETY: macOS passes a valid appearance that lives during the call.
            let appearance = unsafe { appearance.as_ref() };
            let hex = if is_dark(appearance) { dark } else { light };
            let colour = from_hex(hex, alpha);
            // macOS expects a colour it doesn't have to free, so this one is
            // handed to the current "autorelease pool", which frees it later.
            NonNull::new(Retained::autorelease_ptr(colour)).expect("a colour was just made")
        });
        // SAFETY: the block always returns a valid colour.
        unsafe { NSColor::colorWithName_dynamicProvider(None, &provider) }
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

/// Whether macOS is drawing in Dark Mode.
fn is_dark(appearance: &NSAppearance) -> bool {
    // SAFETY: these are constants provided by macOS.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    appearance
        .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]))
        .is_some_and(|best| &*best == dark)
}

fn from_hex(hex: u32, alpha: f64) -> Retained<NSColor> {
    let channel = |shift: u32| f64::from((hex >> shift) & 0xff) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(channel(16), channel(8), channel(0), alpha)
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

// ----- Fonts -----

/// Incline's three fonts. They are built into the app, so nothing needs
/// installing. Their licences (SIL Open Font License) are in assets/fonts.
#[allow(dead_code)] // Display is for the Settings window's headings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typeface {
    /// Bricolage Grotesque: chunky, for headings.
    Display,
    /// Inter: plain and clear, for ordinary text and buttons.
    Text,
    /// JetBrains Mono: every character equally wide, for the countdown and
    /// the pet's speech.
    Mono,
}

static DISPLAY: &[u8] = include_bytes!("../../assets/fonts/BricolageGrotesque.ttf");
static TEXT: &[u8] = include_bytes!("../../assets/fonts/Inter.ttf");
static MONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");

/// Font weights, as numbers like in CSS: 400 is regular, 700 is bold.
/// Any number from 100 to 900 works.
pub const REGULAR: f64 = 400.0;
pub const MEDIUM: f64 = 500.0;
pub const SEMIBOLD: f64 = 600.0;
pub const BOLD: f64 = 700.0;

/// A variation axis is named by four letters packed into a number, as the
/// font file stores it.
const fn axis(tag: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*tag)
}
const WEIGHT_AXIS: u32 = axis(b"wght");
/// "Optical size": fine-tunes letter shapes for the size they're shown at.
const OPTICAL_SIZE_AXIS: u32 = axis(b"opsz");

thread_local! {
    // Reading a font file takes a moment, so each is read once and kept.
    // (The app's windows all run on one thread, so this is shared by all.)
    static LOADED: [OnceCell<Option<Retained<NSFontDescriptor>>>; 3] =
        const { [OnceCell::new(), OnceCell::new(), OnceCell::new()] };
}

/// One of Incline's fonts at a size (in points) and weight. If the font
/// can't be loaded, which shouldn't happen, the system font is used.
pub fn font(face: Typeface, size: f64, weight: f64) -> Retained<NSFont> {
    let (index, bytes) = match face {
        Typeface::Display => (0, DISPLAY),
        Typeface::Text => (1, TEXT),
        Typeface::Mono => (2, MONO),
    };
    let base = LOADED.with(|loaded| loaded[index].get_or_init(|| load(bytes)).clone());
    base.and_then(|base| {
        // Each font file holds every weight; this picks the one wanted.
        let axes = NSDictionary::<NSNumber, AnyObject>::from_retained_objects(
            &[
                &*NSNumber::new_u32(WEIGHT_AXIS),
                &*NSNumber::new_u32(OPTICAL_SIZE_AXIS),
            ],
            &[
                NSNumber::new_f64(weight).into(),
                NSNumber::new_f64(size).into(),
            ],
        );
        // SAFETY: a constant provided by macOS, and a dictionary of numbers
        // as it expects.
        let attributes = unsafe {
            NSDictionary::<NSString, AnyObject>::from_retained_objects(
                &[NSFontVariationAttribute],
                &[axes.into()],
            )
        };
        // SAFETY: the attributes are of the kinds macOS expects.
        let descriptor = unsafe { base.fontDescriptorByAddingAttributes(&attributes) };
        NSFont::fontWithDescriptor_size(&descriptor, size)
    })
    .unwrap_or_else(|| {
        eprintln!("Couldn't load a built-in font, so using the system font.");
        NSFont::systemFontOfSize(size)
    })
}

/// Reads a font from the bytes of its file.
fn load(bytes: &[u8]) -> Option<Retained<NSFontDescriptor>> {
    let data = CFData::from_bytes(bytes);
    // SAFETY: the data is a whole font file.
    let descriptor = unsafe { CTFontManagerCreateFontDescriptorFromData(&data) }?;
    // SAFETY: Core Text's font descriptor and AppKit's NSFontDescriptor are
    // the same object underneath ("toll-free bridged").
    let descriptor: &NSFontDescriptor =
        unsafe { &*(&*descriptor as *const _ as *const NSFontDescriptor) };
    Some(descriptor.retain())
}

// ----- Styled text -----

/// Text in a font and colour. `kern` changes the space between letters, in
/// points: Incline spreads out small capitals and tightens big numbers.
pub fn styled(
    text: &str,
    font: &NSFont,
    colour: &NSColor,
    kern: f64,
) -> Retained<NSAttributedString> {
    // SAFETY: constants provided by macOS.
    let keys: [&NSAttributedStringKey; 3] = unsafe {
        [
            NSFontAttributeName,
            NSForegroundColorAttributeName,
            NSKernAttributeName,
        ]
    };
    let kern = NSNumber::new_f64(kern);
    let values: [&AnyObject; 3] = [font.as_ref(), colour.as_ref(), kern.as_ref()];
    let attributes = NSDictionary::from_slices(&keys, &values);
    // SAFETY: each value is the kind of object its key expects.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attributes),
        )
    }
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_words_are_readable_in_both_modes() {
        // A filled button writes its words in the Canvas colour.
        let (canvas_light, canvas_dark) = Colour::Canvas.hex();
        for button in [Colour::MossButton, Colour::CitrusButton] {
            let (light, dark) = button.hex();
            assert!(
                contrast(canvas_light, light) >= 4.5,
                "{button:?} in Light Mode"
            );
            assert!(
                contrast(canvas_dark, dark) >= 4.5,
                "{button:?} in Dark Mode"
            );
        }
    }

    #[test]
    fn contrast_matches_known_values() {
        assert!((contrast(0x000000, 0xffffff) - 21.0).abs() < 0.01);
        assert!((contrast(0x777777, 0x777777) - 1.0).abs() < 0.01);
    }
}
