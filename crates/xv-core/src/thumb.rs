//! Small previews, made with as little decoding as the file allows.

use std::io::Cursor;
use std::path::Path;

use image::metadata::Orientation;
use image::{DynamicImage, RgbImage};

use crate::{load_bytes, read, resample, Error, Filter, Image, Region, MAX_PIXELS};

/// The picture in `path`, no larger than `max_w` by `max_h`, never enlarged.
pub fn thumbnail(path: &Path, max_w: u32, max_h: u32) -> Result<Image, Error> {
    let data = read(path)?;
    if data.starts_with(&[0xff, 0xd8]) {
        if let Some(img) = jpeg(&data, max_w, max_h) {
            return Ok(shrink(&img, max_w, max_h));
        }
    }
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let loaded = load_bytes(&data, &extension)?;
    Ok(shrink(&loaded.image, max_w, max_h))
}

fn shrink(img: &Image, max_w: u32, max_h: u32) -> Image {
    let (w, h) = (u64::from(img.width()), u64::from(img.height()));
    let (mw, mh) = (u64::from(max_w.max(1)), u64::from(max_h.max(1)));
    let (tw, th) = if w <= mw && h <= mh {
        return img.clone();
    } else if w * mh > h * mw {
        (mw, (h * mw / w).max(1))
    } else {
        ((w * mh / h).max(1), mh)
    };
    let all = Region {
        x: 0.0,
        y: 0.0,
        w: f64::from(img.width()),
        h: f64::from(img.height()),
    };
    resample(img, all, tw as u32, th as u32, Filter::Smooth)
}

/// The preview cameras store in the EXIF block, if it is big enough and has
/// the same shape as the picture (some are padded with black bars).
fn embedded(exif: &exif::Exif, size: (u16, u16), want: (u32, u32)) -> Option<RgbImage> {
    let number = |tag| exif.get_field(tag, exif::In::THUMBNAIL)?.value.get_uint(0);
    let start = number(exif::Tag::JPEGInterchangeFormat)? as usize;
    let length = number(exif::Tag::JPEGInterchangeFormatLength)? as usize;
    let bytes = exif.buf().get(start..start.checked_add(length)?)?;
    let small = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .ok()?
        .into_rgb8();
    let (w, h) = small.dimensions();
    let big_enough = w >= want.0.min(u32::from(size.0)) || h >= want.1.min(u32::from(size.1));
    let shape = f64::from(w) / f64::from(h.max(1));
    let true_shape = f64::from(size.0) / f64::from(size.1.max(1));
    (big_enough && (shape / true_shape - 1.0).abs() < 0.02).then_some(small)
}

/// A JPEG decoded no larger than needed: the format allows an eighth-size
/// decode for a fraction of the work. `None` means "use the normal path".
fn jpeg(data: &[u8], max_w: u32, max_h: u32) -> Option<Image> {
    let mut decoder = jpeg_decoder::Decoder::new(data);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    if u64::from(info.width) * u64::from(info.height) > MAX_PIXELS {
        return None;
    }
    let exif = exif::Reader::new()
        .read_from_container(&mut Cursor::new(data))
        .ok();
    let orientation = exif
        .as_ref()
        .and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY))
        .and_then(|f| f.value.get_uint(0))
        .and_then(|v| Orientation::from_exif(u8::try_from(v).ok()?));
    // Turned on its side, the limits apply the other way round.
    let turned = matches!(
        orientation,
        Some(
            Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH
        )
    );
    let want = if turned {
        (max_h, max_w)
    } else {
        (max_w, max_h)
    };

    let small = exif
        .as_ref()
        .and_then(|e| embedded(e, (info.width, info.height), want));
    let small = match small {
        Some(s) => s,
        None => {
            let ask = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
            let (w, h) = decoder.scale(ask(want.0), ask(want.1)).ok()?;
            let pixels = decoder.decode().ok()?;
            let (w, h) = (u32::from(w), u32::from(h));
            match decoder.info()?.pixel_format {
                jpeg_decoder::PixelFormat::RGB24 => RgbImage::from_raw(w, h, pixels)?,
                jpeg_decoder::PixelFormat::L8 => {
                    let grey = image::GrayImage::from_raw(w, h, pixels)?;
                    DynamicImage::ImageLuma8(grey).into_rgb8()
                }
                _ => return None,
            }
        }
    };
    let mut out = DynamicImage::ImageRgb8(small);
    if let Some(o) = orientation {
        out.apply_orientation(o);
    }
    let out = out.into_rgb8();
    let mut out = Image::from_fn(out.width(), out.height(), |x, y| out.get_pixel(x, y).0);
    // The profile sits in the headers, which were read above.
    let icc = image::codecs::jpeg::JpegDecoder::new(Cursor::new(data))
        .ok()
        .and_then(|mut d| image::ImageDecoder::icc_profile(&mut d).ok().flatten());
    if let Some(icc) = icc {
        crate::colour::to_srgb(out.pixels_mut(), &icc);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{save, SaveFormat};

    #[test]
    fn thumbnails_fit_their_box_and_keep_their_shape() {
        let dir = std::env::temp_dir().join(format!("xvr-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = Image::from_fn(800, 400, |x, _| [if x < 400 { 250 } else { 5 }; 3]);
        for format in [SaveFormat::Jpeg, SaveFormat::Png] {
            let path = dir.join(format!("a.{}", format.extension()));
            save(&img, &path, format, false).unwrap();
            let t = thumbnail(&path, 100, 100).unwrap();
            assert_eq!((t.width(), t.height()), (100, 50), "{format:?}");
            assert!(t.get(10, 25)[0] > 240 && t.get(90, 25)[0] < 15);
        }
        let grey = dir.join("g.jpg");
        save(&img, &grey, SaveFormat::Jpeg, true).unwrap();
        assert_eq!(thumbnail(&grey, 40, 40).unwrap().width(), 40);
        std::fs::write(dir.join("bad.jpg"), [0xff, 0xd8, 0xff, 0xe0, 0]).unwrap();
        assert!(thumbnail(&dir.join("bad.jpg"), 40, 40).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
