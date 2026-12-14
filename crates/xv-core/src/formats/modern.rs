//! Formats decoded by third-party pure-Rust libraries.

use std::io::Cursor;
use std::sync::LazyLock;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use resvg::{tiny_skia, usvg};

use super::{blank, Decoded};
use crate::{Error, MAX_PIXELS};

/// `None` means "not one of mine".
pub(super) fn try_decode(data: &[u8], ext: &str) -> Option<Result<Decoded, Error>> {
    if data.starts_with(&[0xff, 0x0a]) || data.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n") {
        Some(jxl(data))
    } else if data.starts_with(b"\0\0\0\x0cjP  \r\n\x87\n")
        || data.starts_with(&[0xff, 0x4f, 0xff, 0x51])
    {
        Some(jpeg2000(data))
    } else if data.starts_with(b"icns") {
        Some(icns_file(data))
    } else if data.starts_with(b"%PDF-") {
        Some(pdf_page(data, 0))
    } else if looks_like_svg(data, ext) {
        Some(svg(data))
    } else {
        None
    }
}

/// Turn straight RGBA into our pixels, composited onto black.
pub(super) fn from_rgba(
    w: usize,
    h: usize,
    rgba: &[u8],
    format: &'static str,
) -> Result<Decoded, Error> {
    let mut pixels = blank(w, h)?;
    if rgba.len() < pixels.len() * 4 {
        return Err(Error::Invalid("picture data is short"));
    }
    for (out, p) in pixels.iter_mut().zip(rgba.chunks_exact(4)) {
        let a = u32::from(p[3]);
        *out = [p[0], p[1], p[2]].map(|c| ((u32::from(c) * a + 127) / 255) as u8);
    }
    Ok(Decoded {
        width: w as u32,
        height: h as u32,
        pixels,
        format,
        greyscale: false,
    })
}

fn from_decoder(decoder: impl ImageDecoder, format: &'static str) -> Result<Decoded, Error> {
    let mut decoder = decoder;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w == 0 || h == 0 {
        return Err(Error::BadSize(w, h));
    }
    let orientation = decoder.orientation().ok();
    let profile = decoder.icc_profile().ok().flatten();
    let greyscale = !decoder.color_type().has_color();
    let mut img = DynamicImage::from_decoder(decoder)?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    let rgba = img.into_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let mut out = from_rgba(w, h, rgba.as_raw(), format)?;
    out.greyscale = greyscale;
    if let (Some(icc), false) = (profile, greyscale) {
        crate::colour::to_srgb(&mut out.pixels, &icc);
    }
    Ok(out)
}

/// The formats the `image` crate knows.
pub(super) fn with_image_crate(data: &[u8], ext: &str) -> Result<Decoded, Error> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    if reader.format().is_none() {
        // Targa has no magic number.
        match ext {
            "tga" | "targa" => reader.set_format(ImageFormat::Tga),
            _ => return Err(Error::Unknown),
        }
    }
    let format = match reader.format().ok_or(Error::Unknown)? {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Gif => "GIF",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::WebP => "WebP",
        ImageFormat::Tga => "Targa",
        ImageFormat::Pnm => "PNM",
        ImageFormat::Ico => "ICO",
        ImageFormat::Qoi => "QOI",
        ImageFormat::Farbfeld => "farbfeld",
        ImageFormat::Hdr => "Radiance HDR",
        ImageFormat::OpenExr => "OpenEXR",
        ImageFormat::Dds => "DDS",
        _ => "image",
    };
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    reader.limits(limits);
    from_decoder(reader.into_decoder()?, format)
}

