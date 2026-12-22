//! Animated GIFs on Windows: reads their frames and puts them together, one
//! at a time, as they are due. `pet_image.rs` uses this for GIFs with more
//! than one frame. (On the Mac, macOS does all this by itself.)
//!
//! A GIF frame is often only the part of the picture that changed, laid over
//! what was there before. Afterwards, each frame says what to do with it
//! ("disposal"): leave it, clear it away, or put back what was under it.
//! So the frames are put together in order on a "canvas", and only that one
//! picture is kept, rather than every frame: a long GIF would otherwise take
//! hundreds of megabytes.

use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatGif, GUID_WICPixelFormat32bppPBGRA, IWICBitmapDecoder,
    IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Error, Interface, PCWSTR, Result, w};

use crate::logic::animation;
use crate::win::pet_image::detail_number;

/// Bigger animations are shown as a still picture (their first frame), which
/// is shrunk like any other. Putting the frames together needs the whole
/// picture in memory at full size: 16 MB at this size.
const LARGEST_SIDE: u32 = 2048;

/// What to do with a frame once its time is up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Disposal {
    /// Leave it, and draw the next frame over it.
    Keep,
    /// Clear its area, so whatever is behind the pet shows through.
    Clear,
    /// Put back what was there before it was drawn.
    Restore,
}

/// Where a frame goes, and what happens to it afterwards.
struct Frame {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    disposal: Disposal,
}

pub struct Gif {
    factory: IWICImagingFactory,
    /// Reads the frames from the file's contents, which it keeps a copy of.
    decoder: IWICBitmapDecoder,
    frames: Vec<Frame>,
    /// How many seconds each frame is shown.
    pub times: Vec<f64>,
    /// The size of the whole picture, in pixels.
    pub width: u32,
    pub height: u32,
    /// The picture so far: 4 bytes a pixel, blue, green, red and how solid
    /// it is, with the colours already multiplied by that (what Direct2D
    /// expects).
    canvas: Vec<u8>,
    /// The canvas as it was before the shown frame was drawn, kept only if
    /// that frame asks for it to be put back afterwards.
    before_shown: Option<Vec<u8>>,
    /// Which frame the canvas shows.
    shown: usize,
}

impl Gif {
    /// Reads an animated GIF, showing its first frame. `Ok(None)` if `bytes`
    /// aren't a GIF, have only one frame, or are too big to animate: those
    /// are shown as still pictures.
    pub fn open(factory: &IWICImagingFactory, bytes: &[u8]) -> Result<Option<Self>> {
        // SAFETY: plain calls on valid objects.
        unsafe {
            // The stream keeps its own copy of the bytes, as frames are read
            // long after `bytes` are gone.
            let stream = SHCreateMemStream(Some(bytes)).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
            let decoder =
                factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            if decoder.GetContainerFormat()? != GUID_ContainerFormatGif {
                return Ok(None);
            }
            let count = decoder.GetFrameCount()?;
            if count < 2 {
                return Ok(None);
            }

            // The picture's size, which frames are placed within. Some files
            // get it wrong, so it grows to fit every frame, as in browsers.
            let whole = decoder.GetMetadataQueryReader().ok();
            let whole_detail = |name| whole.as_ref().and_then(|reader| detail_number(reader, name));
            let mut width = whole_detail(w!("/logscrdesc/Width")).unwrap_or(0);
            let mut height = whole_detail(w!("/logscrdesc/Height")).unwrap_or(0);

            let mut frames = Vec::new();
            let mut times = Vec::new();
            for index in 0..count {
                let frame = decoder.GetFrame(index)?;
                let (mut frame_width, mut frame_height) = (0, 0);
                frame.GetSize(&mut frame_width, &mut frame_height)?;
                let details = frame.GetMetadataQueryReader().ok();
                let detail = |name: PCWSTR| details.as_ref().and_then(|reader| detail_number(reader, name));
                let left = detail(w!("/imgdesc/Left")).unwrap_or(0);
                let top = detail(w!("/imgdesc/Top")).unwrap_or(0);
                // GIFs count time in hundredths of a second.
                let delay = detail(w!("/grctlext/Delay")).map(|hundredths| f64::from(hundredths) / 100.0);
                let disposal = match detail(w!("/grctlext/Disposal")) {
                    Some(2) => Disposal::Clear,
                    Some(3) => Disposal::Restore,
                    _ => Disposal::Keep, // 0 and 1, or none given.
                };
                width = width.max(left.saturating_add(frame_width));
                height = height.max(top.saturating_add(frame_height));
                frames.push(Frame {
                    left,
                    top,
                    width: frame_width,
                    height: frame_height,
                    disposal,
                });
                times.push(animation::frame_time(delay));
            }
            if width == 0 || height == 0 || width.max(height) > LARGEST_SIDE {
                return Ok(None);
            }

            let mut gif = Self {
                factory: factory.clone(),
                decoder,
                frames,
                times,
                width,
                height,
                canvas: Vec::new(),
                before_shown: None,
                shown: 0,
            };
            gif.start_over()?;
            Ok(Some(gif))
        }
    }

