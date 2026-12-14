//! Writers for XV's save formats that the `image` crate does not cover.

use std::fmt::Write as _;

use crate::{ops, Image, Rgb};

fn luma(p: Rgb) -> u8 {
    ops::luma(p)
}

pub(crate) fn xbm(img: &Image, name: &str) -> Vec<u8> {
    let (w, h) = (img.width(), img.height());
    let mut s = format!(
        "#define {name}_width {w}\n#define {name}_height {h}\nstatic char {name}_bits[] = {{\n"
    );
    let mut n = 0;
    for row in img.pixels.chunks(w as usize) {
        for byte in row.chunks(8) {
            // Set bits are black; the first pixel is the least significant.
            let v = byte
                .iter()
                .enumerate()
                .fold(0u8, |v, (i, &p)| v | u8::from(luma(p) < 128) << i);
            n += 1;
            let _ = write!(s, "0x{v:02x},{}", if n % 12 == 0 { "\n" } else { " " });
        }
    }
    s.push_str("};\n");
    s.into_bytes()
}

pub(crate) fn xpm(img: &Image, name: &str) -> Vec<u8> {
    const DIGITS: &[u8] =
        b" .XoO+@#$%&*=-;:>,<1234567890qwertyuipasdfghjklzxcvbnmMNBVCZASDFGHJKLPIUYTREWQ";
    let colours_of = |i: &Image| {
        let mut all = i.pixels.clone();
        all.sort_unstable();
        all.dedup();
        all
    };
    let mut colours = colours_of(img);
    let reduced;
    let img = if colours.len() > 4096 {
        reduced = ops::quantize_256(img);
        colours = colours_of(&reduced);
        &reduced
    } else {
        img
    };
    let base = DIGITS.len();
    let code = |i: usize| [DIGITS[i % base] as char, DIGITS[i / base] as char];
    let mut s = format!(
        "/* XPM */\nstatic char *{name}[] = {{\n\"{} {} {} 2\",\n",
        img.width(),
        img.height(),
        colours.len()
    );
    for (i, [r, g, b]) in colours.iter().enumerate() {
        let [a, z] = code(i);
        let _ = writeln!(s, "\"{a}{z} c #{r:02x}{g:02x}{b:02x}\",");
    }
    for row in img.pixels.chunks(img.width() as usize) {
        s.push('"');
        for p in row {
            let i = colours.binary_search(p).unwrap_or(0);
            s.extend(code(i));
        }
        s.push_str("\",\n");
    }
    s.push_str("};\n");
    s.into_bytes()
}

fn words(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|v| v.to_be_bytes()));
}

/// XV's own format: planes of bytes.
pub(crate) fn pm(img: &Image, grey: bool) -> Vec<u8> {
    let planes = if grey { 1 } else { 3 };
    let mut out = b"VIEW".to_vec();
    words(&mut out, &[planes, img.height(), img.width(), 1, 0x8001, 0]);
    for c in 0..planes as usize {
        out.extend(img.pixels.iter().map(|p| p[c]));
    }
    out
}

pub(crate) fn sun(img: &Image, grey: bool) -> Vec<u8> {
    let (w, h) = (img.width(), img.height());
    let depth = if grey { 8 } else { 24 };
    let row = (w as usize * depth / 8).next_multiple_of(2);
    let map = if grey { 768 } else { 0 };
    let mut out = Vec::new();
    words(
        &mut out,
        &[
            0x59a6_6a95,
            w,
            h,
            depth as u32,
            (row * h as usize) as u32,
            1,
            u32::from(grey),
            map,
        ],
    );
    if grey {
        for _ in 0..3 {
            out.extend(0..=255u8);
        }
    }
    for line in img.pixels.chunks(w as usize) {
        let start = out.len();
        for &p in line {
            if grey {
                out.push(p[0]);
            } else {
                out.extend([p[2], p[1], p[0]]);
            }
        }
        out.resize(start + row, 0);
    }
    out
}

