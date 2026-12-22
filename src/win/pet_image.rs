//! The pet's picture on Windows: the built-in default, or one the user
//! chose, decoded with WIC ("Windows Imaging Component", Windows' own reader
//! for PNG, JPEG, GIF, WebP and more). The Windows twin of
//! `mac/pet_image.rs`.
//!
//! Chosen pictures are checked and copied into the app's folder following
//! the rules in `logic/pet_files.rs`, shared with the Mac. `pet_window.rs`
//! draws the pet with this, and `settings_window.rs` the preview. Animated
//! GIFs play, with `gif.rs` putting their frames together.

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode,
    IWICBitmapSource, IWICImagingFactory, IWICMetadataQueryReader, WICBitmapCacheOnLoad,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICBitmapTransformFlipHorizontal, WICBitmapTransformFlipVertical, WICBitmapTransformOptions,
    WICBitmapTransformRotate0, WICBitmapTransformRotate90, WICBitmapTransformRotate180,
    WICBitmapTransformRotate270, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::{VT_UI1, VT_UI2, VT_UI4};
use windows::core::{Interface, PCWSTR, Result, w};

use crate::logic::animation;
use crate::logic::pet::Facing;
use crate::logic::pet_files::{self, PIXEL_ART_SIZE};
pub use crate::logic::pet_files::ImportError;
use crate::logic::settings::Settings;
use crate::win::draw::{Canvas, rect};
use crate::win::files;
use crate::win::gif::Gif;

/// The default pet. The picture is stored inside the app itself.
static DEFAULT_PET: &[u8] = include_bytes!("../../assets/pet.png");

/// Bigger pictures are shrunk to this many pixels across (or high) when
/// loaded. The pet is 96 points, so even at three times normal size this is
/// plenty, and a large photo doesn't take up hundreds of megabytes.
const LARGEST_SIDE: u32 = 512;

/// A picture ready to draw.
pub struct PetPicture {
    /// The pixels to draw (for an animated GIF, the frame showing), kept in
    /// memory in the form Direct2D draws fastest.
    pixels: RefCell<IWICBitmapSource>,
    /// For animated GIFs: the frames, put together as they are due. `None`
    /// for a still picture, or if a frame turned out to be damaged.
    animation: RefCell<Option<Gif>>,
    /// The size `pixels` are kept at.
    width: u32,
    height: u32,
    /// Small pictures are enlarged with sharp square pixels, not smoothly.
    pixel_art: bool,
    /// Which way the picture faces.
    pub faces: Facing,
}

impl PetPicture {
    /// The built-in pet, which faces left.
    pub fn default_pet() -> Result<Self> {
        Self::from_bytes(DEFAULT_PET, Facing::Left, true)
    }

    /// The picture the settings ask for, ready to play if it is animated. If
    /// it can't be loaded, for example because the file was deleted, this
    /// says why and uses the default pet. `None` only if even that fails.
    pub fn load(settings: &Settings) -> Option<Self> {
        Self::load_with(settings, true)
    }

    /// Like `load`, but an animated picture only shows its first frame, and
    /// takes no memory for the rest. For the Settings preview, which stays
    /// still, as on the Mac.
    pub fn load_still(settings: &Settings) -> Option<Self> {
        Self::load_with(settings, false)
    }

