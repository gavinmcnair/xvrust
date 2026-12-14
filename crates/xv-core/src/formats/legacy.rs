//! The older formats XV reads, decoded from scratch. Every read is bounds
//! checked and every size is checked before memory is allocated.

use std::collections::HashMap;

use super::{blank, Decoded};
use crate::{Error, Rgb};

type Out = Result<Decoded, Error>;

pub(super) fn try_decode(data: &[u8], ext: &str) -> Option<Out> {
    let text = data.trim_ascii_start();
    Some(if data.starts_with(b"8BPS") {
        psd(data)
    } else if data.starts_with(&[0x59, 0xa6, 0x6a, 0x95]) {
        sun_raster(data)
    } else if data.starts_with(&[0x01, 0xda]) {
        sgi(data)
    } else if data.starts_with(b"FORM") && matches!(data.get(8..12), Some(b"ILBM" | b"PBM ")) {
        iff(data)
    } else if data.starts_with(b"SIMPLE  =") {
        fits(data)
    } else if data.starts_with(b"/* XPM */") || (ext == "xpm" && text.starts_with(b"/*")) {
        xpm(data)
    } else if text.starts_with(b"#define") || (ext == "xbm" && text.starts_with(b"/*")) {
        xbm(data)
    } else if data.starts_with(b"VIEW") || data.starts_with(b"WEIV") {
        pm(data)
    } else if data.starts_with(&[0x52, 0xcc]) {
        utah_rle(data)
    } else if data.first() == Some(&0x0a)
        && matches!(data.get(1), Some(0 | 2 | 3 | 4 | 5))
        && data.get(2) == Some(&1)
    {
        pcx(data)
    } else if data.starts_with(b"LBLSIZE=") || data.starts_with(b"PDS_VERSION_ID") {
        planetary(data)
    } else if matches!(ext, "g3" | "fax") {
        fax(data)
    } else if matches!(ext, "hips" | "hip") {
        hips(data)
    } else if ext == "wbmp" {
        wbmp(data)
    } else if ext == "mac" || ext == "pntg" || data.get(65..69) == Some(b"PNTG") {
        macpaint(data)
    } else if ext == "scr" && data.len() == 6912 {
        zx_screen(data)
    } else {
        return None;
    })
}

fn short() -> Error {
    Error::Invalid("file is truncated or corrupt")
}

/// A checked reader over the file.
struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8], at: usize) -> Self {
        Self { data, at }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(n).ok_or_else(short)?;
        let out = self.data.get(self.at..end).ok_or_else(short)?;
        self.at = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn be16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_be_bytes([self.u8()?, self.u8()?]))
    }

    fn le16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes([self.u8()?, self.u8()?]))
    }

    fn be32(&mut self) -> Result<u32, Error> {
        Ok(u32::from(self.be16()?) << 16 | u32::from(self.be16()?))
    }

    fn done(&self) -> bool {
        self.at >= self.data.len()
    }
}

fn picture(width: usize, height: usize, pixels: Vec<Rgb>, format: &'static str) -> Out {
    Ok(Decoded {
        width: width as u32,
        height: height as u32,
        greyscale: pixels.iter().all(|p| p[0] == p[1] && p[1] == p[2]),
        pixels,
        format,
    })
}

/// Bit `n` of a row packed most significant bit first.
fn msb(row: &[u8], n: usize) -> u8 {
    row.get(n / 8).map_or(0, |b| b >> (7 - n % 8) & 1)
}

fn ink(on: bool) -> Rgb {
    if on {
        [0; 3]
    } else {
        [255; 3]
    }
}

/// X11 colour names that turn up in icons, and `#rgb` forms.
fn x_colour(name: &str) -> Option<Rgb> {
    if let Some(hex) = name.strip_prefix('#') {
        let n = hex.len() / 3;
        if !(1..=4).contains(&n) || hex.len() != n * 3 || !hex.is_ascii() {
            return None;
        }
        let part = |i: usize| {
            let v = u32::from_str_radix(&hex[i * n..(i + 1) * n], 16).ok()?;
            Some(if n == 1 {
                (v * 17) as u8
            } else {
                (v >> (4 * (n - 2))) as u8
            })
        };
        return Some([part(0)?, part(1)?, part(2)?]);
    }
    let name = name.to_ascii_lowercase().replace(' ', "");
    for prefix in ["gray", "grey"] {
        if let Some(level) = name.strip_prefix(prefix) {
            if level.is_empty() {
                return Some([190; 3]);
            }
            let v: u32 = level.parse().ok()?;
            return (v <= 100).then(|| [((v * 255 + 50) / 100) as u8; 3]);
        }
    }
    Some(match name.as_str() {
        "black" | "none" => [0; 3],
        "white" => [255; 3],
        "red" => [255, 0, 0],
        "green" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "cyan" => [0, 255, 255],
        "magenta" => [255, 0, 255],
        "orange" => [255, 165, 0],
        "brown" => [165, 42, 42],
        "pink" => [255, 192, 203],
        "purple" => [160, 32, 240],
        "navy" | "navyblue" => [0, 0, 128],
        "darkgreen" => [0, 100, 0],
        "darkred" => [139, 0, 0],
        "darkblue" => [0, 0, 139],
        "lightgray" | "lightgrey" => [211; 3],
        "darkgray" | "darkgrey" => [169; 3],
        "maroon" => [176, 48, 96],
        "gold" => [255, 215, 0],
        _ => return None,
    })
}

