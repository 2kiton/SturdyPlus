//! The pet's picture: the built-in default, or one the user chose.
//!
//! This file loads pictures, checks and copies new ones into the app's
//! folder (following the rules in `logic/pet_files.rs`, shared with
//! Windows), and draws them. `pet_panel.rs` uses it to draw the pet, and
//! `settings_window.rs` for the preview and the Choose button.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions, NSBitmapImageRep, NSBitmapImageRepPropertyKey,
    NSCompositingOperation, NSGraphicsContext, NSImage, NSImageCurrentFrame,
    NSImageCurrentFrameDuration, NSImageFrameCount, NSImageInterpolation,
};
use objc2_foundation::{NSAffineTransform, NSData, NSNumber, NSPoint, NSRect, NSSize};

use crate::logic::pet::Facing;
use crate::logic::pet_files::{self, PIXEL_ART_SIZE};
pub use crate::logic::pet_files::{FILE_TYPES, ImportError};
use crate::logic::settings::Settings;
use crate::mac::files;

/// GIF frames shorter than this are shown for `DEFAULT_FRAME_TIME` instead,
/// as web browsers do. Some GIFs say 0 seconds and expect this.
const SHORTEST_FRAME_TIME: f64 = 0.02;
const DEFAULT_FRAME_TIME: f64 = 0.1;

/// The default pet. The picture is stored inside the app itself.
static DEFAULT_PET: &[u8] = include_bytes!("../../assets/pet.png");

/// A picture ready to draw.
pub struct PetPicture {
    image: Retained<NSImage>,
    /// For animated GIFs: the picture data, which holds every frame, and how
    /// many seconds each frame is shown. `None` for a still picture.
    animation: Option<(Retained<NSBitmapImageRep>, Vec<f64>)>,
    /// Which animation frame is showing.
    frame: Cell<usize>,
    pixel_art: bool,
    /// Which way the picture faces.
    pub faces: Facing,
}

/// The built-in pet, which faces left.
impl Default for PetPicture {
    fn default() -> Self {
        Self::from_bytes(DEFAULT_PET, Facing::Left).expect("the default pet is a valid PNG")
    }
}

impl PetPicture {
    /// The picture the settings ask for. If it can't be loaded, for example
    /// because the file was deleted, this says why and uses the default pet.
    pub fn load(settings: &Settings) -> Self {
        let Some(name) = &settings.pet_picture else {
            return Self::default();
        };
        let picture = files::data_folder()
            .and_then(|folder| pet_files::stored_picture(&folder, name))
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| Self::from_bytes(&bytes, settings.pet_faces));
        picture.unwrap_or_else(|| {
            eprintln!("Couldn't load the pet picture {name:?}, so using the default pet.");
            Self::default()
        })
    }

    /// Reads a picture from the contents of its file. `None` if macOS can't
    /// make sense of it.
    fn from_bytes(bytes: &[u8], faces: Facing) -> Option<Self> {
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))?;
        let size = image.size();
        if !(size.width > 0.0 && size.height > 0.0) {
            return None;
        }
        let parts = image.representations();
        let largest_side = parts
            .iter()
            .map(|part| part.pixelsWide().max(part.pixelsHigh()))
            .max()?;
        let animation = parts
            .firstObject()
            .and_then(|part| part.downcast::<NSBitmapImageRep>().ok())
            .and_then(animation_of);
        Some(Self {
            image,
            animation,
            frame: Cell::new(0),
            pixel_art: largest_side <= PIXEL_ART_SIZE as isize,
            faces,
        })
    }

    // ----- Animation -----

    /// How often an animated picture should be checked for its next frame,
    /// in seconds. `None` for a still picture, which never needs it.
    pub fn frame_interval(&self) -> Option<f64> {
        let (_, times) = self.animation.as_ref()?;
        Some(times.iter().copied().fold(f64::MAX, f64::min))
    }

    /// Switches to the frame due `seconds` after the animation started.
    /// Returns true if that is a different frame, which then needs drawing.
    pub fn show_frame_at(&self, seconds: f64) -> bool {
        let Some((data, times)) = &self.animation else {
            return false;
        };
        let frame = frame_at(times, seconds);
        if self.frame.replace(frame) == frame {
            return false;
        }
        set_frame(data, frame);
        true
    }

    // ----- Drawing -----

    /// Draws the picture as large as fits inside `area` without stretching
    /// it, centred and standing on the bottom edge. `mirrored` flips it to
    /// face the other way.
    pub fn draw(&self, area: NSRect, mirrored: bool) {
        let Some(context) = NSGraphicsContext::currentContext() else {
            return;
        };
        // The flip below must not affect anything drawn later.
        context.saveGraphicsState();
        context.setImageInterpolation(if self.pixel_art {
            NSImageInterpolation::None // Sharp pixels.
        } else {
            NSImageInterpolation::High // Smooth.
        });

        let size = self.image.size();
        let scale = (area.size.width / size.width).min(area.size.height / size.height);
        let (width, height) = (size.width * scale, size.height * scale);
        let middle = area.origin.x + area.size.width / 2.0;
        let rect = NSRect::new(
            NSPoint::new(middle - width / 2.0, area.origin.y),
            NSSize::new(width, height),
        );

        if mirrored {
            // Stretching by -1 mirrors around 0, so shift back by twice the
            // middle to mirror around the middle instead.
            let mirror = NSAffineTransform::transform();
            mirror.translateXBy_yBy(2.0 * middle, 0.0);
            mirror.scaleXBy_yBy(-1.0, 1.0);
            mirror.concat();
        }
        match &self.animation {
            // Drawn from the picture data directly, as NSImage may keep
            // showing the frame it drew first.
            // SAFETY: valid rectangles, and no extra drawing hints.
            Some((data, _)) => unsafe {
                data.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    rect,
                    NSRect::ZERO, // Zero means the whole picture.
                    NSCompositingOperation::SourceOver,
                    1.0,
                    true,
                    None,
                );
            },
            None => self.image.drawInRect_fromRect_operation_fraction(
                rect,
                NSRect::ZERO,
                NSCompositingOperation::SourceOver,
                1.0,
            ),
        }
        context.restoreGraphicsState();
    }
}

