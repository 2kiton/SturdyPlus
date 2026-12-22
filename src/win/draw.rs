//! Drawing on Windows: smooth shapes with Direct2D, and text with DirectWrite
//! in the fonts built into the app.
//!
//! The windows, the tray icon and the pet draw through a `Painter`. Each drawing
//! starts with `begin`, which gives a `Canvas` to draw on, measured in DIPs
//! ("device-independent pixels", 1/96 of an inch: Windows' equivalent of a
//! macOS point). Direct2D scales them up on high-resolution screens.

use std::cell::RefCell;
use std::sync::Once;

use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED,
    D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory5, IDWriteFontCollection,
    IDWriteTextFormat, IDWriteTextLayout, IDWriteTextLayout1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AddFontMemResourceEx, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET,
    HDC, HFONT, OUT_DEFAULT_PRECIS,
};
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::core::{Interface, PCWSTR, Result, w};

/// Incline's fonts, built into the app so nothing needs installing. Their
/// licences (SIL Open Font License) are in assets/fonts.
static TEXT_FONT: &[u8] = include_bytes!("../../assets/fonts/Inter.ttf");
static MONO_FONT: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");
static DISPLAY_FONT: &[u8] = include_bytes!("../../assets/fonts/BricolageGrotesque.ttf");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typeface {
    /// Inter: plain and clear, for ordinary text and buttons.
    Text,
    /// JetBrains Mono: every character equally wide, for the countdown.
    Mono,
    /// Bricolage Grotesque: chunky, for a page's big heading.
    Display,
}

impl Typeface {
    fn family(self) -> PCWSTR {
        match self {
            Self::Text => w!("Inter"),
            Self::Mono => w!("JetBrains Mono"),
            Self::Display => w!("Bricolage Grotesque"),
        }
    }
}

/// Font weights, as numbers like in CSS: 400 is regular, 700 is bold.
pub const REGULAR: u16 = 400;
pub const MEDIUM: u16 = 500;
pub const SEMIBOLD: u16 = 600;
pub const BOLD: u16 = 700;

/// A font, its size in DIPs, and extra space between letters (negative
/// pulls them closer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    pub face: Typeface,
    pub size: f32,
    pub weight: u16,
    pub spacing: f32,
}

/// Where text sits across its box. Up and down, it is always centred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
}

/// A rectangle from its left edge, top, width and height.
pub fn rect(x: f32, y: f32, width: f32, height: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

/// Shrinks a rectangle by `by` on every side.
pub fn inset(r: D2D_RECT_F, by: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left + by,
        top: r.top + by,
        right: r.right - by,
        bottom: r.bottom - by,
    }
}

/// Draws for the whole app. Make one and share it.
pub struct Painter {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory5,
    /// Our fonts, or `None` if they couldn't be loaded, in which case
    /// Windows' own fonts stand in.
    fonts: Option<IDWriteFontCollection>,
    /// Text styles are kept once made, as the same few are used over and
    /// over.
    formats: RefCell<Vec<(Font, IDWriteTextFormat)>>,
    /// Draws into windows. It is made again if the graphics card is reset.
    window_target: RefCell<Option<ID2D1DCRenderTarget>>,
    /// The same, for see-through pictures: the pet, its speech bubble and
    /// sweat, and the tray icon.
    picture_target: RefCell<Option<ID2D1DCRenderTarget>>,
}

impl Painter {
    /// Sets up Direct2D and DirectWrite and loads the fonts.
    pub fn new() -> Result<Self> {
        // SAFETY: plain calls that create objects, with valid settings.
        let (factory, dwrite) = unsafe {
            (
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                DWriteCreateFactory::<IDWriteFactory5>(DWRITE_FACTORY_TYPE_SHARED)?,
            )
        };
        let fonts = load_fonts(&dwrite)
            .inspect_err(|error| eprintln!("Could not load the built-in fonts: {error}"))
            .ok();
        Ok(Self {
            factory,
            dwrite,
            fonts,
            formats: RefCell::new(Vec::new()),
            window_target: RefCell::new(None),
            picture_target: RefCell::new(None),
        })
    }

