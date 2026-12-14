//! AVIF: the container is read by `avif-parse`, the AV1 inside it by the Rust
//! port of dav1d.

use re_rav1d::dav1d::pixel::{MatrixCoefficients, YUVRange};
use re_rav1d::dav1d::{Decoder, Picture, PixelLayout, PlanarImageComponent, Settings};

use super::{blank, Decoded};
use crate::{Error, MAX_PIXELS};

fn bad() -> Error {
    Error::Invalid("bad or unsupported AVIF data")
}

fn frame(data: &[u8]) -> Result<Picture, Error> {
    let mut settings = Settings::new();
    settings.set_frame_size_limit(u32::try_from(MAX_PIXELS).unwrap_or(u32::MAX));
    settings.set_max_frame_delay(1);
    let mut decoder = Decoder::with_settings(&settings).map_err(|_| bad())?;
    match decoder.send_data(data.to_vec(), None, None, None) {
        Ok(()) => {}
        Err(e) if e.is_again() => {}
        Err(_) => return Err(bad()),
    }
    for _ in 0..1000 {
        match decoder.get_picture() {
            Ok(p) => return Ok(p),
            Err(e) if e.is_again() => match decoder.send_pending_data() {
                Ok(()) => {}
                Err(e) if e.is_again() => {}
                Err(_) => return Err(bad()),
            },
            Err(_) => return Err(bad()),
        }
    }
    Err(bad())
}

/// One plane, giving samples scaled to 0..=255.
struct Samples {
    data: Vec<u8>,
    stride: usize,
    wide: bool,
    max: f32,
    width: usize,
    height: usize,
}

impl Samples {
    fn new(p: &Picture, which: PlanarImageComponent) -> Self {
        let (mut width, mut height) = (p.width() as usize, p.height() as usize);
        if !matches!(which, PlanarImageComponent::Y) {
            match p.pixel_layout() {
                PixelLayout::I420 => (width, height) = (width.div_ceil(2), height.div_ceil(2)),
                PixelLayout::I422 => width = width.div_ceil(2),
                _ => {}
            }
        }
        let depth = p.bit_depth();
        Self {
            data: p.plane(which).to_vec(),
            stride: p.stride(which) as usize,
            wide: depth > 8,
            max: ((1u32 << depth) - 1) as f32,
            width,
            height,
        }
    }

    /// The sample at chroma-or-luma position, as a fraction of full scale.
    fn at(&self, x: usize, y: usize) -> f32 {
        let (x, y) = (
            x.min(self.width.saturating_sub(1)),
            y.min(self.height.saturating_sub(1)),
        );
        let row = y * self.stride;
        let v = if self.wide {
            let i = row + x * 2;
            self.data
                .get(i..i + 2)
                .map_or(0, |b| u16::from_ne_bytes([b[0], b[1]]))
        } else {
            u16::from(self.data.get(row + x).copied().unwrap_or(0))
        };
        f32::from(v) / self.max
    }
}

pub(super) fn decode(data: &[u8]) -> Result<Decoded, Error> {
    let file = avif_parse::read_avif(&mut &data[..]).map_err(|_| bad())?;
    let colour = frame(&file.primary_item)?;
    let (w, h) = (colour.width() as usize, colour.height() as usize);
    let mut pixels = blank(w, h)?;

    let grey = matches!(colour.pixel_layout(), PixelLayout::I400);
    let luma = Samples::new(&colour, PlanarImageComponent::Y);
    let chroma = (!grey).then(|| {
        (
            Samples::new(&colour, PlanarImageComponent::U),
            Samples::new(&colour, PlanarImageComponent::V),
        )
    });
    let (sx, sy) = match colour.pixel_layout() {
        PixelLayout::I420 => (1, 1),
        PixelLayout::I422 => (1, 0),
        _ => (0, 0),
    };
    let full = matches!(colour.color_range(), YUVRange::Full);
    let matrix = colour.matrix_coefficients();
    let (kr, kb) = match matrix {
        MatrixCoefficients::BT709 => (0.2126, 0.0722),
        MatrixCoefficients::BT2020NonConstantLuminance
        | MatrixCoefficients::BT2020ConstantLuminance => (0.2627, 0.0593),
        _ => (0.299, 0.114),
    };
    let identity = matches!(matrix, MatrixCoefficients::Identity);

    let alpha = match &file.alpha_item {
        Some(a) => Some(frame(a)?),
        None => None,
    };
    let alpha = alpha
        .as_ref()
        .filter(|a| a.width() as usize == w && a.height() as usize == h)
        .map(|a| Samples::new(a, PlanarImageComponent::Y));

    for (i, out) in pixels.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        // Studio range keeps 16..235 for luma and 16..240 for chroma.
        let widen = |v: f32| {
            if full {
                v
            } else {
                (v - 16.0 / 255.0) * 255.0 / 219.0
            }
        };
        let luma = widen(luma.at(x, y));
        let rgb = match &chroma {
            None => [luma; 3],
            Some((u, v)) if identity => [widen(v.at(x, y)), luma, widen(u.at(x, y))],
            Some((u, v)) => {
                let spread = if full { 1.0 } else { 255.0 / 224.0 };
                let cb = (u.at(x >> sx, y >> sy) - 128.0 / 255.0) * spread;
                let cr = (v.at(x >> sx, y >> sy) - 128.0 / 255.0) * spread;
                let r = luma + 2.0 * (1.0 - kr) * cr;
                let b = luma + 2.0 * (1.0 - kb) * cb;
                let g = (luma - kr * r - kb * b) / (1.0 - kr - kb);
                [r, g, b]
            }
        };
        let a = alpha.as_ref().map_or(1.0, |a| a.at(x, y));
        *out = rgb.map(|c| (c.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u8);
    }
    Ok(Decoded {
        width: w as u32,
        height: h as u32,
        pixels,
        format: "AVIF",
        greyscale: grey,
    })
}