fn xbm(data: &[u8]) -> Out {
    let text = String::from_utf8_lossy(data);
    let define = |suffix: &str| {
        text.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            (words.next()? == "#define" && words.next()?.ends_with(suffix))
                .then(|| words.next()?.parse::<usize>().ok())?
        })
    };
    let (w, h) = (
        define("width").ok_or_else(short)?,
        define("height").ok_or_else(short)?,
    );
    let mut pixels = blank(w, h)?;
    let body = text.split_once('{').ok_or_else(short)?.1;
    let body = body.split('}').next().unwrap_or(body);
    // The X10 variant stores 16-bit words instead of bytes.
    let words = text
        .split('{')
        .next()
        .is_some_and(|head| head.contains("short"));
    let size = if words { 16 } else { 8 };
    let stride = w.div_ceil(size);
    let mut values = body
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let hex = s.trim_start_matches("0x").trim_start_matches("0X");
            u32::from_str_radix(hex, 16).map_err(|_| short())
        });
    for row in pixels.chunks_exact_mut(w) {
        let mut line = Vec::new();
        for _ in 0..stride {
            line.push(values.next().ok_or_else(short)??);
        }
        for (x, p) in row.iter_mut().enumerate() {
            *p = ink(line[x / size] >> (x % size) & 1 == 1);
        }
    }
    picture(w, h, pixels, "XBM")
}

fn xpm(data: &[u8]) -> Out {
    // The picture is the sequence of quoted strings in the C source.
    let mut strings = data.split(|&b| b == b'"').skip(1).step_by(2);
    let mut header = std::str::from_utf8(strings.next().ok_or_else(short)?)
        .map_err(|_| short())?
        .split_whitespace()
        .map(|v| v.parse::<usize>().map_err(|_| short()));
    let mut next = || header.next().ok_or_else(short)?;
    let (w, h, colours, chars) = (next()?, next()?, next()?, next()?);
    if colours > 1 << 20 || !(1..=8).contains(&chars) {
        return Err(Error::Invalid("unreasonable XPM header"));
    }
    let mut pixels = blank(w, h)?;
    let mut table = HashMap::new();
    for _ in 0..colours {
        let line = strings.next().ok_or_else(short)?;
        let key = line.get(..chars).ok_or_else(short)?;
        let rest = String::from_utf8_lossy(&line[chars..]);
        let words: Vec<&str> = rest.split_whitespace().collect();
        // Each visual is a tag followed by a colour that may contain spaces.
        let tags = ["c", "g", "g4", "m", "s"];
        let value = |tag: &str| {
            let start = words.iter().position(|&x| x == tag)? + 1;
            let len = words[start..]
                .iter()
                .position(|x| tags.contains(x))
                .unwrap_or(words.len() - start);
            x_colour(&words[start..start + len].join(" "))
        };
        let colour = ["c", "g", "g4", "m"].iter().find_map(|t| value(t));
        table.insert(key, colour.unwrap_or([128; 3]));
    }
    for row in pixels.chunks_exact_mut(w) {
        let line = strings.next().ok_or_else(short)?;
        for (x, p) in row.iter_mut().enumerate() {
            let key = line.get(x * chars..(x + 1) * chars).ok_or_else(short)?;
            *p = *table.get(key).ok_or_else(short)?;
        }
    }
    picture(w, h, pixels, "XPM")
}

/// PCX and Sun run lengths share the idea; this is PCX's.
fn pcx_unpack(c: &mut Cursor, len: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    while out.len() < len {
        let b = c.u8()?;
        let (n, v) = if b >= 0xc0 {
            (usize::from(b & 0x3f), c.u8()?)
        } else {
            (1, b)
        };
        out.resize(out.len() + n, v);
    }
    out.truncate(len);
    Ok(out)
}

