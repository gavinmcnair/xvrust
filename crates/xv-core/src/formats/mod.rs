//! Decoders beyond those in the `image` crate, and the logic that picks one.

mod avif;
mod external;
mod legacy;
pub(crate) mod modern;
mod pages;

use std::io::Read;

use crate::{Error, Rgb, MAX_PIXELS};

/// The result of any decoder.
#[derive(Debug)]
pub(crate) struct Decoded {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Rgb>,
    pub format: &'static str,
    pub greyscale: bool,
}

/// Longest animation or document we will page through.
const MAX_PAGES: u32 = 10_000;

/// Largest size a compressed file may expand to.
const MAX_UNPACKED: u64 = 1 << 29;

fn read_capped(r: impl Read) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    r.take(MAX_UNPACKED + 1).read_to_end(&mut out)?;
    if out.len() as u64 > MAX_UNPACKED {
        return Err(Error::Invalid("compressed file expands too far"));
    }
    Ok(out)
}

/// Undo gzip, bzip2, xz or zstd wrapping, if there is any.
fn unpack(data: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    let out = if data.starts_with(&[0x1f, 0x8b]) {
        read_capped(flate2::read::MultiGzDecoder::new(data))?
    } else if data.starts_with(b"BZh") {
        read_capped(bzip2_rs::DecoderReader::new(data))?
    } else if data.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        // lzma-rs writes rather than reads, so cap the writer.
        let mut out = Capped(Vec::new());
        lzma_rs::xz_decompress(&mut std::io::BufReader::new(data), &mut out)
            .map_err(|_| Error::Invalid("bad or oversized xz data"))?;
        out.0
    } else if data.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        let d = ruzstd::decoding::StreamingDecoder::new(data)
            .map_err(|_| Error::Invalid("bad zstd data"))?;
        read_capped(d)?
    } else {
        return Ok(None);
    };
    Ok(Some(out))
}

struct Capped(Vec<u8>);

impl std::io::Write for Capped {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if (self.0.len() + buf.len()) as u64 > MAX_UNPACKED {
            return Err(std::io::Error::other("too large"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A blank picture of the given size, refusing absurd dimensions.
pub(crate) fn blank(width: usize, height: usize) -> Result<Vec<Rgb>, Error> {
    let n = (width as u64).saturating_mul(height as u64);
    if n == 0 || n > MAX_PIXELS {
        let clamp = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        return Err(Error::BadSize(clamp(width), clamp(height)));
    }
    Ok(vec![[0; 3]; n as usize])
}

/// Decode `data`. `ext` is the lower-case file extension, used only for the
/// few formats that cannot be recognised from their contents.
pub(crate) fn decode(data: &[u8], ext: &str, page: u32) -> Result<(Decoded, u32), Error> {
    if let Some(inner) = unpack(data)? {
        // `picture.xbm.gz`: the extension that matters is the inner one, which
        // the caller has already given us. Only one layer is unwrapped.
        return decode_paged(&inner, ext, page);
    }
    decode_paged(data, ext, page)
}

/// Returns the picture and how many pages or frames the file holds.
fn decode_paged(data: &[u8], ext: &str, page: u32) -> Result<(Decoded, u32), Error> {
    if page > 0 || pages::count(data) > 1 {
        let found = std::panic::catch_unwind(|| pages::decode(data, ext, page));
        return found.unwrap_or(Err(Error::Invalid("the decoder failed on this file")));
    }
    decode_plain(data, ext).map(|d| (d, 1))
}

fn decode_plain(data: &[u8], ext: &str) -> Result<Decoded, Error> {
    // AVIF is decoded here; variants we cannot read, such as tiled grids, fall
    // through to the external tools.
    if matches!(data.get(4..12), Some(b"ftypavif" | b"ftypavis")) {
        let ours = std::panic::catch_unwind(|| avif::decode(data));
        if let Ok(Ok(found)) = ours {
            return Ok(found);
        }
    }
    if let Some(found) = external::try_decode(data, ext) {
        return found;
    }
    // Decoders are safe Rust, so the worst a hostile file can do is panic.
    std::panic::catch_unwind(|| {
        modern::try_decode(data, ext)
            .or_else(|| legacy::try_decode(data, ext))
            .unwrap_or_else(|| modern::with_image_crate(data, ext))
    })
    .unwrap_or(Err(Error::Invalid("the decoder failed on this file")))
}

#[cfg(test)]
mod tests;