    fn load_with(settings: &Settings, animated: bool) -> Option<Self> {
        if let Some(name) = &settings.pet_picture {
            let picture = files::data_folder()
                .and_then(|folder| pet_files::stored_picture(&folder, name))
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| Self::from_bytes(&bytes, settings.pet_faces, animated).ok());
            if picture.is_some() {
                return picture;
            }
            eprintln!("Couldn't load the pet picture {name:?}, so using the default pet.");
        }
        Self::default_pet()
            .inspect_err(|error| eprintln!("Could not load the pet's picture: {error}"))
            .ok()
    }

    /// Decodes a picture file's contents. Needs COM, which `app.rs` starts.
    /// If `animated` is false, an animated GIF is read as a still picture.
    fn from_bytes(bytes: &[u8], faces: Facing, animated: bool) -> Result<Self> {
        // SAFETY: plain calls on valid objects. Every pixel is copied out
        // (by `kept`) before this returns, and `Gif` keeps its own copy of
        // the file, so nothing reads `bytes` after they are gone.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;

            // An animated GIF. If anything about it is damaged, it is shown
            // as a still picture below instead.
            if let (true, Ok(Some(gif))) = (animated, Gif::open(&factory, bytes)) {
                let (width, height) = shrunk_to_fit(gif.width, gif.height);
                let pixels = kept(&factory, &gif.picture()?, width, height)?;
                return Ok(Self {
                    pixels: RefCell::new(pixels),
                    width,
                    height,
                    pixel_art: gif.width.max(gif.height) <= PIXEL_ART_SIZE,
                    animation: RefCell::new(Some(gif)),
                    faces,
                });
            }

            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder =
                factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
            let frame = decoder.GetFrame(0)?;
            // Phone photos are often stored on their side, with a note saying
            // which way up they go. WIC doesn't turn them by itself (the Mac
            // does), so turn them here.
            let mut upright: IWICBitmapSource = frame.cast()?;
            let turn = turn_for_orientation(orientation(&frame));
            if turn != WICBitmapTransformRotate0 {
                let rotator = factory.CreateBitmapFlipRotator()?;
                rotator.Initialize(&upright, turn)?;
                upright = rotator.cast()?;
            }
            // Converted to 32-bit colour with "premultiplied" see-through-ness,
            // which is what Direct2D expects.
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                &upright,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut full_width, mut full_height) = (0, 0);
            converter.GetSize(&mut full_width, &mut full_height)?;
            if full_width == 0 || full_height == 0 {
                return Err(windows::core::Error::empty());
            }
            let (width, height) = shrunk_to_fit(full_width, full_height);
            Ok(Self {
                pixels: RefCell::new(kept(&factory, &converter.cast()?, width, height)?),
                width,
                height,
                pixel_art: full_width.max(full_height) <= PIXEL_ART_SIZE,
                animation: RefCell::new(None),
                faces,
            })
        }
    }

    // ----- Animation -----

    /// How often an animated picture should be checked for its next frame,
    /// in seconds. `None` for a still picture, which never needs it.
    pub fn frame_interval(&self) -> Option<f64> {
        let animation = self.animation.borrow();
        Some(animation::check_interval(&animation.as_ref()?.times))
    }

    /// Switches to the frame due `seconds` after the animation started.
    /// Returns true if that is a different frame, which then needs drawing.
    pub fn show_frame_at(&self, seconds: f64) -> bool {
        let mut animation = self.animation.borrow_mut();
        let Some(gif) = animation.as_mut() else {
            return false;
        };
        let frame = animation::frame_at(&gif.times, seconds);
        if frame == gif.shown() {
            return false;
        }
        let picture = gif
            .show(frame)
            .and_then(|()| gif.picture())
            // SAFETY: plain calls on valid objects.
            .and_then(|picture| unsafe { kept(gif.factory(), &picture, self.width, self.height) });
        match picture {
            Ok(picture) => {
                self.pixels.replace(picture);
                true
            }
            Err(error) => {
                // A damaged frame. Stop on the last one that worked, rather
                // than trying again and again.
                eprintln!("Stopped the pet's animation, as a frame couldn't be read: {error}");
                *animation = None;
                false
            }
        }
    }

    // ----- Drawing -----

    /// Draws the picture as large as fits inside `area` without stretching
    /// it, centred and standing on the bottom edge, as on the Mac.
    /// `mirrored` flips it to face the other way.
    pub fn draw(&self, canvas: &Canvas, area: D2D_RECT_F, mirrored: bool) {
        let (area_width, area_height) = (area.right - area.left, area.bottom - area.top);
        let (w, h) = (self.width as f32, self.height as f32);
        let scale = (area_width / w).min(area_height / h);
        let (width, height) = (w * scale, h * scale);
        let fitted = rect(
            area.left + (area_width - width) / 2.0,
            area.bottom - height,
            width,
            height,
        );
        canvas.picture(&self.pixels.borrow(), fitted, mirrored, self.pixel_art);
    }
}