fn pcx(data: &[u8]) -> Out {
    let mut c = Cursor::new(data, 3);
    let bits = usize::from(c.u8()?);
    let (x0, y0, x1, y1) = (c.le16()?, c.le16()?, c.le16()?, c.le16()?);
    let w = usize::from(x1.checked_sub(x0).ok_or_else(short)?) + 1;
    let h = usize::from(y1.checked_sub(y0).ok_or_else(short)?) + 1;
    c.at = 65;
    let planes = usize::from(c.u8()?);
    let stride = usize::from(c.le16()?);
    let mut pixels = blank(w, h)?;
    if !matches!((bits, planes), (1, 1..=4) | (2 | 4 | 8, 1) | (8, 3 | 4))
        || stride < (w * bits).div_ceil(8)
    {
        return Err(Error::Invalid("unsupported PCX layout"));
    }
    let header = data.get(16..64).ok_or_else(short)?;
    let mut palette: Vec<Rgb> = header.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect();
    if bits == 1 && planes == 1 {
        palette = vec![[0; 3], [255; 3]];
    }
    if bits == 8 && planes == 1 {
        // A 256-colour palette trails the file; without one it is greyscale.
        let tail = data.len().checked_sub(769).filter(|&i| data[i] == 0x0c);
        palette = match tail {
            Some(i) => data[i + 1..]
                .chunks_exact(3)
                .map(|p| [p[0], p[1], p[2]])
                .collect(),
            None => (0..=255).map(|v| [v; 3]).collect(),
        };
    }
    c.at = 128;
    let total = stride
        .checked_mul(planes)
        .and_then(|n| n.checked_mul(h))
        .filter(|&n| n <= pixels.len().saturating_mul(4) + (1 << 20))
        .ok_or_else(short)?;
    let raw = pcx_unpack(&mut c, total)?;
    for (row, line) in pixels
        .chunks_exact_mut(w)
        .zip(raw.chunks_exact(stride * planes))
    {
        for (x, p) in row.iter_mut().enumerate() {
            *p = if bits == 8 && planes >= 3 {
                [line[x], line[stride + x], line[2 * stride + x]]
            } else {
                let mut index = 0;
                for plane in 0..planes {
                    let line = &line[plane * stride..][..stride];
                    let at = x * bits;
                    let v = usize::from(line[at / 8]) >> (8 - bits - at % 8) & ((1 << bits) - 1);
                    index |= v << (plane * bits);
                }
                palette.get(index).copied().unwrap_or([0; 3])
            };
        }
    }
    picture(w, h, pixels, "PCX")
}

/// The flattened picture in a Photoshop file (PSD or the large PSB).
fn psd(data: &[u8]) -> Out {
    let mut c = Cursor::new(data, 4);
    let big = c.be16()? == 2;
    c.take(6)?;
    let channels = usize::from(c.be16()?);
    let (h, w) = (c.be32()? as usize, c.be32()? as usize);
    let (depth, mode) = (usize::from(c.be16()?), c.be16()?);
    let mut pixels = blank(w, h)?;
    let used = match mode {
        0 | 1 | 2 | 8 => 1,
        3 => 3,
        4 => 4,
        _ => return Err(Error::Invalid("unsupported PSD colour mode")),
    };
    if !matches!(depth, 1 | 8 | 16) || channels < used || channels > 56 {
        return Err(Error::Invalid("unsupported PSD layout"));
    }
    let len = c.be32()? as usize;
    let palette = c.take(len)?;
    let len = c.be32()? as usize;
    c.take(len)?;
    // Layers and masks; their length is 64 bits in the large format.
    if big && c.be32()? != 0 {
        return Err(short());
    }
    let len = c.be32()? as usize;
    c.take(len)?;
    let packed = match c.be16()? {
        0 => false,
        1 => true,
        _ => return Err(Error::Invalid("unsupported PSD compression")),
    };
    let row = (w * depth).div_ceil(8);
    if packed {
        // A table of row lengths, which the row data itself makes redundant.
        c.take(channels * h * if big { 4 } else { 2 })?;
    }
    let mut planes = Vec::new();
    for _ in 0..used {
        // Don't trust the header for more than the file can hold.
        let mut plane = Vec::new();
        for _ in 0..h {
            if packed {
                plane.extend(packbits(&mut c, row)?);
            } else {
                plane.extend_from_slice(c.take(row)?);
            }
        }
        planes.push(plane);
    }
    for (i, p) in pixels.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let at = |n: usize| match depth {
            1 => 255 * (1 - msb(&planes[n][y * row..][..row], x)),
            8 => planes[n][y * row + x],
            // Big-endian, so the first byte is the significant one.
            _ => planes[n][y * row + x * 2],
        };
        *p = match mode {
            2 => {
                let v = usize::from(at(0));
                let entry = |k: usize| palette.get(k * 256 + v).copied().unwrap_or(0);
                [entry(0), entry(1), entry(2)]
            }
            3 => [at(0), at(1), at(2)],
            4 => {
                // Stored inverted: 255 means no ink.
                let k = u32::from(at(3));
                [at(0), at(1), at(2)].map(|v| (u32::from(v) * k / 255) as u8)
            }
            _ => [at(0); 3],
        };
    }
    picture(w, h, pixels, "Photoshop")
}