    /// Which frame is showing.
    pub fn shown(&self) -> usize {
        self.shown
    }

    /// Puts the picture together up to frame `target`. Moving on draws each
    /// frame in between, and going back starts again from the first frame,
    /// as each frame is drawn over the ones before it.
    pub fn show(&mut self, target: usize) -> Result<()> {
        let target = target.min(self.frames.len() - 1);
        if target < self.shown {
            self.start_over()?;
        }
        while self.shown < target {
            self.next_frame()?;
        }
        Ok(())
    }

    /// The picture as it is now, ready to draw. A copy, so it stays the same
    /// as later frames are put together.
    pub fn picture(&self) -> Result<IWICBitmapSource> {
        // SAFETY: a plain call. The pixels are copied, so the canvas can
        // change afterwards.
        unsafe {
            self.factory
                .CreateBitmapFromMemory(
                    self.width,
                    self.height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    self.width * 4,
                    &self.canvas,
                )?
                .cast()
        }
    }

    pub fn factory(&self) -> &IWICImagingFactory {
        &self.factory
    }

    /// Clears the canvas and draws the first frame.
    fn start_over(&mut self) -> Result<()> {
        self.canvas = vec![0; (self.width * self.height * 4) as usize];
        self.before_shown = None;
        self.shown = 0;
        self.draw_frame(0)
    }

    /// Tidies away the frame showing, as it asks, then draws the next one.
    fn next_frame(&mut self) -> Result<()> {
        let old = &self.frames[self.shown];
        match old.disposal {
            Disposal::Keep => {}
            Disposal::Clear => {
                let (left, top, width, height) = (old.left, old.top, old.width, old.height);
                self.each_pixel(left, top, width, height, |_, canvas| {
                    canvas.fill(0);
                });
            }
            Disposal::Restore => {
                if let Some(before) = self.before_shown.take() {
                    self.canvas = before;
                }
            }
        }
        self.shown += 1;
        self.draw_frame(self.shown)
    }

    /// Draws frame `index` over the canvas.
    fn draw_frame(&mut self, index: usize) -> Result<()> {
        let frame = &self.frames[index];
        let (left, top, width, height) = (frame.left, frame.top, frame.width, frame.height);
        self.before_shown = (frame.disposal == Disposal::Restore).then(|| self.canvas.clone());

        // SAFETY: plain calls on valid objects, with room for every pixel.
        let pixels = unsafe {
            let decoded = self.decoder.GetFrame(index as u32)?;
            let converter = self.factory.CreateFormatConverter()?;
            converter.Initialize(
                &decoded,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
            pixels
        };

        // Laid over what is there. GIF pixels are either solid or see-through,
        // but this also mixes in-between ones correctly.
        self.each_pixel(left, top, width, height, |offset, canvas| {
            let new = &pixels[offset..offset + 4];
            let solid = u16::from(new[3]);
            for (old, new) in canvas.iter_mut().zip(new) {
                *old = (u16::from(*new) + u16::from(*old) * (255 - solid) / 255) as u8;
            }
        });
        Ok(())
    }

    /// Calls `change` for each canvas pixel in the given area, with where
    /// that pixel is within the area's own pixels (counted in bytes). Parts
    /// of the area outside the canvas are left out.
    fn each_pixel(
        &mut self,
        left: u32,
        top: u32,
        width: u32,
        height: u32,
        mut change: impl FnMut(usize, &mut [u8]),
    ) {
        let right = left.saturating_add(width).min(self.width);
        let bottom = top.saturating_add(height).min(self.height);
        for y in top..bottom {
            for x in left..right {
                let offset = (((y - top) * width + (x - left)) * 4) as usize;
                let at = ((y * self.width + x) * 4) as usize;
                change(offset, &mut self.canvas[at..at + 4]);
            }
        }
    }
}

/// Writes a small animated GIF for tests: 16 by 16 pixels, see-through
/// apart from what each frame draws. Each frame is (left, top, width, height,
/// colour, how long in hundredths of a second, disposal number), with
/// colours 0 (see-through), 1 red, 2 green and 3 blue.
#[cfg(test)]
pub fn test_gif(frames: &[(u16, u16, u16, u16, u8, u16, u8)]) -> Vec<u8> {
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&16u16.to_le_bytes());
    gif.extend_from_slice(&16u16.to_le_bytes());
    // A colour table of 128 colours follows, then the background colour and
    // the shape of the pixels (unused).
    gif.extend_from_slice(&[0xF6, 0, 0]);
    let mut colours = vec![0u8; 128 * 3];
    colours[3..12].copy_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0, 255]);
    gif.extend_from_slice(&colours);
    for &(left, top, width, height, colour, delay, disposal) in frames {
        // How long it shows, what happens afterwards, and that colour 0 is
        // see-through.
        gif.extend_from_slice(&[0x21, 0xF9, 4, (disposal << 2) | 1]);
        gif.extend_from_slice(&delay.to_le_bytes());
        gif.extend_from_slice(&[0, 0]);
        // Where the frame goes.
        gif.push(0x2C);
        for number in [left, top, width, height] {
            gif.extend_from_slice(&number.to_le_bytes());
        }
        gif.push(0);
        // The pixels, "compressed" with 8-bit codes: code 128 starts afresh
        // (often enough that codes never grow past 8 bits), 129 ends, and
        // anything else is a colour. So each code is one byte.
        gif.push(7);
        let mut codes = Vec::new();
        for chunk in vec![colour; usize::from(width) * usize::from(height)].chunks(100) {
            codes.push(128);
            codes.extend_from_slice(chunk);
        }
        codes.push(129);
        for block in codes.chunks(255) {
            gif.push(block.len() as u8);
            gif.extend_from_slice(block);
        }
        gif.push(0);
    }
    gif.push(0x3B); // The end.
    gif
}