// ----- Choosing a new picture -----

/// Copies a picture into the app's folder after checking macOS can show
/// it (see `pet_files::import`). Returns the copy's name, for the settings.
pub fn import(source: &Path) -> Result<String, ImportError> {
    let folder = files::data_folder().ok_or_else(|| {
        ImportError::CantSave(io::Error::new(io::ErrorKind::NotFound, "no home folder"))
    })?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    pet_files::import(source, &folder, time, |bytes| {
        PetPicture::from_bytes(bytes, Facing::Left).is_some()
    })
}

/// Deletes the copied pictures that are no longer used, apart from `keep`.
pub fn remove_unused(keep: Option<&str>) {
    if let Some(folder) = files::data_folder() {
        pet_files::remove_unused(&folder, keep);
    }
}

// ----- Animated GIFs -----

/// Reads the frames of an animated GIF. `None` if it has fewer than two.
fn animation_of(
    data: Retained<NSBitmapImageRep>,
) -> Option<(Retained<NSBitmapImageRep>, Vec<f64>)> {
    // SAFETY: these are constants provided by macOS.
    let (count_key, time_key) = unsafe { (NSImageFrameCount, NSImageCurrentFrameDuration) };
    let count = number(&data, count_key)? as usize;
    if count < 2 {
        return None;
    }
    let times = (0..count)
        .map(|frame| {
            set_frame(&data, frame);
            match number(&data, time_key) {
                Some(time) if time >= SHORTEST_FRAME_TIME => time,
                _ => DEFAULT_FRAME_TIME,
            }
        })
        .collect();
    set_frame(&data, 0);
    Some((data, times))
}

/// Reads a number about the picture, such as how many frames it has.
fn number(data: &NSBitmapImageRep, key: &NSBitmapImageRepPropertyKey) -> Option<f64> {
    let value = data.valueForProperty(key)?;
    Some(value.downcast::<NSNumber>().ok()?.as_f64())
}

/// Chooses which frame of an animated GIF is drawn.
fn set_frame(data: &NSBitmapImageRep, frame: usize) {
    // SAFETY: macOS expects a number for this setting, and gets one.
    unsafe {
        data.setProperty_withValue(NSImageCurrentFrame, Some(&NSNumber::new_usize(frame)));
    }
}

/// Which frame is due `seconds` after an animation started, given how long
/// each frame is shown. The animation repeats forever.
fn frame_at(times: &[f64], seconds: f64) -> usize {
    let total: f64 = times.iter().sum();
    // Also catches "not a number", from a damaged file.
    if total.is_nan() || total <= 0.0 {
        return 0;
    }
    let mut left = seconds.rem_euclid(total);
    for (frame, time) in times.iter().enumerate() {
        if left < *time {
            return frame;
        }
        left -= time;
    }
    times.len() - 1 // Only reached through rounding errors.
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_their_own_lengths_and_repeat() {
        let times = [0.1, 0.5, 0.2];
        assert_eq!(frame_at(&times, 0.0), 0);
        assert_eq!(frame_at(&times, 0.09), 0);
        assert_eq!(frame_at(&times, 0.1), 1);
        assert_eq!(frame_at(&times, 0.59), 1);
        assert_eq!(frame_at(&times, 0.65), 2);
        // 0.8 seconds in total, so it starts again.
        assert_eq!(frame_at(&times, 0.85), 0);
        assert_eq!(frame_at(&times, 80.15), 1);
    }

    #[test]
    fn frames_never_go_out_of_range() {
        assert_eq!(frame_at(&[], 3.0), 0);
        assert_eq!(frame_at(&[0.0, 0.0], 3.0), 0);
        for step in 0..1000 {
            assert!(frame_at(&[0.07, 0.03], f64::from(step) * 0.013) < 2);
        }
    }

    #[test]
    fn the_default_pet_is_a_smooth_still_picture_facing_left() {
        let pet = PetPicture::default();
        assert!(!pet.pixel_art);
        assert!(pet.frame_interval().is_none());
        assert_eq!(pet.faces, Facing::Left);
    }

    #[test]
    fn files_that_are_not_pictures_are_refused() {
        assert!(PetPicture::from_bytes(b"not a picture", Facing::Left).is_none());
        assert!(matches!(
            import(Path::new("notes.txt")),
            Err(ImportError::NotAPicture)
        ));
    }
}
