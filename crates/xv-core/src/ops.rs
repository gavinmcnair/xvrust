//! Pixel operations. Every function returns a new image and leaves its input
//! alone, which keeps undo trivial.

use crate::{Image, Rect, Rgb};

pub fn luma([r, g, b]: Rgb) -> u8 {
    ((u32::from(r) * 11 + u32::from(g) * 16 + u32::from(b) * 5) / 32) as u8
}

/// Rotate 90 degrees.
pub fn rotate(img: &Image, clockwise: bool) -> Image {
    let (w, h) = (img.width(), img.height());
    Image::from_fn(h, w, |x, y| {
        let (sx, sy) = if clockwise {
            (y, h - 1 - x)
        } else {
            (w - 1 - y, x)
        };
        img.get(sx.into(), sy.into())
    })
}

pub fn flip_horizontal(img: &Image) -> Image {
    Image::from_fn(img.width(), img.height(), |x, y| {
        img.get((img.width() - 1 - x).into(), y.into())
    })
}

pub fn flip_vertical(img: &Image) -> Image {
    Image::from_fn(img.width(), img.height(), |x, y| {
        img.get(x.into(), (img.height() - 1 - y).into())
    })
}

/// Cut out `r`; `None` if it does not overlap the image.
pub fn crop(img: &Image, r: Rect) -> Option<Image> {
    let r = img.clip(r)?;
    Some(Image::from_fn(r.w, r.h, |x, y| {
        img.get((r.x + x).into(), (r.y + y).into())
    }))
}

/// The rectangle left after trimming uniform-coloured borders (xv's "ACrop").
pub fn auto_crop_rect(img: &Image) -> Rect {
    let (w, h) = (i64::from(img.width()), i64::from(img.height()));
    let near = |a: Rgb, b: Rgb| a.iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= 8);
    let row_is = |y, c| (0..w).all(|x| near(img.get(x, y), c));
    let col_is = |x, c| (0..h).all(|y| near(img.get(x, y), c));
    let (mut top, mut bottom, mut left, mut right) = (0, h - 1, 0, w - 1);
    while top < bottom && row_is(top, img.get(0, 0)) {
        top += 1;
    }
    while bottom > top && row_is(bottom, img.get(0, h - 1)) {
        bottom -= 1;
    }
    while left < right && col_is(left, img.get(0, 0)) {
        left += 1;
    }
    while right > left && col_is(right, img.get(w - 1, 0)) {
        right -= 1;
    }
    Rect {
        x: left as u32,
        y: top as u32,
        w: (right - left + 1) as u32,
        h: (bottom - top + 1) as u32,
    }
}

/// Nearest-neighbour scaling: xv's "Raw" display.
pub fn scale_nearest(img: &Image, w: u32, h: u32) -> Image {
    let (w, h) = (w.max(1), h.max(1));
    let (sw, sh) = (u64::from(img.width()), u64::from(img.height()));
    Image::from_fn(w, h, |x, y| {
        img.get(
            (u64::from(x) * sw / u64::from(w)) as i64,
            (u64::from(y) * sh / u64::from(h)) as i64,
        )
    })
}

/// Filtered scaling: xv's "Smooth" display.
pub fn scale_smooth(img: &Image, w: u32, h: u32) -> Image {
    let Some(src) = image::RgbImage::from_raw(
        img.width(),
        img.height(),
        img.pixels().as_flattened().to_vec(),
    ) else {
        return scale_nearest(img, w, h);
    };
    let out = image::imageops::resize(
        &src,
        w.max(1),
        h.max(1),
        image::imageops::FilterType::Triangle,
    );
    Image::from_fn(w, h, |x, y| out.get_pixel(x, y).0)
}

/// Ordered dithering to a 3-3-2 palette: xv's "Dithered" display.
pub fn dither_332(img: &Image) -> Image {
    const BAYER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    Image::from_fn(img.width(), img.height(), |x, y| {
        let t = BAYER[y as usize % 4][x as usize % 4];
        let q = |v: u8, levels: u32| {
            let scaled = u32::from(v) * (levels - 1) * 16 / 255;
            (((scaled + t) / 16).min(levels - 1) * 255 / (levels - 1)) as u8
        };
        let [r, g, b] = img.get(x.into(), y.into());
        [q(r, 8), q(g, 8), q(b, 4)]
    })
}

