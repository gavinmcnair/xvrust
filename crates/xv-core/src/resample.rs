//! Drawing part of a picture at any scale, using every core.
//!
//! Shrinking averages every source pixel under each output pixel, so fine
//! detail does not alias. Enlarging interpolates, or repeats pixels.

use crate::{Image, Rgb};

/// The part of the source to draw, in source pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Repeat or drop pixels.
    Nearest,
    /// Area average when shrinking, bilinear when enlarging.
    Smooth,
}

/// Weights are fixed point with this many fraction bits.
const BITS: u32 = 14;
const ONE: u32 = 1 << BITS;

/// The source pixels that make one output pixel along one axis.
struct Taps {
    first: usize,
    weights: Vec<u32>,
}

fn taps(start: f64, length: f64, count: u32, limit: u32) -> Vec<Taps> {
    let step = length / f64::from(count);
    let last = limit as usize - 1;
    (0..count)
        .map(|i| {
            let from = start + f64::from(i) * step;
            if step > 1.0 {
                // Each source pixel counts by how much of it is covered.
                let lo = from.clamp(0.0, f64::from(limit) - 1.0);
                let hi = (from + step).clamp(lo + 1e-6, f64::from(limit));
                let first = lo as usize;
                let end = (hi.ceil() as usize).min(limit as usize);
                let mut weights: Vec<u32> = (first..end)
                    .map(|p| {
                        let cover = (hi.min(p as f64 + 1.0) - lo.max(p as f64)).max(0.0);
                        (cover / (hi - lo) * f64::from(ONE)) as u32
                    })
                    .collect();
                // Rounding must not darken the picture.
                let short = ONE.saturating_sub(weights.iter().sum());
                if let Some(w) = weights.iter_mut().max() {
                    *w += short;
                }
                Taps { first, weights }
            } else {
                let at = (from + step / 2.0 - 0.5).clamp(0.0, last as f64);
                let first = at as usize;
                let part = ((at - first as f64) * f64::from(ONE)) as u32;
                let weights = if first < last {
                    vec![ONE - part, part]
                } else {
                    vec![ONE]
                };
                Taps { first, weights }
            }
        })
        .collect()
}

/// Split `out` into bands of whole rows and fill them on separate threads.
fn in_bands<T: Send>(out: &mut [T], row: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let rows = out.len() / row.max(1);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
    // Small jobs are not worth the cost of starting threads.
    if threads == 1 || out.len() < 1 << 16 {
        return f(0, out);
    }
    let band = rows.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (i, chunk) in out.chunks_mut(band * row).enumerate() {
            let f = &f;
            s.spawn(move || f(i * band, chunk));
        }
    });
}

/// Draw `region` of `src` at `width` by `height`.
pub fn resample(src: &Image, region: Region, width: u32, height: u32, filter: Filter) -> Image {
    let (width, height) = (width.max(1), height.max(1));
    let mut out = Image::filled(width, height, [0; 3]);
    let (sw, w) = (src.width() as usize, width as usize);
    let source = src.pixels();

    if filter == Filter::Nearest {
        let pick = |start: f64, length: f64, count: u32, limit: u32| -> Vec<usize> {
            let step = length / f64::from(count);
            (0..count)
                .map(|i| {
                    let at = start + (f64::from(i) + 0.5) * step;
                    at.clamp(0.0, f64::from(limit - 1)) as usize
                })
                .collect()
        };
        let xs = pick(region.x, region.w, width, src.width());
        let ys = pick(region.y, region.h, height, src.height());
        in_bands(out.pixels_mut(), w, |first, band| {
            for (row, line) in band.chunks_mut(w).enumerate() {
                let from = &source[ys[first + row] * sw..][..sw];
                for (p, &x) in line.iter_mut().zip(&xs) {
                    *p = from[x];
                }
            }
        });
        return out;
    }

    let xs = taps(region.x, region.w, width, src.width());
    let ys = taps(region.y, region.h, height, src.height());
    let top = ys.first().map_or(0, |t| t.first);
    let bottom = ys
        .last()
        .map_or(top + 1, |t| t.first + t.weights.len())
        .max(top + 1);

    // Across first, keeping six extra bits of precision for the second pass.
    let mut across = vec![[0u16; 3]; (bottom - top) * w];
    in_bands(&mut across, w, |first, band| {
        for (row, line) in band.chunks_mut(w).enumerate() {
            let from = &source[(top + first + row) * sw..][..sw];
            for (p, t) in line.iter_mut().zip(&xs) {
                let mut sum = [0u32; 3];
                for (&weight, s) in t.weights.iter().zip(&from[t.first..]) {
                    for c in 0..3 {
                        sum[c] += u32::from(s[c]) * weight;
                    }
                }
                *p = sum.map(|v| (v >> (BITS - 6)) as u16);
            }
        }
    });

    in_bands(out.pixels_mut(), w, |first, band| {
        let mut sum = vec![[0u32; 3]; w];
        for (row, line) in band.chunks_mut(w).enumerate() {
            let t = &ys[first + row];
            sum.fill([0; 3]);
            for (i, &weight) in t.weights.iter().enumerate() {
                let from = &across[(t.first - top + i) * w..][..w];
                for (s, a) in sum.iter_mut().zip(from) {
                    for c in 0..3 {
                        s[c] += u32::from(a[c]) * weight;
                    }
                }
            }
            for (p, s) in line.iter_mut().zip(&sum) {
                let value: Rgb = s.map(|v| ((v + (1 << (BITS + 5))) >> (BITS + 6)).min(255) as u8);
                *p = value;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(img: &Image) -> Region {
        Region {
            x: 0.0,
            y: 0.0,
            w: f64::from(img.width()),
            h: f64::from(img.height()),
        }
    }

    #[test]
    fn a_flat_colour_stays_exactly_flat_at_any_scale() {
        let img = Image::filled(97, 61, [255, 128, 1]);
        for (w, h) in [(1, 1), (7, 5), (97, 61), (300, 200), (1000, 1)] {
            for f in [Filter::Nearest, Filter::Smooth] {
                let out = resample(&img, all(&img), w, h, f);
                assert!(out.pixels().iter().all(|&p| p == [255, 128, 1]), "{w}x{h}");
            }
        }
    }

    #[test]
    fn shrinking_averages_and_enlarging_keeps_corners() {
        // A checkerboard must shrink to mid grey, not alias to black or white.
        let img = Image::from_fn(512, 512, |x, y| [if (x + y) % 2 == 0 { 0 } else { 255 }; 3]);
        let small = resample(&img, all(&img), 64, 64, Filter::Smooth);
        assert!(small.pixels().iter().all(|p| p[0].abs_diff(128) <= 1));
        let two = Image::from_fn(2, 1, |x, _| [x as u8 * 255; 3]);
        let big = resample(&two, all(&two), 40, 20, Filter::Smooth);
        assert_eq!((big.get(0, 0), big.get(39, 19)), ([0; 3], [255; 3]));
        // The middle of the right-hand pixel only.
        let right = Region {
            x: 1.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        assert_eq!(
            resample(&two, right, 1, 1, Filter::Nearest).get(0, 0),
            [255; 3]
        );
    }
}