fn jxl(data: &[u8]) -> Result<Decoded, Error> {
    let bad = |_| Error::Invalid("bad JPEG XL data");
    let image = jxl_oxide::JxlImage::builder()
        .alloc_tracker(jxl_oxide::AllocTracker::with_limit(1 << 30))
        .read(data)
        .map_err(bad)?;
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut pixels = blank(w, h)?;
    let frame = image.render_frame(0).map_err(bad)?.image_all_channels();
    let (channels, samples) = (frame.channels(), frame.buf());
    if frame.width() != w || frame.height() != h || samples.len() < w * h * channels {
        return Err(Error::Invalid("unexpected JPEG XL frame size"));
    }
    let grey = !image.pixel_format().is_grayscale();
    let colours = if grey { 3 } else { 1 };
    let alpha = image.pixel_format().has_alpha().then_some(colours);
    for (out, p) in pixels.iter_mut().zip(samples.chunks_exact(channels)) {
        let a = alpha
            .and_then(|i| p.get(i))
            .map_or(1.0, |a| a.clamp(0.0, 1.0));
        *out = std::array::from_fn(|c| {
            (p[c.min(colours - 1)].clamp(0.0, 1.0) * a * 255.0 + 0.5) as u8
        });
    }
    Ok(Decoded {
        width: w as u32,
        height: h as u32,
        pixels,
        format: "JPEG XL",
        greyscale: !grey,
    })
}

fn jpeg2000(data: &[u8]) -> Result<Decoded, Error> {
    let image = hayro_jpeg2000::Image::new(data, &hayro_jpeg2000::DecodeSettings::default())
        .map_err(|_| Error::Invalid("bad JPEG 2000 data"))?;
    from_decoder(image, "JPEG 2000")
}

fn icns_file(data: &[u8]) -> Result<Decoded, Error> {
    let family = icns::IconFamily::read(data)?;
    let largest = family
        .available_icons()
        .into_iter()
        .max_by_key(|t| t.pixel_width())
        .ok_or(Error::Invalid("no icons in file"))?;
    let icon = family
        .get_icon_with_type(largest)?
        .convert_to(icns::PixelFormat::RGBA);
    from_rgba(
        icon.width() as usize,
        icon.height() as usize,
        icon.data(),
        "ICNS",
    )
}

/// One page of a PDF, at twice its nominal size.
pub(super) fn pdf_page(data: &[u8], n: usize) -> Result<Decoded, Error> {
    use hayro::vello_cpu::color::palette::css::WHITE;
    let doc = open_pdf(data)?;
    let page = doc.pages().get(n).ok_or(Error::Invalid("no such page"))?;
    let (w, h) = page.render_dimensions();
    let scale = (4000.0 / w.max(h).max(1.0)).min(2.0);
    let pixmap = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    // Premultiplied over an opaque background is the same as straight alpha.
    from_rgba(
        pixmap.width().into(),
        pixmap.height().into(),
        pixmap.data_as_u8_slice(),
        "PDF",
    )
}

pub(super) fn open_pdf(data: &[u8]) -> Result<hayro::hayro_syntax::Pdf, Error> {
    hayro::hayro_syntax::Pdf::new(data.to_vec()).map_err(|_| Error::Invalid("bad or encrypted PDF"))
}

fn looks_like_svg(data: &[u8], ext: &str) -> bool {
    let head = &data[..data.len().min(4096)];
    let text = head.trim_ascii_start();
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    text.starts_with(b"<")
        && (ext == "svg" || ext == "svgz" || head.windows(4).any(|w| w == b"<svg"))
}

/// System fonts, read the first time a drawing needs them.
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(|| {
    usvg::FontdbResolver::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        db
    })
});

fn svg(data: &[u8]) -> Result<Decoded, Error> {
    let mut resolvers = usvg::Resolvers {
        font: &*FONTS,
        ..usvg::Resolvers::default()
    };
    // An SVG must not pull other files off the disk into the picture.
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers)
        .map_err(|_| Error::Invalid("bad SVG data"))?;
    let size = tree.size();
    // Small icons are drawn up to a viewable size; vectors lose nothing by it.
    let long = size.width().max(size.height()).max(1.0);
    let scale = if long < 256.0 {
        256.0 / long
    } else {
        (4096.0 / long).min(1.0)
    };
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or(Error::BadSize(w, h))?;
    // Most drawings assume a white page.
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    from_rgba(w as usize, h as usize, pixmap.data(), "SVG")
}