/// Reduce to at most 256 colours by median cut: xv's "8-bit mode".
pub fn quantize_256(img: &Image) -> Image {
    let mut boxes: Vec<Vec<Rgb>> = vec![img.pixels().to_vec()];
    while boxes.len() < 256 {
        // Split the box with the widest channel, weighted by population.
        let widest = boxes
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                let (chan, range) = (0..3)
                    .map(|c| {
                        let lo = b.iter().map(|p| p[c]).min().unwrap_or(0);
                        let hi = b.iter().map(|p| p[c]).max().unwrap_or(0);
                        (c, hi - lo)
                    })
                    .max_by_key(|&(_, r)| r)?;
                (range > 0).then_some((i, chan, u64::from(range) * b.len() as u64))
            })
            .max_by_key(|&(_, _, score)| score);
        let Some((i, chan, _)) = widest else { break };
        let mut b = std::mem::take(&mut boxes[i]);
        b.sort_unstable_by_key(|p| p[chan]);
        // Never cut a run of equal values in two.
        let mid = b[b.len() / 2][chan];
        let mut at = b.partition_point(|p| p[chan] < mid);
        if at == 0 {
            at = b.partition_point(|p| p[chan] <= mid);
        }
        let tail = b.split_off(at);
        boxes[i] = b;
        boxes.push(tail);
    }
    let palette: Vec<Rgb> = boxes.iter().map(|b| average(b.iter().copied())).collect();
    let mut cache = std::collections::HashMap::new();
    let mut out = img.clone();
    for p in out.pixels_mut() {
        *p = *cache.entry(*p).or_insert_with(|| {
            *palette
                .iter()
                .min_by_key(|q| distance(*p, **q))
                .unwrap_or(p)
        });
    }
    out
}

fn distance(a: Rgb, b: Rgb) -> u32 {
    a.iter()
        .zip(b)
        .map(|(&a, b)| u32::from(a.abs_diff(b)).pow(2))
        .sum()
}

fn average(pixels: impl Iterator<Item = Rgb>) -> Rgb {
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    for p in pixels {
        for c in 0..3 {
            sum[c] += u64::from(p[c]);
        }
        n += 1;
    }
    sum.map(|s| ((s + n / 2) / n.max(1)) as u8)
}

/// The image algorithms offered by xv's "Algorithms" menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Blur,
    Sharpen,
    Edge,
    Emboss,
    Oil,
    Pixelize,
    Spread,
    Despeckle,
}

