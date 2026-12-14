//! Animated GIF, PNG and WebP, decoded to a list of frames.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{AnimationDecoder, Frames, ImageDecoder, Limits};

use crate::formats::modern::from_rgba;
use crate::{read, Error, Image, MAX_PIXELS};

/// Longest animation held in memory.
const MAX_FRAMES: usize = 2000;
const MAX_BYTES: usize = 384 << 20;

/// One frame and how long to show it.
pub type AnimationFrame = (Arc<Image>, Duration);

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    limits
}

fn collect(frames: Frames) -> Result<Option<Vec<AnimationFrame>>, Error> {
    let mut out: Vec<AnimationFrame> = Vec::new();
    let mut bytes = 0;
    for frame in frames {
        // A damaged tail still leaves the frames before it playable.
        let Ok(frame) = frame else { break };
        let (ms, over) = frame.delay().numer_denom_ms();
        let ms = u64::from(ms / over.max(1));
        // As browsers do: "as fast as possible" means a tenth of a second.
        let delay = Duration::from_millis(if ms < 20 { 100 } else { ms });
        let buffer = frame.into_buffer();
        let (w, h) = (buffer.width() as usize, buffer.height() as usize);
        bytes += w * h * 3;
        if out.len() >= MAX_FRAMES || bytes > MAX_BYTES {
            return Ok(None);
        }
        let d = from_rgba(w, h, buffer.as_raw(), "")?;
        let image = Image::from_fn(d.width, d.height, |x, y| {
            d.pixels[y as usize * w + x as usize]
        });
        out.push((Arc::new(image), delay));
    }
    Ok((out.len() > 1).then_some(out))
}

/// The frames of an animation, or `None` for a still picture or one too long
/// to hold.
pub fn animation(path: &Path) -> Result<Option<Vec<AnimationFrame>>, Error> {
    let data = read(path)?;
    let source = Cursor::new(&data[..]);
    if data.starts_with(b"GIF8") {
        let mut d = GifDecoder::new(source)?;
        d.set_limits(limits())?;
        collect(d.into_frames())
    } else if data.starts_with(b"\x89PNG") {
        let d = PngDecoder::with_limits(source, limits())?;
        if !d.is_apng()? {
            return Ok(None);
        }
        collect(d.apng()?.into_frames())
    } else if data.get(8..12) == Some(b"WEBP") {
        let mut d = WebPDecoder::new(source)?;
        if !d.has_animation() {
            return Ok(None);
        }
        d.set_limits(limits())?;
        collect(d.into_frames())
    } else {
        Ok(None)
    }
}
