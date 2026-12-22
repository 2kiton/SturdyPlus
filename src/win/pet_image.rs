//! The pet's picture on Windows: the built-in default, decoded with WIC
//! ("Windows Imaging Component", Windows' own reader for PNG, JPEG, GIF and
//! more). The Windows twin of `mac/pet_image.rs`.
//!
//! For now this is only the default pet. Users' own pictures come with the
//! Windows Settings window.

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, Result};

use crate::logic::pet::Facing;

/// The default pet. The picture is stored inside the app itself.
static DEFAULT_PET: &[u8] = include_bytes!("../../assets/pet.png");

/// Pictures this many pixels across or fewer count as pixel art: they are
/// enlarged with sharp square pixels instead of smoothly. As on the Mac.
const PIXEL_ART_SIZE: u32 = 128;

/// A picture ready to draw.
pub struct PetPicture {
    /// The decoded pixels, in the form Direct2D draws fastest.
    pub pixels: IWICBitmapSource,
    pub width: u32,
    pub height: u32,
    pub pixel_art: bool,
    /// Which way the picture faces.
    pub faces: Facing,
}

impl PetPicture {
    /// The built-in pet, which faces left.
    pub fn default_pet() -> Result<Self> {
        Self::from_bytes(DEFAULT_PET, Facing::Left)
    }

    /// Decodes a picture file's contents. Needs COM, which `app.rs` starts.
    fn from_bytes(bytes: &'static [u8], faces: Facing) -> Result<Self> {
        // SAFETY: plain calls on valid objects. The bytes are `static`, so
        // they outlive the stream that reads them.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder =
                factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
            let frame = decoder.GetFrame(0)?;
            // Converted to 32-bit colour with "premultiplied" see-through-ness,
            // which is what Direct2D expects.
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let pixels: IWICBitmapSource = converter.cast()?;
            let (mut width, mut height) = (0, 0);
            pixels.GetSize(&mut width, &mut height)?;
            Ok(Self {
                pixels,
                width,
                height,
                pixel_art: width.max(height) <= PIXEL_ART_SIZE,
                faces,
            })
        }
    }
}

// Tests: run with `cargo test` on Windows. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    #[test]
    fn the_default_pet_loads() {
        // SAFETY: a plain call. Each test runs on its own thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let pet = PetPicture::default_pet().expect("the default pet is a valid PNG");
        assert_eq!((pet.width, pet.height), (190, 168));
        assert!(!pet.pixel_art);
        assert_eq!(pet.faces, Facing::Left);
    }
}