/// Run `alg` over the pixels inside `area`, leaving the rest untouched.
pub fn apply(img: &Image, alg: Algorithm, area: Rect) -> Image {
    let mut out = img.clone();
    let Some(a) = img.clip(area) else { return out };
    let width = img.width() as usize;
    let mut seed = 0x2545_f491u32;
    let px = out.pixels_mut();
    for y in a.y..a.y + a.h {
        for x in a.x..a.x + a.w {
            let (xi, yi) = (i64::from(x), i64::from(y));
            let at = |dx: i64, dy: i64| img.get(xi + dx, yi + dy);
            let square = |r: i64| (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| (dx, dy)));
            px[y as usize * width + x as usize] = match alg {
                Algorithm::Blur => average(square(1).map(|(dx, dy)| at(dx, dy))),
                Algorithm::Sharpen => {
                    let mean = average(square(1).map(|(dx, dy)| at(dx, dy)));
                    let p = at(0, 0);
                    std::array::from_fn(|c| {
                        (2 * i32::from(p[c]) - i32::from(mean[c])).clamp(0, 255) as u8
                    })
                }
                Algorithm::Edge => std::array::from_fn(|c| {
                    let v = |dx, dy| i32::from(at(dx, dy)[c]);
                    let gx = v(1, -1) + 2 * v(1, 0) + v(1, 1) - v(-1, -1) - 2 * v(-1, 0) - v(-1, 1);
                    let gy = v(-1, 1) + 2 * v(0, 1) + v(1, 1) - v(-1, -1) - 2 * v(0, -1) - v(1, -1);
                    (gx.abs() + gy.abs()).min(255) as u8
                }),
                Algorithm::Emboss => {
                    let d = i32::from(luma(at(1, 1))) - i32::from(luma(at(-1, -1)));
                    [(128 + d).clamp(0, 255) as u8; 3]
                }
                Algorithm::Oil => {
                    // Average the most common brightness level in the neighbourhood.
                    let mut count = [0u32; 16];
                    for (dx, dy) in square(2) {
                        count[usize::from(luma(at(dx, dy)) >> 4)] += 1;
                    }
                    let mode = count.iter().enumerate().max_by_key(|&(_, n)| n);
                    let mode = mode.map_or(0, |(i, _)| i as u8);
                    average(
                        square(2)
                            .map(|(dx, dy)| at(dx, dy))
                            .filter(|&p| luma(p) >> 4 == mode),
                    )
                }
                Algorithm::Pixelize => {
                    let (bx, by) = (x - (x - a.x) % 8, y - (y - a.y) % 8);
                    let (bw, bh) = (8.min(a.x + a.w - bx), 8.min(a.y + a.h - by));
                    average((0..bh).flat_map(|dy| {
                        (0..bw).map(move |dx| img.get((bx + dx).into(), (by + dy).into()))
                    }))
                }
                Algorithm::Spread => {
                    let mut next = || {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        i64::from(seed % 11) - 5
                    };
                    let (dx, dy) = (next(), next());
                    at(dx, dy)
                }
                Algorithm::Despeckle => std::array::from_fn(|c| {
                    let mut v: [u8; 9] =
                        std::array::from_fn(|i| at(i as i64 % 3 - 1, i as i64 / 3 - 1)[c]);
                    v.sort_unstable();
                    v[4]
                }),
            };
        }
    }
    out
}

/// Colour editor settings. All zero leaves the picture alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adjust {
    /// -100..=100
    pub brightness: i32,
    /// -100..=100
    pub contrast: i32,
    /// -100..=100; positive lightens the midtones.
    pub gamma: i32,
    /// -100..=100
    pub saturation: i32,
    /// -180..=180 degrees
    pub hue: i32,
    /// -100..=100 each
    pub red: i32,
    pub green: i32,
    pub blue: i32,
}

