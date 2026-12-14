//! Loading and saving. All decoding goes through memory-safe Rust decoders, with
//! explicit limits so a hostile header cannot make us allocate without bound.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use image::{DynamicImage, ImageFormat};

use crate::{formats, ops, save as writers, Image};

/// Largest image we will decode.
pub const MAX_PIXELS: u64 = 1 << 27;

/// Largest file we will read.
const MAX_FILE: u64 = 1 << 30;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Image(#[from] image::ImageError),
    #[error("not in a recognized format")]
    Unknown,
    #[error("image size out of range ({0}x{1})")]
    BadSize(u32, u32),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("to view {format} files, install the '{package}' package")]
    Missing {
        format: &'static str,
        package: &'static str,
    },
}

/// A decoded file plus what the info window wants to know about it.
#[derive(Debug)]
pub struct Loaded {
    /// Shared, so a cached decode costs nothing to show again.
    pub image: Arc<Image>,
    pub format: &'static str,
    pub greyscale: bool,
    pub file_size: u64,
    /// Which page or animation frame this is, from zero.
    pub page: u32,
    /// How many the file holds; 1 for an ordinary picture.
    pub pages: u32,
}

/// Load an image file. The format is detected from the contents, not the name;
/// the extension only settles the few formats that have no signature.
pub fn load(path: &Path) -> Result<Loaded, Error> {
    load_page(path, 0)
}

/// The whole of a regular file.
pub fn read(path: &Path) -> Result<Vec<u8>, Error> {
    // Refuse FIFOs and devices, which would block or never end.
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(Error::Unknown);
    }
    if meta.len() > MAX_FILE {
        return Err(Error::Invalid("file is too large"));
    }
    Ok(std::fs::read(path)?)
}

/// Load one page or frame of a file, counting from zero.
pub fn load_page(path: &Path, page: u32) -> Result<Loaded, Error> {
    let data = read(path)?;
    let lower = |p: &Path| {
        p.extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
    };
    let mut ext = lower(path).unwrap_or_default();
    // For `picture.xbm.gz` the inner extension is the informative one.
    if matches!(ext.as_str(), "gz" | "bz2" | "xz" | "zst") {
        ext = lower(&path.with_extension("")).unwrap_or_default();
    }
    from_bytes(&data, &ext, page)
}

/// Decode an in-memory file. `extension` is lower case, and may be empty.
pub fn load_bytes(data: &[u8], extension: &str) -> Result<Loaded, Error> {
    from_bytes(data, extension, 0)
}

fn from_bytes(data: &[u8], extension: &str, page: u32) -> Result<Loaded, Error> {
    let (d, pages) = formats::decode(data, extension, page)?;
    Ok(Loaded {
        image: Arc::new(Image {
            width: d.width,
            height: d.height,
            pixels: d.pixels,
        }),
        format: d.format,
        greyscale: d.greyscale,
        file_size: data.len() as u64,
        page,
        pages,
    })
}

/// Formats offered by the save dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFormat {
    Png,
    Jpeg,
    Gif,
    Tiff,
    WebP,
    Bmp,
    Ppm,
    Targa,
    Qoi,
    PostScript,
    Xbm,
    Xpm,
    Pm,
    Sun,
    Fits,
    Sgi,
    Pcx,
}

impl SaveFormat {
    pub const ALL: [SaveFormat; 17] = [
        Self::Png,
        Self::Jpeg,
        Self::Gif,
        Self::Tiff,
        Self::WebP,
        Self::Bmp,
        Self::Ppm,
        Self::Targa,
        Self::Qoi,
        Self::PostScript,
        Self::Xbm,
        Self::Xpm,
        Self::Pm,
        Self::Sun,
        Self::Fits,
        Self::Sgi,
        Self::Pcx,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::Tiff => "TIFF",
            Self::WebP => "WebP",
            Self::Bmp => "BMP",
            Self::Ppm => "PGM/PPM",
            Self::Targa => "Targa",
            Self::Qoi => "QOI",
            Self::PostScript => "PostScript",
            Self::Xbm => "X11 Bitmap",
            Self::Xpm => "XPM",
            Self::Pm => "PM",
            Self::Sun => "Sun Raster",
            Self::Fits => "FITS",
            Self::Sgi => "IRIS (SGI)",
            Self::Pcx => "PCX",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Tiff => "tif",
            Self::WebP => "webp",
            Self::Bmp => "bmp",
            Self::Ppm => "ppm",
            Self::Targa => "tga",
            Self::Qoi => "qoi",
            Self::PostScript => "ps",
            Self::Xbm => "xbm",
            Self::Xpm => "xpm",
            Self::Pm => "pm",
            Self::Sun => "ras",
            Self::Fits => "fits",
            Self::Sgi => "sgi",
            Self::Pcx => "pcx",
        }
    }

    /// The `image` crate's encoder for this format, if it has one.
    fn image_format(self) -> Option<ImageFormat> {
        Some(match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Gif => ImageFormat::Gif,
            Self::Tiff => ImageFormat::Tiff,
            Self::WebP => ImageFormat::WebP,
            Self::Bmp => ImageFormat::Bmp,
            Self::Ppm => ImageFormat::Pnm,
            Self::Targa => ImageFormat::Tga,
            Self::Qoi => ImageFormat::Qoi,
            _ => return None,
        })
    }
}