fn sun_raster(data: &[u8]) -> Out {
    let mut c = Cursor::new(data, 4);
    let (w, h, depth) = (c.be32()? as usize, c.be32()? as usize, c.be32()? as usize);
    let (_length, kind, map_type, map_len) = (c.be32()?, c.be32()?, c.be32()?, c.be32()? as usize);
    let mut pixels = blank(w, h)?;
    if !matches!(depth, 1 | 8 | 24 | 32) || kind > 3 {
        return Err(Error::Invalid("unsupported Sun raster"));
    }
    let map = c.take(map_len)?;
    let palette: Vec<Rgb> = if map_type == 1 && map_len >= 3 {
        let n = map_len / 3;
        (0..n)
            .map(|i| [map[i], map[n + i], map[2 * n + i]])
            .collect()
    } else {
        Vec::new()
    };
    // Rows are padded to 16 bits.
    let stride = w
        .checked_mul(depth)
        .map(|bits| bits.div_ceil(16) * 2)
        .ok_or_else(short)?;
    let total = stride.checked_mul(h).ok_or_else(short)?;
    let raw = if kind == 2 {
        let mut out = Vec::new();
        while out.len() < total {
            let b = c.u8()?;
            if b != 0x80 {
                out.push(b);
                continue;
            }
            match c.u8()? {
                0 => out.push(0x80),
                n => {
                    let v = c.u8()?;
                    out.resize(out.len() + usize::from(n) + 1, v);
                }
            }
        }
        out
    } else {
        c.take(total)?.to_vec()
    };
    for (row, line) in pixels.chunks_exact_mut(w).zip(raw.chunks_exact(stride)) {
        for (x, p) in row.iter_mut().enumerate() {
            *p = match depth {
                1 | 8 => {
                    let i = if depth == 1 { msb(line, x) } else { line[x] };
                    match palette.get(usize::from(i)) {
                        Some(&colour) => colour,
                        None if depth == 1 => ink(i == 1),
                        None => [i; 3],
                    }
                }
                _ => {
                    let at = x * depth / 8 + usize::from(depth == 32);
                    let [a, b, d] = [line[at], line[at + 1], line[at + 2]];
                    // Type 3 is RGB; the others are BGR.
                    if kind == 3 {
                        [a, b, d]
                    } else {
                        [d, b, a]
                    }
                }
            };
        }
    }
    picture(w, h, pixels, "Sun raster")
}

fn sgi(data: &[u8]) -> Out {
    let mut c = Cursor::new(data, 2);
    let (storage, bytes) = (c.u8()?, usize::from(c.u8()?));
    let dimension = c.be16()?;
    let w = usize::from(c.be16()?);
    let h = usize::from(c.be16()?);
    let z = usize::from(c.be16()?);
    let (h, z) = match dimension {
        1 => (1, 1),
        2 => (h, 1),
        _ => (h, z),
    };
    let mut pixels = blank(w, h)?;
    if storage > 1 || !matches!(bytes, 1 | 2) || z == 0 {
        return Err(Error::Invalid("unsupported SGI image"));
    }
    // Only the first three channels are shown.
    let used = if z >= 3 { 3 } else { 1 };
    for channel in 0..used {
        for y in 0..h {
            let mut row = Vec::new();
            if storage == 0 {
                let at = 512 + (channel * h + y) * w * bytes;
                let raw = Cursor::new(data, at).take(w * bytes)?;
                row.extend(raw.chunks_exact(bytes).map(|s| s[0]));
            } else {
                let entry = 512 + (channel * h + y) * 4;
                let start = Cursor::new(data, entry).be32()? as usize;
                let mut run = Cursor::new(data, start);
                while row.len() < w {
                    // Each code is one sample wide; its low byte holds the count.
                    let code = *run.take(bytes)?.last().ok_or_else(short)?;
                    let n = usize::from(code & 0x7f);
                    if n == 0 {
                        break;
                    }
                    if code & 0x80 != 0 {
                        for _ in 0..n {
                            row.push(run.take(bytes)?[0]);
                        }
                    } else {
                        let v = run.take(bytes)?[0];
                        row.resize(row.len() + n, v);
                    }
                }
            }
            row.resize(w, 0);
            // Rows are stored bottom to top.
            let line = &mut pixels[(h - 1 - y) * w..][..w];
            for (p, v) in line.iter_mut().zip(row) {
                if used == 1 {
                    *p = [v; 3];
                } else {
                    p[channel] = v;
                }
            }
        }
    }
    picture(w, h, pixels, "SGI")
}

/// Apple/Amiga PackBits, decoding exactly `len` bytes.
fn packbits(c: &mut Cursor, len: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    while out.len() < len {
        let n = c.u8()? as i8;
        if n >= 0 {
            out.extend_from_slice(c.take(n as usize + 1)?);
        } else if n != -128 {
            let v = c.u8()?;
            out.resize(out.len() + 1 + usize::from(n.unsigned_abs()), v);
        }
    }
    out.truncate(len);
    Ok(out)
}