/// A copy of `source`'s pixels, at `width` by `height` (shrinking it if it is
/// bigger), to keep and draw from.
///
/// # Safety
/// `source` must be a valid picture.
unsafe fn kept(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    width: u32,
    height: u32,
) -> Result<IWICBitmapSource> {
    // SAFETY: plain calls on valid objects.
    unsafe {
        let (mut full_width, mut full_height) = (0, 0);
        source.GetSize(&mut full_width, &mut full_height)?;
        let mut source = source.clone();
        if (width, height) != (full_width, full_height) {
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&source, width, height, WICBitmapInterpolationModeFant)?;
            source = scaler.cast()?;
        }
        factory.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?.cast()
    }
}

/// A number from a picture's details (its "metadata"), such as how long a
/// GIF frame is shown. `name` is what WIC calls it. `None` if the picture
/// doesn't say, or it isn't a whole number.
pub fn detail_number(reader: &IWICMetadataQueryReader, name: PCWSTR) -> Option<u32> {
    // SAFETY: plain calls on a valid reader. `value` is cleared before it
    // goes, as Windows asks, in case it holds something other than a number.
    unsafe {
        let mut value = PROPVARIANT::default();
        let mut found = None;
        if reader.GetMetadataByName(name, &mut value).is_ok() {
            let value = &value.Anonymous.Anonymous;
            found = match value.vt {
                VT_UI1 => Some(u32::from(value.Anonymous.bVal)),
                VT_UI2 => Some(u32::from(value.Anonymous.uiVal)),
                VT_UI4 => Some(value.Anonymous.ulVal),
                _ => None,
            };
        }
        let _ = PropVariantClear(&mut value);
        found
    }
}

/// The photo's "orientation" note (from EXIF, the details cameras add to
/// JPEGs), or 1, meaning "already upright", if it has none.
fn orientation(frame: &IWICBitmapFrameDecode) -> u32 {
    // SAFETY: a plain call on a valid frame.
    let reader = unsafe { frame.GetMetadataQueryReader() };
    reader
        .ok()
        .and_then(|reader| detail_number(&reader, w!("System.Photo.Orientation")))
        .unwrap_or(1)
}

/// How to turn a picture with EXIF orientation `orientation` upright. WIC
/// flips first, then turns clockwise (checked by `photos_are_turned_upright`).
fn turn_for_orientation(orientation: u32) -> WICBitmapTransformOptions {
    let both = |a: WICBitmapTransformOptions, b: WICBitmapTransformOptions| {
        WICBitmapTransformOptions(a.0 | b.0)
    };
    match orientation {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => both(WICBitmapTransformRotate270, WICBitmapTransformFlipHorizontal),
        6 => WICBitmapTransformRotate90,
        7 => both(WICBitmapTransformRotate90, WICBitmapTransformFlipHorizontal),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0, // 1 (upright), or a value that makes no sense.
    }
}

/// The size a picture is kept at: as it is, or shrunk so neither side is
/// over `LARGEST_SIDE`, keeping its shape.
fn shrunk_to_fit(width: u32, height: u32) -> (u32, u32) {
    let largest = width.max(height);
    if largest <= LARGEST_SIDE {
        return (width, height);
    }
    let shrink = |side: u32| {
        (u64::from(side) * u64::from(LARGEST_SIDE) / u64::from(largest)).max(1) as u32
    };
    (shrink(width), shrink(height))
}