    /// Starts drawing into the part `area` (in pixels) of a window's device
    /// context, on a screen with `dpi` dots per inch (96 is normal size).
    pub fn begin(&self, hdc: HDC, area: &RECT, dpi: u32) -> Option<Canvas<'_>> {
        let target = self.target(Surface::Window)?;
        // ClearType: Windows' sharpest text, which needs a solid background.
        self.start(target, Surface::Window, hdc, area, dpi, true)
    }

    /// Starts drawing into a see-through picture, such as an icon. With
    /// `dpi` 96, it is measured in pixels.
    pub fn begin_picture(&self, hdc: HDC, area: &RECT, dpi: u32) -> Option<Canvas<'_>> {
        let target = self.target(Surface::Picture)?;
        self.start(target, Surface::Picture, hdc, area, dpi, false)
    }

    /// The render target for a kind of surface, made the first time.
    fn target(&self, surface: Surface) -> Option<ID2D1DCRenderTarget> {
        let (slot, alpha) = match surface {
            Surface::Window => (&self.window_target, D2D1_ALPHA_MODE_IGNORE),
            Surface::Picture => (&self.picture_target, D2D1_ALPHA_MODE_PREMULTIPLIED),
        };
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = self
                .make_target(alpha)
                .inspect_err(|error| eprintln!("Could not start drawing: {error}"))
                .ok();
        }
        slot.clone()
    }

    /// A "render target": what Direct2D draws into. A DC render target draws
    /// into the older GDI system's device contexts, which is what Windows
    /// gives us for buttons and icons.
    fn make_target(&self, alpha: D2D1_ALPHA_MODE) -> Result<ID2D1DCRenderTarget> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: alpha,
            },
            dpiX: 0.0,
            dpiY: 0.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        // SAFETY: the properties are valid and live during the call.
        unsafe { self.factory.CreateDCRenderTarget(&properties) }
    }

    fn start(
        &self,
        target: ID2D1DCRenderTarget,
        surface: Surface,
        hdc: HDC,
        area: &RECT,
        dpi: u32,
        cleartype: bool,
    ) -> Option<Canvas<'_>> {
        let scale = dpi as f32 / 96.0;
        // SAFETY: `hdc` and `area` come from Windows and are valid for this
        // drawing. Every `BeginDraw` is matched by `EndDraw` in `finish`.
        unsafe {
            target.SetDpi(dpi as f32, dpi as f32);
            target.BindDC(hdc, area).ok()?;
            let brush = target
                .CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)
                .ok()?;
            target.SetTextAntialiasMode(if cleartype {
                D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            });
            target.BeginDraw();
            Some(Canvas {
                painter: self,
                target,
                surface,
                brush,
                width: (area.right - area.left) as f32 / scale,
                height: (area.bottom - area.top) as f32 / scale,
            })
        }
    }

    /// How wide and tall `words` are in `font`.
    pub fn measure(&self, words: &str, font: Font) -> (f32, f32) {
        let Some(layout) = self.layout(words, font, 10_000.0, 10_000.0, Align::Left) else {
            return (0.0, 0.0);
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid place to write the answer.
        match unsafe { layout.GetMetrics(&mut metrics) } {
            Ok(()) => (metrics.width, metrics.height),
            Err(_) => (0.0, 0.0),
        }
    }

    /// How tall `words` are in `font` when they wrap onto more lines to fit
    /// `width`.
    pub fn measure_wrapped(&self, words: &str, font: Font, width: f32) -> f32 {
        let Some(layout) = self.wrapped_layout(words, font, width, 10_000.0) else {
            return 0.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid place to write the answer.
        match unsafe { layout.GetMetrics(&mut metrics) } {
            Ok(()) => metrics.height,
            Err(_) => 0.0,
        }
    }

    /// Lays out `words` to wrap onto as many lines as `width` needs,
    /// starting at the top left of the box.
    fn wrapped_layout(
        &self,
        words: &str,
        font: Font,
        width: f32,
        height: f32,
    ) -> Option<IDWriteTextLayout> {
        let layout = self.layout(words, font, width, height, Align::Left)?;
        // SAFETY: plain calls on a valid layout.
        unsafe {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
            layout
                .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)
                .ok()?;
        }
        Some(layout)
    }

    /// Lays out `words` in a box, ready to draw.
    fn layout(
        &self,
        words: &str,
        font: Font,
        width: f32,
        height: f32,
        align: Align,
    ) -> Option<IDWriteTextLayout> {
        let format = self.format(font)?;
        let text: Vec<u16> = words.encode_utf16().collect();
        // SAFETY: plain calls on valid objects, with `text` alive throughout.
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&text, &format, width.max(0.0), height.max(0.0))
                .ok()?;
            layout
                .SetTextAlignment(match align {
                    Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Align::Centre => DWRITE_TEXT_ALIGNMENT_CENTER,
                })
                .ok()?;
            if font.spacing != 0.0 {
                // Letter spacing needs a newer kind of layout, from Windows 8.
                let range = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: text.len() as u32,
                };
                if let Ok(spaced) = layout.cast::<IDWriteTextLayout1>() {
                    let _ = spaced.SetCharacterSpacing(0.0, font.spacing, 0.0, range);
                }
            }
            Some(layout)
        }
    }

    /// The text style for a font, made the first time it is needed.
    fn format(&self, font: Font) -> Option<IDWriteTextFormat> {
        if let Some((_, format)) = self.formats.borrow().iter().find(|(f, _)| *f == font) {
            return Some(format.clone());
        }
        // SAFETY: plain calls with valid arguments.
        let format = unsafe {
            let format = self
                .dwrite
                .CreateTextFormat(
                    font.face.family(),
                    self.fonts.as_ref(),
                    DWRITE_FONT_WEIGHT(i32::from(font.weight)),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    font.size,
                    w!("en-gb"),
                )
                .ok()?;
            // One line, centred up and down in its box.
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
            format
                .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
                .ok()?;
            // Words too long for their box, such as an app with a long name,
            // end in "…" rather than running past it.
            let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&format).ok();
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = format.SetTrimming(&trimming, ellipsis.as_ref());
            format
        };
        self.formats.borrow_mut().push((font, format.clone()));
        Some(format)
    }
}