fn iff(data: &[u8]) -> Out {
    let chunky = data.get(8..12) == Some(b"PBM ");
    let mut c = Cursor::new(data, 12);
    let (mut header, mut map, mut body) = (None, Vec::new(), None);
    let mut mode = 0;
    while !c.done() && body.is_none() {
        let id = c.take(4)?;
        let len = c.be32()? as usize;
        let chunk = c.take(len.min(data.len() - c.at))?;
        match id {
            b"BMHD" => header = Some(chunk),
            b"CMAP" => map = chunk.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect(),
            b"CAMG" => mode = Cursor::new(chunk, 0).be32()?,
            b"BODY" => body = Some(chunk),
            _ => {}
        }
        c.at += len & 1;
    }
    let mut hd = Cursor::new(header.ok_or_else(short)?, 0);
    let (w, h) = (usize::from(hd.be16()?), usize::from(hd.be16()?));
    hd.take(4)?;
    let (planes, masking, packed) = (usize::from(hd.u8()?), hd.u8()?, hd.u8()?);
    let mut pixels = blank(w, h)?;
    if !matches!(planes, 1..=8 | 24 | 32) || packed > 1 {
        return Err(Error::Invalid("unsupported IFF image"));
    }
    let ham = mode & 0x800 != 0 && matches!(planes, 6 | 8);
    let half_brite = mode & 0x80 != 0 && planes == 6;
    if map.is_empty() && planes <= 8 {
        let top = (1usize << planes) - 1;
        map = (0..=top).map(|i| [(i * 255 / top) as u8; 3]).collect();
    }
    if half_brite {
        map.resize(32, [0; 3]);
        let dim: Vec<Rgb> = map.iter().map(|p| p.map(|v| v / 2)).collect();
        map.extend(dim);
    }
    let (stride, per_row) = if chunky {
        (w + (w & 1), 1)
    } else {
        (w.div_ceil(16) * 2, planes + usize::from(masking == 1))
    };
    let mut src = Cursor::new(body.ok_or_else(short)?, 0);
    for row in pixels.chunks_exact_mut(w) {
        let len = stride * per_row;
        let line = if packed == 1 {
            packbits(&mut src, len)?
        } else {
            src.take(len)?.to_vec()
        };
        let mut last: Rgb = map.first().copied().unwrap_or([0; 3]);
        for (x, p) in row.iter_mut().enumerate() {
            let mut v = 0u32;
            if chunky {
                v = u32::from(line[x]);
            } else {
                for plane in 0..planes {
                    v |= u32::from(msb(&line[plane * stride..][..stride], x)) << plane;
                }
            }
            *p = if planes >= 24 {
                [v as u8, (v >> 8) as u8, (v >> 16) as u8]
            } else if ham {
                let low = planes - 2;
                let value = v & ((1 << low) - 1);
                let level = (value << (8 - low) | value >> (2 * low).saturating_sub(8)) as u8;
                last = match v >> low {
                    0 => map.get(value as usize).copied().unwrap_or([0; 3]),
                    1 => [last[0], last[1], level],
                    2 => [level, last[1], last[2]],
                    _ => [last[0], level, last[2]],
                };
                last
            } else {
                map.get(v as usize).copied().unwrap_or([0; 3])
            };
        }
    }
    picture(w, h, pixels, "IFF ILBM")
}

fn fits(data: &[u8]) -> Out {
    let mut values = HashMap::new();
    let mut end = None;
    for (i, card) in data.chunks_exact(80).enumerate().take(36 * 64) {
        let key = String::from_utf8_lossy(&card[..8]).trim().to_owned();
        if key == "END" {
            end = Some((i + 1) * 80);
            break;
        }
        if &card[8..10] == b"= " {
            let text = String::from_utf8_lossy(&card[10..]);
            let value = text.split('/').next().unwrap_or("").trim().to_owned();
            values.insert(key, value);
        }
    }
    let number = |k: &str| values.get(k).and_then(|v| v.parse::<f64>().ok());
    // The header is padded to a whole number of 2880-byte blocks.
    let start = end.ok_or_else(short)?.div_ceil(2880) * 2880;
    let bitpix = number("BITPIX").ok_or_else(short)? as i32;
    let axes = number("NAXIS").ok_or_else(short)?;
    let w = number("NAXIS1").ok_or_else(short)? as usize;
    let h = if axes >= 2.0 {
        number("NAXIS2").ok_or_else(short)? as usize
    } else {
        1
    };
    let mut pixels = blank(w, h)?;
    if !matches!(bitpix, 8 | 16 | 32 | -32 | -64) || axes < 1.0 {
        return Err(Error::Invalid("unsupported FITS data"));
    }
    let size = bitpix.unsigned_abs() as usize / 8;
    let raw = Cursor::new(data, start).take(pixels.len() * size)?;
    let (zero, scale) = (
        number("BZERO").unwrap_or(0.0),
        number("BSCALE").unwrap_or(1.0),
    );
    let samples: Vec<f64> = raw
        .chunks_exact(size)
        .map(|b| {
            let mut a = [0; 8];
            a[..size].copy_from_slice(b);
            let v = match bitpix {
                8 => f64::from(b[0]),
                16 => f64::from(i16::from_be_bytes([b[0], b[1]])),
                32 => f64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])),
                -32 => f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]])),
                _ => f64::from_be_bytes(a),
            };
            v * scale + zero
        })
        .collect();
    // Stretch the data to the visible range.
    let finite = samples.iter().copied().filter(|v| v.is_finite());
    let (lo, hi) = finite.fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let range = if hi > lo { hi - lo } else { 1.0 };
    for (y, row) in samples.chunks_exact(w).enumerate() {
        for (x, &v) in row.iter().enumerate() {
            let level = ((v - lo) / range * 255.0).round().clamp(0.0, 255.0) as u8;
            // FITS rows run bottom to top.
            pixels[(h - 1 - y) * w + x] = [level; 3];
        }
    }
    picture(w, h, pixels, "FITS")
}