pub fn adjust(img: &Image, a: Adjust) -> Image {
    if a == Adjust::default() {
        return img.clone();
    }
    let contrast = if a.contrast >= 0 {
        1.0 + 3.0 * a.contrast as f32 / 100.0
    } else {
        1.0 + a.contrast as f32 / 100.0
    };
    let gamma = 2f32.powf(-(a.gamma as f32) / 50.0);
    // One lookup table per channel does the tone curve.
    let tables: [[u8; 256]; 3] = [a.red, a.green, a.blue].map(|gain| {
        std::array::from_fn(|i| {
            let mut v = (i as f32 / 255.0).powf(gamma);
            v = (v - 0.5) * contrast + 0.5 + a.brightness as f32 / 100.0;
            v *= 1.0 + gain as f32 / 100.0;
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        })
    });
    // Saturation and hue mix the channels: a rotation in the YIQ colour plane.
    let (sin, cos) = (a.hue as f32).to_radians().sin_cos();
    let sat = 1.0 + a.saturation as f32 / 100.0;
    let mix = a.saturation != 0 || a.hue != 0;
    let mut out = img.clone();
    for p in &mut out.pixels {
        if mix {
            let [r, g, b] = p.map(f32::from);
            let y = 0.299 * r + 0.587 * g + 0.114 * b;
            let i = 0.596 * r - 0.274 * g - 0.322 * b;
            let q = 0.211 * r - 0.523 * g + 0.312 * b;
            let (i, q) = ((i * cos - q * sin) * sat, (i * sin + q * cos) * sat);
            *p = [
                y + 0.956 * i + 0.621 * q,
                y - 0.272 * i - 0.647 * q,
                y - 1.106 * i + 1.703 * q,
            ]
            .map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
        *p = [0, 1, 2].map(|c| tables[c][usize::from(p[c])]);
    }
    out
}

fn map(img: &Image, f: impl Fn(Rgb) -> Rgb) -> Image {
    let mut out = img.clone();
    for p in &mut out.pixels {
        *p = f(*p);
    }
    out
}

pub fn greyscale(img: &Image) -> Image {
    map(img, |p| [luma(p); 3])
}

pub fn invert(img: &Image) -> Image {
    map(img, |p| p.map(|v| 255 - v))
}

/// Flatten the brightness histogram.
pub fn equalize(img: &Image) -> Image {
    let mut counts = [0u64; 256];
    for &p in &img.pixels {
        counts[usize::from(luma(p))] += 1;
    }
    let total = img.pixels.len() as u64;
    let first = counts.iter().copied().find(|&c| c > 0).unwrap_or(0);
    if total == first {
        return img.clone();
    }
    let mut sum = 0;
    let table: [u8; 256] = std::array::from_fn(|i| {
        sum += counts[i];
        (sum.saturating_sub(first) * 255 / (total - first)) as u8
    });
    map(img, |p| p.map(|v| table[usize::from(v)]))
}

/// Stretch so the darkest value becomes black and the lightest white.
pub fn normalize(img: &Image) -> Image {
    let values = img.pixels.iter().flatten();
    let (lo, hi) = values.fold((255u8, 0u8), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    if hi <= lo {
        return img.clone();
    }
    let range = u32::from(hi - lo);
    map(img, |p| p.map(|v| (u32::from(v - lo) * 255 / range) as u8))
}

/// Rotate `area` about its centre, keeping its size. Corners that have no
/// source are black if `clear`, otherwise the nearest edge pixel is used.
pub fn rotate_angle(img: &Image, area: Rect, degrees: f64, clear: bool) -> Image {
    let mut out = img.clone();
    let Some(area) = img.clip(area) else {
        return out;
    };
    let (sin, cos) = degrees.to_radians().sin_cos();
    let cx = f64::from(area.x) + f64::from(area.w - 1) / 2.0;
    let cy = f64::from(area.y) + f64::from(area.h - 1) / 2.0;
    let (x0, y0) = (i64::from(area.x), i64::from(area.y));
    let (x1, y1) = (x0 + i64::from(area.w) - 1, y0 + i64::from(area.h) - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = (x as f64 - cx, y as f64 - cy);
            // Positive angles turn clockwise on screen.
            let sx = (cx + dx * cos + dy * sin).round() as i64;
            let sy = (cy - dx * sin + dy * cos).round() as i64;
            let inside = (x0..=x1).contains(&sx) && (y0..=y1).contains(&sy);
            out.pixels[(y * i64::from(img.width) + x) as usize] = if inside || !clear {
                img.get(sx.clamp(x0, x1), sy.clamp(y0, y1))
            } else {
                [0; 3]
            };
        }
    }
    out
}

/// Fill `area` with one colour.
pub fn fill(img: &Image, area: Rect, colour: Rgb) -> Image {
    let mut out = img.clone();
    if let Some(a) = img.clip(area) {
        let w = img.width as usize;
        for y in a.y..a.y + a.h {
            let start = y as usize * w + a.x as usize;
            out.pixels[start..start + a.w as usize].fill(colour);
        }
    }
    out
}

/// Lay `top` over `img` with its corner at `(x, y)`, clipped to `img`.
/// `weight` is how much of `top` shows, out of 256.
pub fn paste(img: &Image, top: &Image, x: u32, y: u32, weight: u16) -> Image {
    let mut out = img.clone();
    let area = Rect {
        x,
        y,
        w: top.width,
        h: top.height,
    };
    if let Some(a) = img.clip(area) {
        let weight = u32::from(weight.min(256));
        for row in 0..a.h {
            for col in 0..a.w {
                let new = top.get(col.into(), row.into());
                let at = (a.y + row) as usize * img.width as usize + (a.x + col) as usize;
                let old = out.pixels[at];
                out.pixels[at] = [0, 1, 2].map(|c| {
                    ((u32::from(new[c]) * weight + u32::from(old[c]) * (256 - weight)) >> 8) as u8
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> Image {
        Image::from_fn(w, h, |x, y| [(x * 7) as u8, (y * 11) as u8, (x + y) as u8])
    }

    #[test]
    fn four_rotations_and_two_flips_are_identity() {
        let img = gradient(9, 4);
        let mut r = img.clone();
        for _ in 0..4 {
            r = rotate(&r, true);
        }
        assert_eq!(r, img);
        assert_eq!(rotate(&rotate(&img, true), false), img);
        assert_eq!(flip_horizontal(&flip_horizontal(&img)), img);
        assert_eq!(flip_vertical(&flip_vertical(&img)), img);
    }

    #[test]
    fn crop_clips_and_rejects_outside() {
        let img = gradient(10, 10);
        let r = Rect {
            x: 8,
            y: 8,
            w: 50,
            h: 50,
        };
        assert_eq!(crop(&img, r).map(|i| (i.width(), i.height())), Some((2, 2)));
        assert!(crop(
            &img,
            Rect {
                x: 10,
                y: 0,
                w: 1,
                h: 1
            }
        )
        .is_none());
    }

    #[test]
    fn auto_crop_trims_a_border() {
        let img = Image::from_fn(10, 8, |x, y| {
            if (3..6).contains(&x) && (2..7).contains(&y) {
                [200, 0, 0]
            } else {
                [0; 3]
            }
        });
        assert_eq!(
            auto_crop_rect(&img),
            Rect {
                x: 3,
                y: 2,
                w: 3,
                h: 5
            }
        );
    }

    #[test]
    fn quantize_limits_colours_and_keeps_small_palettes() {
        let many = Image::from_fn(64, 64, |x, y| [(x * 4) as u8, (y * 4) as u8, 0]);
        let q = quantize_256(&many);
        let distinct: std::collections::HashSet<_> = q.pixels().iter().collect();
        assert!(distinct.len() <= 256);
        let two = Image::from_fn(4, 4, |x, _| if x < 1 { [9, 9, 9] } else { [200, 1, 2] });
        assert_eq!(quantize_256(&two), two);
    }

    #[test]
    fn algorithms_cope_with_tiny_images_and_respect_the_area() {
        use Algorithm::*;
        for alg in [
            Blur, Sharpen, Edge, Emboss, Oil, Pixelize, Spread, Despeckle,
        ] {
            let one = gradient(1, 1);
            apply(&one, alg, one.bounds());
            let img = gradient(12, 12);
            let area = Rect {
                x: 4,
                y: 4,
                w: 4,
                h: 4,
            };
            let out = apply(&img, alg, area);
            assert_eq!(out.get(0, 0), img.get(0, 0), "{alg:?}");
            assert_eq!(out.get(11, 11), img.get(11, 11), "{alg:?}");
        }
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    #[test]
    fn neutral_settings_change_nothing_and_extremes_stay_in_range() {
        let img = Image::from_fn(16, 16, |x, y| [(x * 16) as u8, (y * 16) as u8, 100]);
        assert_eq!(adjust(&img, Adjust::default()), img);
        for v in [-100, 100] {
            let a = Adjust {
                brightness: v,
                contrast: v,
                gamma: v,
                saturation: v,
                hue: v,
                red: v,
                green: v,
                blue: v,
            };
            assert_eq!(adjust(&img, a).width(), 16);
        }
        assert_eq!(invert(&invert(&img)), img);
    }

    #[test]
    fn paste_and_rotate_stay_inside_the_picture() {
        let black = Image::filled(4, 4, [0; 3]);
        let white = Image::filled(4, 4, [255; 3]);
        let out = paste(&black, &white, 2, 2, 256);
        assert_eq!((out.get(1, 1), out.get(3, 3)), ([0; 3], [255; 3]));
        let area = Rect {
            x: 2,
            y: 2,
            w: 100,
            h: 100,
        };
        assert_eq!(rotate_angle(&white, area, 45.0, true).get(0, 0), [255; 3]);
    }
}