pub(crate) fn fits(img: &Image) -> Vec<u8> {
    let cards = [
        "SIMPLE  =                    T".to_owned(),
        "BITPIX  =                    8".to_owned(),
        "NAXIS   =                    2".to_owned(),
        format!("NAXIS1  = {:>20}", img.width()),
        format!("NAXIS2  = {:>20}", img.height()),
        "END".to_owned(),
    ];
    let mut out: Vec<u8> = cards
        .iter()
        .flat_map(|c| format!("{c:<80}").into_bytes())
        .collect();
    out.resize(2880, b' ');
    // FITS rows run bottom to top.
    for row in img.pixels.chunks(img.width() as usize).rev() {
        out.extend(row.iter().map(|&p| luma(p)));
    }
    out.resize(out.len().next_multiple_of(2880), 0);
    out
}

/// SGI, uncompressed. The format cannot exceed 65535 pixels a side.
pub(crate) fn sgi(img: &Image, grey: bool) -> Option<Vec<u8>> {
    let w = u16::try_from(img.width()).ok()?;
    let h = u16::try_from(img.height()).ok()?;
    let planes: u16 = if grey { 1 } else { 3 };
    let mut out = vec![0; 512];
    let head = [0x01da, 0x0001, if grey { 2 } else { 3 }, w, h, planes];
    for (i, v) in head.into_iter().enumerate() {
        out[i * 2..i * 2 + 2].copy_from_slice(&v.to_be_bytes());
    }
    out[16..20].copy_from_slice(&255u32.to_be_bytes());
    for c in 0..usize::from(planes) {
        for row in img.pixels.chunks(usize::from(w)).rev() {
            out.extend(row.iter().map(|p| p[c]));
        }
    }
    Some(out)
}

pub(crate) fn pcx(img: &Image, grey: bool) -> Option<Vec<u8>> {
    let w = u16::try_from(img.width()).ok()?;
    let h = u16::try_from(img.height()).ok()?;
    let stride = usize::from(w).next_multiple_of(2);
    let planes = if grey { 1 } else { 3 };
    let mut out = vec![0; 128];
    out[..4].copy_from_slice(&[10, 5, 1, 8]);
    out[8..10].copy_from_slice(&(w - 1).to_le_bytes());
    out[10..12].copy_from_slice(&(h - 1).to_le_bytes());
    out[65] = planes;
    out[66..68].copy_from_slice(&u16::try_from(stride).ok()?.to_le_bytes());
    for row in img.pixels.chunks(usize::from(w)) {
        for c in 0..usize::from(planes) {
            let mut line: Vec<u8> = row.iter().map(|p| p[c]).collect();
            line.resize(stride, 0);
            let mut i = 0;
            while i < line.len() {
                let v = line[i];
                let n = line[i..].iter().take(63).take_while(|&&b| b == v).count();
                if n > 1 || v >= 0xc0 {
                    out.push(0xc0 | n as u8);
                }
                out.push(v);
                i += n;
            }
        }
    }
    if grey {
        out.push(0x0c);
        out.extend((0..=255u8).flat_map(|v| [v; 3]));
    }
    Some(out)
}

/// One picture on one A4 or letter friendly page.
pub(crate) fn postscript(img: &Image, grey: bool) -> Vec<u8> {
    let (w, h) = (img.width(), img.height());
    let scale = (540.0 / f64::from(w)).min(720.0 / f64::from(h)).min(1.0);
    let (pw, ph) = (f64::from(w) * scale, f64::from(h) * scale);
    let (x, y) = ((612.0 - pw) / 2.0, (792.0 - ph) / 2.0);
    let n = if grey { 1 } else { 3 };
    let mut s = format!(
        "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: {} {} {} {}\n%%EndComments\n\
         save\n{x} {y} translate\n{pw} {ph} scale\n/row {} string def\n\
         {w} {h} 8 [{w} 0 0 -{h} 0 {h}]\n{{currentfile row readhexstring pop}}\n{}\n",
        x as i32,
        y as i32,
        (x + pw).ceil() as i32,
        (y + ph).ceil() as i32,
        w * n,
        if grey { "image" } else { "false 3 colorimage" },
    );
    let mut column = 0;
    for p in &img.pixels {
        for v in &p[..n as usize] {
            let _ = write!(s, "{v:02x}");
            column += 1;
            if column % 36 == 0 {
                s.push('\n');
            }
        }
    }
    s.push_str("\nrestore\nshowpage\n%%EOF\n");
    s.into_bytes()
}