/// A C identifier made from the file name, for XBM and XPM.
fn identifier(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        name
    } else {
        format!("image_{name}")
    }
}

/// Encode `img` and write it to `path`. The file is encoded in memory first so
/// an encoder failure never leaves a truncated file behind.
pub fn save(img: &Image, path: &Path, format: SaveFormat, greyscale: bool) -> Result<u64, Error> {
    let buf = match format.image_format() {
        Some(f) => encode(img, f, greyscale)?,
        None => {
            let grey_copy;
            let img = if greyscale {
                grey_copy = ops::greyscale(img);
                &grey_copy
            } else {
                img
            };
            let too_big = Error::BadSize(img.width, img.height);
            match format {
                SaveFormat::PostScript => writers::postscript(img, greyscale),
                SaveFormat::Xbm => writers::xbm(img, &identifier(path)),
                SaveFormat::Xpm => writers::xpm(img, &identifier(path)),
                SaveFormat::Pm => writers::pm(img, greyscale),
                SaveFormat::Sun => writers::sun(img, greyscale),
                SaveFormat::Fits => writers::fits(img),
                SaveFormat::Sgi => writers::sgi(img, greyscale).ok_or(too_big)?,
                SaveFormat::Pcx => writers::pcx(img, greyscale).ok_or(too_big)?,
                _ => return Err(Error::Unknown),
            }
        }
    };
    std::fs::write(path, &buf)?;
    Ok(buf.len() as u64)
}

fn encode(img: &Image, format: ImageFormat, greyscale: bool) -> Result<Vec<u8>, Error> {
    let rgb = image::RgbImage::from_raw(img.width, img.height, img.pixels.as_flattened().to_vec())
        .ok_or(Error::BadSize(img.width, img.height))?;
    let mut out = DynamicImage::ImageRgb8(rgb);
    if greyscale {
        out = DynamicImage::ImageLuma8(out.into_luma8());
    }
    match format {
        // These encoders only take colour input.
        ImageFormat::Gif => out = DynamicImage::ImageRgba8(out.into_rgba8()),
        ImageFormat::WebP | ImageFormat::Qoi => out = DynamicImage::ImageRgb8(out.into_rgb8()),
        _ => {}
    }
    let mut buf = Cursor::new(Vec::new());
    out.write_to(&mut buf, format)?;
    Ok(buf.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_save_format_round_trips_dimensions() {
        let img = Image::from_fn(7, 5, |x, y| [(x * 30) as u8, (y * 50) as u8, 9]);
        let dir = std::env::temp_dir().join(format!("xvr-io-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in SaveFormat::ALL {
            // Reading PostScript back needs ghostscript.
            if f == SaveFormat::PostScript {
                continue;
            }
            for grey in [false, true] {
                let path = dir.join(format!("t.{}", f.extension()));
                save(&img, &path, f, grey).unwrap_or_else(|e| panic!("{f:?}: {e}"));
                let back = load(&path).unwrap_or_else(|e| panic!("{f:?}: {e}"));
                assert_eq!((back.image.width(), back.image.height()), (7, 5), "{f:?}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn garbage_and_truncated_input_is_an_error_not_a_crash() {
        assert!(load_bytes(b"", "").is_err());
        assert!(load_bytes(b"hello world", "").is_err());
        assert!(load_bytes(b"\x89PNG\r\n\x1a\n\0\0", "").is_err());
        assert!(load_bytes(b"GIF89a\xff\xff\xff\xff", "").is_err());
    }

    #[test]
    fn absurd_dimensions_are_rejected() {
        assert!(load_bytes(b"P6\n100000 100000\n255\n", "").is_err());
    }
}