/// Inter, `pixels` tall, for Windows' own text boxes, which draw with the
/// older GDI system and can't use the fonts above. The first call makes
/// Inter known to GDI, for this app only. Delete the font when done with it.
pub fn text_box_font(pixels: i32) -> HFONT {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        let mut count = 0;
        // SAFETY: the font data is `static`, so it outlives every use. The
        // handle that comes back is kept by Windows until the app quits.
        unsafe {
            AddFontMemResourceEx(
                TEXT_FONT.as_ptr().cast(),
                TEXT_FONT.len() as u32,
                None,
                // Windows writes the number of fonts here, though the
                // library describes it as read-only.
                (&raw mut count).cast_const(),
            );
        }
    });
    // SAFETY: a plain call. A negative height means the letters themselves,
    // not counting the space above them, are this many pixels tall.
    unsafe {
        CreateFontW(
            -pixels,
            0,
            0,
            0,
            i32::from(MEDIUM),
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Inter"),
        )
    }
}

/// Loads the built-in fonts from inside the app into a "collection" that
/// only this app can see.
fn load_fonts(dwrite: &IDWriteFactory5) -> Result<IDWriteFontCollection> {
    // SAFETY: the font data is `static`, so it outlives every use of it.
    unsafe {
        let loader = dwrite.CreateInMemoryFontFileLoader()?;
        dwrite.RegisterFontFileLoader(&loader)?;
        let builder = dwrite.CreateFontSetBuilder()?;
        for bytes in [TEXT_FONT, MONO_FONT, DISPLAY_FONT] {
            let file = loader.CreateInMemoryFontFileReference(
                dwrite,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                None,
            )?;
            // Each font has adjustable weight. Windows lists each of its
            // named weights, such as Bold, as a separate font.
            builder.AddFontFile(&file)?;
        }
        let set = builder.CreateFontSet()?;
        dwrite.CreateFontCollectionFromFontSet(&set)?.cast()
    }
}