/// XV's own "PM" format.
fn pm(data: &[u8]) -> Out {
    let swapped = data.starts_with(b"WEIV");
    let mut c = Cursor::new(data, 4);
    let mut word = || -> Result<i32, Error> {
        let v = c.be32()?;
        Ok(if swapped { v.swap_bytes() } else { v } as i32)
    };
    let (np, h, w, nband, form, comment) = (word()?, word()?, word()?, word()?, word()?, word()?);
    let (np, w, h) = (
        usize::try_from(np).map_err(|_| short())?,
        usize::try_from(w).map_err(|_| short())?,
        usize::try_from(h).map_err(|_| short())?,
    );
    let mut pixels = blank(w, h)?;
    let _ = comment;
    let n = pixels.len();
    let body = &mut Cursor::new(data, 28);
    match (form, np, nband) {
        (0x8001, 1, 1) => {
            for (p, &v) in pixels.iter_mut().zip(body.take(n)?) {
                *p = [v; 3];
            }
        }
        (0x8001, 3 | 4, 1) => {
            let planes = body.take(n * np)?;
            for (i, p) in pixels.iter_mut().enumerate() {
                *p = [planes[i], planes[n + i], planes[2 * n + i]];
            }
        }
        (0x8004, 1, 1) => {
            for (p, v) in pixels.iter_mut().zip(body.take(n * 4)?.chunks_exact(4)) {
                // Each word is AABBGGRR in the writer's byte order.
                *p = if swapped {
                    [v[0], v[1], v[2]]
                } else {
                    [v[3], v[2], v[1]]
                };
            }
        }
        _ => return Err(Error::Invalid("unsupported PM layout")),
    }
    picture(w, h, pixels, "PM")
}

/// Utah Raster Toolkit run-length images.
fn utah_rle(data: &[u8]) -> Out {
    let mut c = Cursor::new(data, 2);
    let (left, _bottom) = (c.le16()?, c.le16()?);
    let (w, h) = (usize::from(c.le16()?), usize::from(c.le16()?));
    let (flags, channels, bits) = (c.u8()?, usize::from(c.u8()?), c.u8()?);
    let (maps, log) = (usize::from(c.u8()?), c.u8()?);
    let mut pixels = blank(w, h)?;
    if !matches!(channels, 1 | 3..=16) || bits != 8 || log > 8 {
        return Err(Error::Invalid("unsupported RLE image"));
    }
    let mut background = [0u8; 3];
    if flags & 2 == 0 {
        for i in 0..channels {
            let v = c.u8()?;
            if let Some(b) = background.get_mut(i) {
                *b = v;
            }
        }
        if channels % 2 == 0 {
            c.u8()?;
        }
    } else {
        c.u8()?;
    }
    let entries = 1usize << log;
    let mut map = Vec::new();
    for _ in 0..maps * entries {
        map.push((c.le16()? >> 8) as u8);
    }
    if flags & 8 != 0 {
        let len = usize::from(c.le16()?);
        c.take(len + len % 2)?;
    }
    if channels == 1 {
        background = [background[0]; 3];
    }
    if flags & 1 != 0 {
        pixels.fill(background);
    }
    let visible = if channels == 1 { 1 } else { 3 };
    let (mut x, mut y, mut channel) = (0usize, 0usize, 0usize);
    while !c.done() {
        let op = c.u8()?;
        let code = op & 0x3f;
        if code == 7 {
            break;
        }
        let operand = if op & 0x40 != 0 {
            c.u8()?;
            usize::from(c.le16()?)
        } else {
            usize::from(c.u8()?)
        };
        // `y` counts up from the bottom row.
        let mut put = |x: usize, y: usize, channel: usize, v: u8| {
            if x < w && y < h && channel < visible {
                let p = &mut pixels[(h - 1 - y) * w + x];
                if visible == 1 {
                    *p = [v; 3];
                } else {
                    p[channel] = v;
                }
            }
        };
        match code {
            1 => {
                y = y.saturating_add(operand);
                x = 0;
            }
            2 => {
                channel = operand;
                x = 0;
            }
            3 => x = x.saturating_add(operand),
            5 => {
                let run = c.take(operand + 1)?;
                for (i, &v) in run.iter().enumerate() {
                    put(x.saturating_add(i), y, channel, v);
                }
                x = x.saturating_add(run.len());
                c.take(run.len() % 2)?;
            }
            6 => {
                let v = c.le16()? as u8;
                for i in 0..=operand {
                    put(x.saturating_add(i), y, channel, v);
                }
                x = x.saturating_add(operand + 1);
            }
            _ => return Err(Error::Invalid("bad RLE opcode")),
        }
    }
    let _ = left;
    if maps > 0 {
        for p in &mut pixels {
            for (i, v) in p.iter_mut().enumerate() {
                let table = if maps == 1 { 0 } else { i.min(maps - 1) };
                *v = map[table * entries + usize::from(*v) % entries];
            }
        }
    }
    picture(w, h, pixels, "Utah RLE")
}

