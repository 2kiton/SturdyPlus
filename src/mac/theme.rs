//! Sturdy+'s look, borrowed from Incline: its colours and fonts.
//!
//! Every window that draws in Incline's style takes its colours and fonts
//! from here, so they stay consistent. The colours switch by themselves
//! between macOS's Light and Dark Mode.
//!
//! The colour values are in `logic/palette.rs`, shared with Windows. The
//! fonts come from Incline's `layout.tsx`.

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

// ----- Colours -----

// The colour table itself is shared with Windows, in `logic/palette.rs`.
pub use crate::logic::palette::{Colour, phase_button_colour, phase_colour};

/// Turns one of the shared colours into one AppKit can draw with.
///
/// Files that call `.ns()` or `.with_alpha()` need `use ... theme::NsColour`.
pub trait NsColour: Sized {
    /// The colour as AppKit uses it. It is worked out again each time it is
    /// drawn, so it always matches the current Light or Dark Mode.
    fn ns(self) -> Retained<NSColor> {
        self.with_alpha(1.0)
    }

    /// The colour, partly see-through. `alpha` 0.15 is a soft tint.
    fn with_alpha(self, alpha: f64) -> Retained<NSColor>;
}

impl NsColour for Colour {
    fn with_alpha(self, alpha: f64) -> Retained<NSColor> {
        let provider = RcBlock::new(move |appearance: NonNull<NSAppearance>| {
            // SAFETY: macOS passes a valid appearance that lives during the call.
            let appearance = unsafe { appearance.as_ref() };
            let colour = from_hex(self.pick(is_dark(appearance)), alpha);
            // macOS expects a colour it doesn't have to free, so this one is
            // handed to the current "autorelease pool", which frees it later.
            NonNull::new(Retained::autorelease_ptr(colour)).expect("a colour was just made")
        });
        // SAFETY: the block always returns a valid colour.
        unsafe { NSColor::colorWithName_dynamicProvider(None, &provider) }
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