/// What a canvas draws into, which decides how see-through pixels work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surface {
    /// A window's controls, on a solid background.
    Window,
    /// A see-through picture.
    Picture,
}

/// Something being drawn. Call `finish` when done.
pub struct Canvas<'a> {
    painter: &'a Painter,
    target: ID2D1DCRenderTarget,
    surface: Surface,
    /// One brush, recoloured for each shape.
    brush: ID2D1SolidColorBrush,
    /// The size of the area, in DIPs.
    pub width: f32,
    pub height: f32,
}

impl Canvas<'_> {
    /// Fills everything with one colour.
    pub fn clear(&self, colour: D2D1_COLOR_F) {
        // SAFETY: drawing is under way (see `Painter::start`).
        unsafe { self.target.Clear(Some(&colour)) };
    }

    fn paint(&self, colour: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
        // SAFETY: a plain call on a valid brush.
        unsafe { self.brush.SetColor(&colour) };
        &self.brush
    }

    /// Moves everything drawn after this by `(x, y)`, such as a page that has
    /// scrolled up. `(0, 0)` puts it back.
    pub fn shift(&self, x: f32, y: f32) {
        // SAFETY: drawing is under way.
        unsafe { self.target.SetTransform(&Matrix3x2::translation(x, y)) };
    }

    /// Fills a rectangle with square corners.
    pub fn rect(&self, area: D2D_RECT_F, colour: D2D1_COLOR_F) {
        // SAFETY: drawing is under way.
        unsafe { self.target.FillRectangle(&area, self.paint(colour)) };
    }

    /// Draws a picture into `area`. `mirrored` flips it left to right, and
    /// `sharp` enlarges it with square pixels, for pixel art.
    pub fn picture(&self, picture: &IWICBitmapSource, area: D2D_RECT_F, mirrored: bool, sharp: bool) {
        // SAFETY: drawing is under way, and `picture` is a valid picture.
        unsafe {
            let Ok(bitmap) = self.target.CreateBitmapFromWicBitmap(picture, None) else {
                return;
            };
            // Any shift already in place (see `shift`) is kept, and put back
            // afterwards for anything drawn next.
            let mut before = Matrix3x2::identity();
            self.target.GetTransform(&mut before);
            if mirrored {
                let middle = Vector2 {
                    x: (area.left + area.right) / 2.0,
                    y: 0.0,
                };
                // The mirroring happens first, then the shift.
                self.target
                    .SetTransform(&(Matrix3x2::scale_around(-1.0, 1.0, middle) * before));
            }
            let mode = if sharp {
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
            } else {
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
            };
            self.target.DrawBitmap(&bitmap, Some(&area), 1.0, mode, None);
            self.target.SetTransform(&before);
        }
    }

    /// Fills a rectangle with fully rounded ends.
    pub fn pill(&self, area: D2D_RECT_F, colour: D2D1_COLOR_F) {
        // SAFETY: drawing is under way.
        unsafe {
            self.target
                .FillRoundedRectangle(&rounded(area), self.paint(colour))
        };
    }

    /// Draws the outline of a pill shape, centred on its edge.
    pub fn pill_outline(&self, area: D2D_RECT_F, colour: D2D1_COLOR_F, width: f32) {
        // SAFETY: drawing is under way.
        unsafe {
            self.target
                .DrawRoundedRectangle(&rounded(area), self.paint(colour), width, None)
        };
    }

    /// Fills a rectangle with corners rounded by `radius`.
    pub fn rounded_rect(&self, area: D2D_RECT_F, radius: f32, colour: D2D1_COLOR_F) {
        let shape = D2D1_ROUNDED_RECT {
            rect: area,
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: drawing is under way.
        unsafe { self.target.FillRoundedRectangle(&shape, self.paint(colour)) };
    }

    /// Draws the outline of a rectangle with rounded corners.
    pub fn rounded_outline(&self, area: D2D_RECT_F, radius: f32, colour: D2D1_COLOR_F, width: f32) {
        let shape = D2D1_ROUNDED_RECT {
            rect: area,
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: drawing is under way.
        unsafe {
            self.target
                .DrawRoundedRectangle(&shape, self.paint(colour), width, None)
        };
    }

    /// A filled circle.
    pub fn dot(&self, x: f32, y: f32, radius: f32, colour: D2D1_COLOR_F) {
        // SAFETY: drawing is under way.
        unsafe { self.target.FillEllipse(&circle(x, y, radius), self.paint(colour)) };
    }

    /// A circle's outline, centred on `radius`.
    pub fn ring(&self, x: f32, y: f32, radius: f32, colour: D2D1_COLOR_F, width: f32) {
        // SAFETY: drawing is under way.
        unsafe {
            self.target
                .DrawEllipse(&circle(x, y, radius), self.paint(colour), width, None)
        };
    }

    /// A straight line from `from` to `to`, with round ends.
    pub fn line(&self, from: (f32, f32), to: (f32, f32), colour: D2D1_COLOR_F, width: f32) {
        let point = |(x, y)| Vector2 { x, y };
        // SAFETY: drawing is under way.
        unsafe {
            self.target
                .DrawLine(point(from), point(to), self.paint(colour), width, None)
        };
    }

    /// Writes text that wraps onto more lines to fit `area`'s width,
    /// starting at its top left.
    pub fn paragraph(&self, words: &str, font: Font, colour: D2D1_COLOR_F, area: D2D_RECT_F) {
        let width = area.right - area.left;
        let height = area.bottom - area.top;
        let Some(layout) = self.painter.wrapped_layout(words, font, width, height) else {
            return;
        };
        let origin = Vector2 {
            x: area.left,
            y: area.top,
        };
        // SAFETY: drawing is under way.
        unsafe {
            self.target.DrawTextLayout(
                origin,
                &layout,
                self.paint(colour),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    /// Writes one line of text in a box, centred up and down.
    pub fn text(
        &self,
        words: &str,
        font: Font,
        colour: D2D1_COLOR_F,
        area: D2D_RECT_F,
        align: Align,
    ) {
        let width = area.right - area.left;
        let height = area.bottom - area.top;
        let Some(layout) = self.painter.layout(words, font, width, height, align) else {
            return;
        };
        let origin = Vector2 {
            x: area.left,
            y: area.top,
        };
        // SAFETY: drawing is under way.
        unsafe {
            self.target.DrawTextLayout(
                origin,
                &layout,
                self.paint(colour),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }

    /// Finishes drawing and puts it on screen.
    pub fn finish(self) {
        // SAFETY: matches the `BeginDraw` in `Painter::start`.
        if let Err(error) = unsafe { self.target.EndDraw(None, None) } {
            // Usually the graphics card was reset. Start afresh next time.
            eprintln!("Drawing failed: {error}");
            let slot = match self.surface {
                Surface::Window => &self.painter.window_target,
                Surface::Picture => &self.painter.picture_target,
            };
            slot.borrow_mut().take();
        }
    }
}

fn rounded(area: D2D_RECT_F) -> D2D1_ROUNDED_RECT {
    let radius = (area.bottom - area.top) / 2.0;
    D2D1_ROUNDED_RECT {
        rect: area,
        radiusX: radius,
        radiusY: radius,
    }
}

fn circle(x: f32, y: f32, radius: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: Vector2 { x, y },
        radiusX: radius,
        radiusY: radius,
    }
}