/// Copies a picture into the app's folder after checking Windows can show
/// it (see `pet_files::import`). Returns the copy's name, for the settings.
pub fn import(source: &Path) -> std::result::Result<String, ImportError> {
    let folder = files::data_folder().ok_or_else(|| {
        ImportError::CantSave(io::Error::new(io::ErrorKind::NotFound, "no AppData folder"))
    })?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    pet_files::import(source, &folder, time, |bytes| {
        PetPicture::from_bytes(bytes, Facing::Left, false).is_ok()
    })
}

/// Deletes the copied pictures that are no longer used, apart from `keep`.
pub fn remove_unused(keep: Option<&str>) {
    if let Some(folder) = files::data_folder() {
        pet_files::remove_unused(&folder, keep);
    }
}

// Tests: run with `cargo test` on Windows. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    fn start_com() {
        // SAFETY: a plain call. Each test runs on its own thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    }

    #[test]
    fn the_default_pet_loads() {
        start_com();
        let pet = PetPicture::default_pet().expect("the default pet is a valid PNG");
        assert_eq!((pet.width, pet.height), (190, 168));
        assert!(!pet.pixel_art);
        assert_eq!(pet.faces, Facing::Left);
    }

    #[test]
    fn files_that_are_not_pictures_are_refused() {
        start_com();
        assert!(PetPicture::from_bytes(b"not a picture", Facing::Left, true).is_err());
    }

    /// A JPEG 64 pixels wide and 32 high: red in the top-left quarter, green
    /// in the top-right, blue along the bottom. Its EXIF orientation note
    /// says `orientation`.
    fn tagged_jpeg(orientation: u16) -> Vec<u8> {
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::Graphics::Imaging::{
            GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, WICBitmapEncoderNoCache,
        };
        use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
        use windows::Win32::System::Com::STREAM_SEEK_SET;

        let (width, height) = (64u32, 32u32);
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                // Blue, green, red: the order of the bytes in this format.
                pixels.extend_from_slice(match (y < height / 2, x < width / 2) {
                    (true, true) => &[0, 0, 255],
                    (true, false) => &[0, 255, 0],
                    _ => &[255, 0, 0],
                });
            }
        }
        // SAFETY: plain calls on valid objects, in the order WIC asks.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let bitmap = factory
                .CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat24bppBGR, width * 3, &pixels)
                .unwrap();
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).unwrap();
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()).unwrap();
            encoder.Initialize(&stream, WICBitmapEncoderNoCache).unwrap();
            let (mut frame, mut options) = (None, None);
            encoder.CreateNewFrame(&mut frame, &mut options).unwrap();
            let frame = frame.unwrap();
            frame.Initialize(options.as_ref()).unwrap();
            frame.SetSize(width, height).unwrap();
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format).unwrap();
            let mut value = PROPVARIANT::default();
            (*value.Anonymous.Anonymous).vt = VT_UI2;
            (*value.Anonymous.Anonymous).Anonymous.uiVal = orientation;
            frame
                .GetMetadataQueryWriter()
                .unwrap()
                .SetMetadataByName(w!("System.Photo.Orientation"), &value)
                .unwrap();
            frame.WriteSource(&bitmap, std::ptr::null()).unwrap();
            frame.Commit().unwrap();
            encoder.Commit().unwrap();

            // Read the finished file back out of the stream.
            let mut size = 0u64;
            stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_END, Some(&raw mut size)).unwrap();
            stream.Seek(0, STREAM_SEEK_SET, None).unwrap();
            let mut bytes = vec![0u8; size as usize];
            let mut read = 0u32;
            stream.Read(bytes.as_mut_ptr().cast(), size as u32, Some(&raw mut read)).ok().unwrap();
            bytes.truncate(read as usize);
            bytes
        }
    }

    /// The colour (red, green or blue, whichever is strongest) of the pixel
    /// `inset` pixels in from one corner of the picture.
    fn corner(picture: &PetPicture, right: bool, bottom: bool) -> char {
        use windows::Win32::Graphics::Imaging::WICRect;
        let inset = 4;
        let x = if right { picture.width as i32 - 1 - inset } else { inset };
        let y = if bottom { picture.height as i32 - 1 - inset } else { inset };
        let mut pixel = [0u8; 4];
        let area = WICRect { X: x, Y: y, Width: 1, Height: 1 };
        // SAFETY: a plain call, with room for the one pixel asked for.
        unsafe { picture.pixels.borrow().CopyPixels(&area, 4, &mut pixel).unwrap() };
        let [blue, green, red, _] = pixel;
        if red > green && red > blue {
            'r'
        } else if green > blue {
            'g'
        } else {
            'b'
        }
    }

    #[test]
    fn animated_gifs_play_and_repeat() {
        start_com();
        // A red square, then a green one: 0.1 and 0.3 seconds.
        let gif = crate::win::gif::test_gif(&[
            (0, 0, 16, 16, 1, 10, 1),
            (0, 0, 16, 16, 2, 30, 1),
        ]);
        let picture = PetPicture::from_bytes(&gif, Facing::Left, true).unwrap();
        assert!(picture.pixel_art);
        assert_eq!(picture.frame_interval(), Some(0.1));
        assert_eq!(corner(&picture, false, false), 'r');
        // Still the first frame: nothing to draw.
        assert!(!picture.show_frame_at(0.05));
        assert!(picture.show_frame_at(0.15));
        assert_eq!(corner(&picture, false, false), 'g');
        assert!(!picture.show_frame_at(0.3));
        // 0.4 seconds in all, so it starts again.
        assert!(picture.show_frame_at(0.45));
        assert_eq!(corner(&picture, true, true), 'r');
    }

    #[test]
    fn animated_gifs_can_be_read_as_still_pictures() {
        start_com();
        let gif = crate::win::gif::test_gif(&[
            (0, 0, 16, 16, 1, 10, 1),
            (0, 0, 16, 16, 2, 30, 1),
        ]);
        let picture = PetPicture::from_bytes(&gif, Facing::Left, false).unwrap();
        assert_eq!(picture.frame_interval(), None);
        assert_eq!(corner(&picture, false, false), 'r');
    }

    #[test]
    fn still_pictures_have_no_frames_to_show() {
        start_com();
        let pet = PetPicture::default_pet().unwrap();
        assert_eq!(pet.frame_interval(), None);
        assert!(!pet.show_frame_at(1.0));
    }

    #[test]
    fn photos_are_turned_upright() {
        start_com();
        // For each EXIF orientation: whether the picture ends up on its side,
        // then the colours in its top-left, top-right, bottom-left and
        // bottom-right corners once upright. The stored picture is red, green
        // over blue, blue. The EXIF standard says where its first row and
        // column belong, which gives these.
        let expected = [
            (1, false, "rgbb"),
            (2, false, "grbb"),
            (3, false, "bbgr"),
            (4, false, "bbrg"),
            (5, true, "rbgb"),
            (6, true, "brbg"),
            (7, true, "bgbr"),
            (8, true, "gbrb"),
        ];
        for (orientation, on_side, colours) in expected {
            let picture = PetPicture::from_bytes(&tagged_jpeg(orientation), Facing::Left, true).unwrap();
            let size = if on_side { (32, 64) } else { (64, 32) };
            assert_eq!((picture.width, picture.height), size, "orientation {orientation}");
            let found: String = [(false, false), (true, false), (false, true), (true, true)]
                .iter()
                .map(|&(right, bottom)| corner(&picture, right, bottom))
                .collect();
            assert_eq!(found, colours, "orientation {orientation}");
        }
    }

    #[test]
    fn big_pictures_are_shrunk_keeping_their_shape() {
        assert_eq!(shrunk_to_fit(190, 168), (190, 168));
        assert_eq!(shrunk_to_fit(4000, 3000), (512, 384));
        assert_eq!(shrunk_to_fit(1000, 2000), (256, 512));
        // A very thin picture keeps at least one pixel.
        assert_eq!(shrunk_to_fit(100_000, 10), (512, 1));
    }
}