/// Wireless bitmap: no magic number, so only the extension selects it.
fn wbmp(data: &[u8]) -> Out {
    let mut c = Cursor::new(data, 0);
    if c.u8()? != 0 || c.u8()? != 0 {
        return Err(Error::Invalid("unsupported WBMP type"));
    }
    let mut number = || -> Result<usize, Error> {
        let mut v = 0usize;
        for _ in 0..4 {
            let b = c.u8()?;
            v = v << 7 | usize::from(b & 0x7f);
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(short())
    };
    let (w, h) = (number()?, number()?);
    let mut pixels = blank(w, h)?;
    for row in pixels.chunks_exact_mut(w) {
        let line = c.take(w.div_ceil(8))?;
        for (x, p) in row.iter_mut().enumerate() {
            *p = ink(msb(line, x) == 0);
        }
    }
    picture(w, h, pixels, "WBMP")
}

fn macpaint(data: &[u8]) -> Out {
    const W: usize = 576;
    const H: usize = 720;
    // Skip the MacBinary wrapper, if any, then MacPaint's own header.
    let binary = data.first() == Some(&0) && data.get(65..69) == Some(b"PNTG");
    let mut c = Cursor::new(data, if binary { 128 + 512 } else { 512 });
    let mut pixels = blank(W, H)?;
    for row in pixels.chunks_exact_mut(W) {
        let line = packbits(&mut c, W / 8)?;
        for (x, p) in row.iter_mut().enumerate() {
            *p = ink(msb(&line, x) == 1);
        }
    }
    picture(W, H, pixels, "MacPaint")
}

/// A ZX Spectrum screen dump.
fn zx_screen(data: &[u8]) -> Out {
    let mut pixels = blank(256, 192)?;
    for (i, p) in pixels.iter_mut().enumerate() {
        let (x, y) = (i % 256, i / 256);
        let at = (y & 0xc0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | x >> 3;
        let attr = data[6144 + (y / 8) * 32 + x / 8];
        let set = data[at] & (0x80 >> (x % 8)) != 0;
        let colour = if set { attr & 7 } else { attr >> 3 & 7 };
        let level = if attr & 0x40 != 0 { 255 } else { 192 };
        *p = [2, 4, 1].map(|bit| if colour & bit != 0 { level } else { 0 });
    }
    picture(256, 192, pixels, "ZX Spectrum")
}

/// Group 3 fax. There is no header: lines are 1728 dots wide.
pub(super) fn fax(data: &[u8]) -> Out {
    use hayro_ccitt::{DecodeSettings, EncodingMode};
    const W: usize = 1728;
    struct Rows(Vec<Rgb>, usize);
    impl hayro_ccitt::Decoder for Rows {
        fn push_row(&mut self, changes: &[u32]) {
            if self.0.len() >= self.1 {
                return;
            }
            let start = self.0.len();
            self.0.resize(start + W, [255; 3]);
            // Runs alternate white, black, white...
            for run in changes.chunks(2) {
                let from = (run[0] as usize).min(W);
                let to = run.get(1).map_or(W, |&v| v as usize).min(W);
                self.0[start + from..start + to.max(from)].fill([0; 3]);
            }
        }
    }
    let settings = DecodeSettings {
        columns: W as u32,
        rows: 0,
        end_of_block: true,
        end_of_line: true,
        rows_are_byte_aligned: false,
        encoding: EncodingMode::Group3_1D,
        strict: false,
        cancel: None,
    };
    // Files store bits in either order; keep whichever yields more lines.
    let mut best = Vec::new();
    for reverse in [false, true] {
        let bits: Vec<u8> = data
            .iter()
            .map(|b| if reverse { b.reverse_bits() } else { *b })
            .collect();
        let mut rows = Rows(Vec::new(), W * 20_000);
        // A damaged tail still leaves the lines before it.
        let _ = hayro_ccitt::decode(&bits, &mut rows, &settings);
        if rows.0.len() > best.len() {
            best = rows.0;
        }
    }
    let h = best.len() / W;
    if h == 0 {
        return Err(Error::Invalid("no fax lines found"));
    }
    picture(W, h, best, "G3 fax")
}

/// A line of a text header, without its newline.
fn line<'a>(c: &mut Cursor<'a>) -> Result<&'a str, Error> {
    let rest = c.data.get(c.at..).ok_or_else(short)?;
    let end = rest.iter().position(|&b| b == b'\n').ok_or_else(short)?;
    c.at += end + 1;
    std::str::from_utf8(&rest[..end])
        .map(str::trim_end)
        .map_err(|_| short())
}

