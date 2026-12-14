//! A pixel buffer with the handful of X11 drawing primitives xv's look is made of.

use std::sync::{Arc, LazyLock};

use xv_core::{Image, Rgb};

/// xv's default colour scheme.
pub const FG: u32 = 0x000000;
pub const BG: u32 = 0xB2C0DC;
pub const HI: u32 = 0xC6D5E2;
pub const LO: u32 = 0x8B99B5;
pub const WHITE: u32 = 0xFFFFFF;
/// Ink for inactive items. xv stipples them, which is very hard to read.
pub const DIM: u32 = 0x5F6B85;

/// Space between lines of text.
pub const SPACING: i32 = 3;

struct Glyph {
    advance: i32,
    left: i32,
    width: i32,
    ascent: i32,
    rows: &'static [u8],
}

/// An X11 bitmap font (see `tools/gen_fonts.py` for the file layout).
pub struct Font {
    pub ascent: i32,
    pub descent: i32,
    glyphs: Vec<Glyph>,
}

impl Font {
    fn parse(data: &'static [u8]) -> Self {
        let (ascent, descent) = (i32::from(data[0]), i32::from(data[1]));
        let mut glyphs = Vec::with_capacity(224);
        let mut at = 2;
        for _ in 32..=255 {
            let h = &data[at..at + 5];
            let width = i32::from(h[2]);
            let (a, d) = (i32::from(h[3] as i8), i32::from(h[4] as i8));
            let len = ((width + 7) / 8 * (a + d).max(0)) as usize;
            at += 5;
            glyphs.push(Glyph {
                advance: i32::from(h[0] as i8),
                left: i32::from(h[1] as i8),
                width,
                ascent: a,
                rows: &data[at..at + len],
            });
            at += len;
        }
        Self {
            ascent,
            descent,
            glyphs,
        }
    }

    fn glyph(&self, c: char) -> &Glyph {
        let code = match u32::from(c) {
            c @ 32..=255 => c,
            _ => u32::from('?'),
        };
        &self.glyphs[code as usize - 32]
    }

    pub fn height(&self) -> i32 {
        self.ascent + self.descent
    }

    pub fn line_height(&self) -> i32 {
        self.height() + SPACING
    }

    pub fn width(&self, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(c).advance).sum()
    }
}

/// Helvetica 12, the proportional face xv uses for its controls.
pub static FONT: LazyLock<Font> =
    LazyLock::new(|| Font::parse(include_bytes!("../assets/helvR12.fnt")));
/// The classic `6x13` fixed font.
pub static MONO: LazyLock<Font> =
    LazyLock::new(|| Font::parse(include_bytes!("../assets/fixed6x13.fnt")));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Marks a pixel through which the picture [`Layer`] shows.
pub const HOLE: u32 = 0xff00_0000;

/// A picture left for the GPU to scale into the holes of a canvas. The whole
/// picture would cover `x, y, w, h`, in canvas pixels.
pub struct Layer {
    pub image: Arc<Image>,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    /// Show the pixels themselves rather than smoothing between them.
    pub nearest: bool,
}

/// A `0x00RRGGBB` pixel buffer.
pub struct Canvas {
    w: i32,
    h: i32,
    buf: Vec<u32>,
    clip: Area,
    sharp: Vec<Sharp>,
    layer: Option<Layer>,
}

/// A picture to draw after the interface has been enlarged, so that it keeps
/// its full detail. Positions are in interface pixels.
pub struct Sharp {
    pub centre: (i32, i32),
    /// The box it must fit in.
    pub space: (i32, i32),
    pub clip: Area,
    pub image: Arc<Image>,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Self {
        let (w, h) = (w.clamp(1, 16384) as i32, h.clamp(1, 16384) as i32);
        Self {
            w,
            h,
            buf: vec![BG; (w * h) as usize],
            clip: Area::new(0, 0, w, h),
            sharp: Vec::new(),
            layer: None,
        }
    }

    /// Copy `other` to the top left corner, `k` times its size.
    pub fn enlarged(&mut self, other: &Canvas, k: i32) {
        for y in 0..other.h {
            for x in 0..other.w {
                self.fill(x * k, y * k, k, k, other.buf[(y * other.w + x) as usize]);
            }
        }
    }

