//! Files holding more than one picture: GIF animations, TIFF and PDF pages.

use std::io::Cursor;

use image::{AnimationDecoder, ImageDecoder, Limits};

use super::{modern, Decoded, MAX_PAGES};
use crate::{Error, MAX_PIXELS};

fn u16_at(d: &[u8], at: usize, big: bool) -> Option<u16> {
    let b = [*d.get(at)?, *d.get(at + 1)?];
    Some(if big {
        u16::from_be_bytes(b)
    } else {
        u16::from_le_bytes(b)
    })
}

fn u32_at(d: &[u8], at: usize, big: bool) -> Option<u32> {
    let b: [u8; 4] = d.get(at..at + 4)?.try_into().ok()?;
    Some(if big {
        u32::from_be_bytes(b)
    } else {
        u32::from_le_bytes(b)
    })
}

/// Byte order of a classic TIFF, if this is one.
fn tiff_order(d: &[u8]) -> Option<bool> {
    match d.get(..4)? {
        b"II*\0" => Some(false),
        b"MM\0*" => Some(true),
        _ => None,
    }
}

/// The offsets of each page's directory.
fn tiff_pages(d: &[u8], big: bool) -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = u32_at(d, 4, big).unwrap_or(0);
    while at != 0 && out.len() < MAX_PAGES as usize && !out.contains(&at) {
        let Some(entries) = u16_at(d, at as usize, big) else {
            break;
        };
        out.push(at);
        at = u32_at(d, at as usize + 2 + usize::from(entries) * 12, big).unwrap_or(0);
    }
    out
}

/// Count images by walking the GIF's blocks, without decompressing anything.
fn gif_frames(d: &[u8]) -> u32 {
    let table = |flags: u8| {
        if flags & 0x80 != 0 {
            3 << ((flags & 7) + 1)
        } else {
            0
        }
    };
    let skip_blocks = |mut at: usize| {
        while let Some(&n) = d.get(at) {
            at += 1 + usize::from(n);
            if n == 0 {
                break;
            }
        }
        at
    };
    let Some(&flags) = d.get(10) else { return 0 };
    let mut at = 13 + table(flags);
    let mut frames = 0;
    while frames < MAX_PAGES {
        match d.get(at) {
            Some(0x21) => at = skip_blocks(at + 2),
            Some(0x2c) => {
                let Some(&flags) = d.get(at + 9) else { break };
                frames += 1;
                at = skip_blocks(at + 10 + table(flags) + 1);
            }
            _ => break,
        }
    }
    frames
}

pub(super) fn count(data: &[u8]) -> u32 {
    if data.starts_with(b"GIF8") {
        gif_frames(data)
    } else if let Some(big) = tiff_order(data) {
        tiff_pages(data, big).len() as u32
    } else if data.starts_with(b"%PDF-") {
        std::panic::catch_unwind(|| {
            modern::open_pdf(data).map_or(0, |d| d.pages().len().min(MAX_PAGES as usize) as u32)
        })
        .unwrap_or(0)
    } else {
        1
    }
}

pub(super) fn decode(data: &[u8], ext: &str, page: u32) -> Result<(Decoded, u32), Error> {
    let total = count(data);
    if page >= total {
        return Err(Error::Invalid("no such page"));
    }
    let decoded = if data.starts_with(b"GIF8") {
        gif_frame(data, page)?
    } else if let Some(big) = tiff_order(data) {
        // Point the header at the wanted page and decode as usual.
        let offset = tiff_pages(data, big)[page as usize];
        let mut patched = data.to_vec();
        let bytes = if big {
            offset.to_be_bytes()
        } else {
            offset.to_le_bytes()
        };
        patched
            .get_mut(4..8)
            .ok_or(Error::Unknown)?
            .copy_from_slice(&bytes);
        modern::with_image_crate(&patched, ext)?
    } else {
        modern::pdf_page(data, page as usize)?
    };
    Ok((decoded, total))
}

fn gif_frame(data: &[u8], page: u32) -> Result<Decoded, Error> {
    let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(data))?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    decoder.set_limits(limits)?;
    let frame = decoder
        .into_frames()
        .nth(page as usize)
        .ok_or(Error::Invalid("no such frame"))??;
    let buffer = frame.into_buffer();
    let (w, h) = (buffer.width() as usize, buffer.height() as usize);
    modern::from_rgba(w, h, buffer.as_raw(), "GIF")
}