/// HIPS, the old image processing format; 8-bit and packed bit images.
fn hips(data: &[u8]) -> Out {
    let mut c = Cursor::new(data, 0);
    for _ in 0..2 {
        line(&mut c)?;
    }
    let number =
        |c: &mut Cursor| -> Result<usize, Error> { line(c)?.trim().parse().map_err(|_| short()) };
    let _frames = number(&mut c)?;
    line(&mut c)?;
    let (h, w) = (number(&mut c)?, number(&mut c)?);
    let (_bits, _packing, format) = (number(&mut c)?, number(&mut c)?, number(&mut c)?);
    // History continues while lines end in '|'; a description ends with '.'.
    while line(&mut c)?.ends_with('|') {}
    while line(&mut c)? != "." {}
    let mut pixels = blank(w, h)?;
    match format {
        0 => {
            for (p, &v) in pixels.iter_mut().zip(c.take(w * h)?) {
                *p = [v; 3];
            }
        }
        101 => {
            for row in pixels.chunks_exact_mut(w) {
                let bits = c.take(w.div_ceil(8))?;
                for (x, p) in row.iter_mut().enumerate() {
                    *p = [255 * msb(bits, x); 3];
                }
            }
        }
        _ => return Err(Error::Invalid("unsupported HIPS pixel format")),
    }
    picture(w, h, pixels, "HIPS")
}

/// The value of `KEY = value` in a PDS or VICAR label.
fn label<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = text[from..].find(key) {
        let at = from + i;
        from = at + key.len();
        let starts = at == 0 || text.as_bytes()[at - 1].is_ascii_whitespace();
        if let Some(rest) = text[from..].trim_start().strip_prefix('=') {
            if starts {
                let value = rest.trim_start().split(['\r', '\n', ' ']).next()?;
                return Some(value.trim_matches(['\'', '"']));
            }
        }
    }
    None
}

/// NASA's PDS and VICAR images, uncompressed 8 and 16-bit.
fn planetary(data: &[u8]) -> Out {
    let head = String::from_utf8_lossy(&data[..data.len().min(64 * 1024)]);
    let number = |k: &str| label(&head, k).and_then(|v| v.parse::<usize>().ok());
    let vicar = head.starts_with("LBLSIZE");
    let (w, h, bits, start) = if vicar {
        let bits = match label(&head, "FORMAT") {
            Some("BYTE") | None => 8,
            Some("HALF" | "WORD") => 16,
            _ => return Err(Error::Invalid("unsupported VICAR sample type")),
        };
        (number("NS"), number("NL"), bits, number("LBLSIZE"))
    } else {
        let record = number("RECORD_BYTES").unwrap_or(1);
        // `^IMAGE` counts records from one, or bytes if marked so.
        let start = label(&head, "^IMAGE").and_then(|v| v.parse::<usize>().ok());
        let start = start.and_then(|n| n.checked_sub(1)?.checked_mul(record));
        let bits = number("SAMPLE_BITS").unwrap_or(8);
        (number("LINE_SAMPLES"), number("LINES"), bits, start)
    };
    let (w, h, start) = (
        w.ok_or_else(short)?,
        h.ok_or_else(short)?,
        start.ok_or_else(short)?,
    );
    let mut pixels = blank(w, h)?;
    if !matches!(bits, 8 | 16) {
        return Err(Error::Invalid("unsupported PDS sample size"));
    }
    let size = bits / 8;
    let raw = Cursor::new(data, start).take(pixels.len() * size)?;
    // VICAR defaults to little-endian words; PDS says which.
    let big = if vicar {
        label(&head, "INTFMT") == Some("HIGH")
    } else {
        !label(&head, "SAMPLE_TYPE").is_some_and(|t| t.starts_with("LSB"))
    };
    for (p, s) in pixels.iter_mut().zip(raw.chunks_exact(size)) {
        *p = [if size == 1 || big { s[0] } else { s[1] }; 3];
    }
    picture(w, h, pixels, if vicar { "VICAR" } else { "PDS" })
}