    /// Show `image` centred at `centre`, within `space`, at full resolution.
    pub fn sharp(&mut self, centre: (i32, i32), space: (i32, i32), image: Arc<Image>) {
        self.sharp.push(Sharp {
            centre,
            space,
            clip: self.clip,
            image,
        });
    }

    /// The finished window contents at `k` device pixels per interface pixel:
    /// `out` is `width` pixels per row.
    pub fn present(&self, k: u32, width: usize, out: &mut [u32]) {
        let k = k.max(1) as usize;
        let (cw, ch) = (self.w as usize, self.h as usize);
        for (y, row) in out.chunks_mut(width.max(1)).enumerate() {
            let source = &self.buf[(y / k).min(ch - 1) * cw..][..cw];
            for (x, p) in row.iter_mut().enumerate() {
                *p = source[(x / k).min(cw - 1)];
            }
        }
        for s in &self.sharp {
            self.blit_sharp(s, k as i64, width, out);
        }
    }

    fn blit_sharp(&self, s: &Sharp, k: i64, width: usize, out: &mut [u32]) {
        let (iw, ih) = (i64::from(s.image.width()), i64::from(s.image.height()));
        let (bw, bh) = (i64::from(s.space.0) * k, i64::from(s.space.1) * k);
        // Shrink to the box, but never enlarge past one pixel per pixel.
        let (w, h) = if iw <= bw && ih <= bh {
            (iw, ih)
        } else if iw * bh > ih * bw {
            (bw, (ih * bw / iw).max(1))
        } else {
            ((iw * bh / ih).max(1), bh)
        };
        let left = i64::from(s.centre.0) * k - w / 2;
        let top = i64::from(s.centre.1) * k - h / 2;
        let rows = (out.len() / width.max(1)) as i64;
        let x0 = left.max(i64::from(s.clip.x) * k).max(0);
        let x1 = (left + w)
            .min(i64::from(s.clip.x + s.clip.w) * k)
            .min(width as i64);
        let y0 = top.max(i64::from(s.clip.y) * k).max(0);
        let y1 = (top + h).min(i64::from(s.clip.y + s.clip.h) * k).min(rows);
        for y in y0..y1 {
            for x in x0..x1 {
                let [r, g, b] = s.image.get((x - left) * iw / w, (y - top) * ih / h);
                out[y as usize * width + x as usize] =
                    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
            }
        }
    }

    pub(crate) fn set_layer(&mut self, layer: Layer) {
        self.layer = Some(layer);
    }

    pub fn layer(&self) -> Option<&Layer> {
        self.layer.as_ref()
    }

    pub fn width(&self) -> i32 {
        self.w
    }

    pub fn height(&self) -> i32 {
        self.h
    }

    pub fn pixels(&self) -> &[u32] {
        &self.buf
    }

    /// Restrict drawing to `area` while running `f`.
    pub fn clipped(&mut self, area: Area, f: impl FnOnce(&mut Self)) {
        let old = self.clip;
        let x = area.x.max(old.x);
        let y = area.y.max(old.y);
        let w = (area.x + area.w).min(old.x + old.w) - x;
        let h = (area.y + area.h).min(old.y + old.h) - y;
        self.clip = Area::new(x, y, w.max(0), h.max(0));
        f(self);
        self.clip = old;
    }

    pub fn point(&mut self, x: i32, y: i32, c: u32) {
        if self.clip.contains(x, y) {
            self.buf[(y * self.w + x) as usize] = c;
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let x0 = x.max(self.clip.x);
        let x1 = (x + w).min(self.clip.x + self.clip.w);
        let y0 = y.max(self.clip.y);
        let y1 = (y + h).min(self.clip.y + self.clip.h);
        if x0 >= x1 {
            return;
        }
        for row in y0..y1 {
            let start = (row * self.w) as usize;
            self.buf[start + x0 as usize..start + x1 as usize].fill(c);
        }
    }

    /// Line between two points, both ends included.
    pub fn line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, c: u32) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = ((x1 - x0).signum(), (y1 - y0).signum());
        let mut err = dx + dy;
        loop {
            self.point(x0, y0, c);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    /// Outline with `XDrawRectangle` semantics: covers `w + 1` by `h + 1` pixels.
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.fill(x, y, w + 1, 1, c);
        self.fill(x, y + h, w + 1, 1, c);
        self.fill(x, y, 1, h + 1, c);
        self.fill(x + w, y, 1, h + 1, c);
    }