// Tests: run with `cargo test` on Windows. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };

    fn factory() -> IWICImagingFactory {
        // SAFETY: plain calls. Each test runs on its own thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap()
        }
    }

    /// The colour at a point of the canvas: 'r', 'g', 'b', or 't' for
    /// see-through.
    fn colour(gif: &Gif, x: u32, y: u32) -> char {
        let at = ((y * gif.width + x) * 4) as usize;
        match gif.canvas[at..at + 4] {
            [_, _, _, 0] => 't',
            [0, 0, 255, 255] => 'r',
            [0, 255, 0, 255] => 'g',
            [255, 0, 0, 255] => 'b',
            _ => '?',
        }
    }

    /// The colours at (2, 2), (12, 12), (6, 6) and (10, 10).
    fn sample(gif: &Gif) -> String {
        [(2, 2), (12, 12), (6, 6), (10, 10)]
            .iter()
            .map(|&(x, y)| colour(gif, x, y))
            .collect()
    }

    /// Red in the top-left quarter; then green in the bottom-right quarter,
    /// put back afterwards; then blue in the middle, cleared afterwards;
    /// then nothing.
    fn every_kind_of_frame() -> Vec<u8> {
        test_gif(&[
            (0, 0, 8, 8, 1, 10, 1),
            (8, 8, 8, 8, 2, 0, 3),
            (4, 4, 8, 8, 3, 50, 2),
            (0, 0, 1, 1, 0, 1, 1),
        ])
    }

    #[test]
    fn frames_are_put_together_as_they_ask() {
        let mut gif = Gif::open(&factory(), &every_kind_of_frame()).unwrap().unwrap();
        assert_eq!((gif.width, gif.height), (16, 16));
        // 0 and 0.01 seconds are too short, so they get the usual 0.1.
        assert_eq!(gif.times, [0.1, 0.1, 0.5, 0.1]);
        assert_eq!(sample(&gif), "rtrt");
        gif.show(1).unwrap();
        assert_eq!(sample(&gif), "rgrg");
        // Green was put back to what it covered, then blue drawn.
        gif.show(2).unwrap();
        assert_eq!(sample(&gif), "rtbb");
        // Blue was cleared away.
        gif.show(3).unwrap();
        assert_eq!(sample(&gif), "rttt");
        // Back to the start, as the animation repeats.
        gif.show(0).unwrap();
        assert_eq!(sample(&gif), "rtrt");
        // Skipping a frame still puts it in.
        gif.show(2).unwrap();
        assert_eq!(gif.shown(), 2);
        assert_eq!(sample(&gif), "rtbb");
    }

    #[test]
    fn still_pictures_are_left_to_pet_image() {
        let factory = factory();
        let one_frame = test_gif(&[(0, 0, 16, 16, 1, 10, 1)]);
        assert!(Gif::open(&factory, &one_frame).unwrap().is_none());
        let png = include_bytes!("../../assets/pet.png");
        assert!(Gif::open(&factory, png).unwrap().is_none());
    }

    #[test]
    fn the_picture_grows_to_fit_every_frame() {
        // The second frame hangs over the right edge. The picture grows to
        // fit it, as in browsers.
        let gif = Gif::open(&factory(), &test_gif(&[(0, 0, 4, 4, 1, 10, 1), (14, 0, 4, 4, 2, 10, 1)]))
            .unwrap()
            .unwrap();
        assert_eq!((gif.width, gif.height), (18, 16));
    }
}