    /// xv's `Draw3dRect`: a bevel `bw` pixels wide.
    pub fn bevel(&mut self, x: i32, y: i32, w: i32, h: i32, bw: i32, raised: bool) {
        let (x1, y1) = (x + w, y + h);
        let (top, bottom) = if raised { (HI, LO) } else { (LO, HI) };
        for i in 0..bw {
            self.line(x + i, y1 - i, x + i, y + i, top);
            self.line(x + i, y + i, x1 - i, y + i, top);
        }
        for i in 0..bw {
            self.line(x + i + 1, y1 - i, x1 - i, y1 - i, bottom);
            self.line(x1 - i, y1 - i, x1 - i, y + i + 1, bottom);
        }
        for i in 0..bw {
            self.point(x + i, y1 - i, BG);
            self.point(x1 - i, y + i, BG);
        }
    }

    /// Draw text with its baseline at `y`. `dim` greys it, for inactive items.
    pub fn text_in(&mut self, font: &Font, x: i32, y: i32, s: &str, c: u32, dim: bool) {
        let mut x = x;
        let c = if dim { DIM } else { c };
        for ch in s.chars() {
            let g = font.glyph(ch);
            let stride = ((g.width + 7) / 8).max(1) as usize;
            for (row, bits) in g.rows.chunks_exact(stride).enumerate() {
                let py = y - g.ascent + row as i32;
                for col in 0..g.width {
                    let px = x + g.left + col;
                    let on = bits[col as usize / 8] & (0x80 >> (col % 8)) != 0;
                    if on {
                        self.point(px, py, c);
                    }
                }
            }
            x += g.advance;
        }
    }

    pub fn text(&mut self, x: i32, y: i32, s: &str) {
        self.text_in(&FONT, x, y, s, FG, false);
    }

    /// Text centred on `(x, y)`, as xv's `CenterString`.
    pub fn centred(&mut self, x: i32, y: i32, s: &str, c: u32, dim: bool) {
        let x = x - FONT.width(s) / 2;
        let y = y - FONT.height() / 2 + FONT.ascent;
        self.text_in(&FONT, x, y, s, c, dim);
    }

    /// A 1-bit picture: every `#` in `art` is painted.
    pub fn art(&mut self, x: i32, y: i32, art: &[&str], c: u32, dim: bool) {
        let c = if dim { DIM } else { c };
        for (dy, row) in art.iter().enumerate() {
            for (dx, b) in row.bytes().enumerate() {
                let (px, py) = (x + dx as i32, y + dy as i32);
                if b == b'#' {
                    self.point(px, py, c);
                }
            }
        }
    }

    pub fn image(&mut self, x: i32, y: i32, img: &Image) {
        let (w, h) = (img.width() as i32, img.height() as i32);
        let cols = (self.clip.x - x).max(0)..(self.clip.x + self.clip.w - x).min(w);
        let rows = (self.clip.y - y).max(0)..(self.clip.y + self.clip.h - y).min(h);
        for row in rows {
            let src = &img.pixels()[(row * w) as usize..][..w as usize];
            for col in cols.clone() {
                self.buf[((y + row) * self.w + x + col) as usize] = packed(src[col as usize]);
            }
        }
    }

    /// The canvas as an image, for screenshots and tests.
    /// The window as it would appear at one device pixel per interface pixel.
    pub fn to_image(&self) -> Image {
        let w = self.w as usize;
        let mut out = vec![0; w * self.h as usize];
        self.present(1, w, &mut out);
        Image::from_fn(self.w as u32, self.h as u32, |x, y| {
            let p = out[y as usize * w + x as usize];
            [(p >> 16) as u8, (p >> 8) as u8, p as u8]
        })
    }
}

pub fn packed([r, g, b]: Rgb) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}
