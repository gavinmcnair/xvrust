//! Image model, file I/O and pixel operations for xvrust. No UI code lives here.

mod animate;
mod colour;
mod comments;
mod details;
mod formats;
mod io;
pub mod ops;
mod order;
mod resample;
mod save;
mod thumb;

pub use animate::{animation, AnimationFrame};
pub use comments::comments;
pub use details::photo_details;
pub use io::{load, load_bytes, load_page, read, save, Error, Loaded, SaveFormat, MAX_PIXELS};
pub use order::{natural_order, supported_extension};
pub use resample::{resample, Filter, Region};
pub use thumb::thumbnail;

/// An RGB pixel.
pub type Rgb = [u8; 3];

/// A rectangle in image coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// An 8-bit-per-channel RGB image. The buffer always holds `width * height` pixels.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Vec<Rgb>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

impl Image {
    /// An image filled with one colour. Dimensions are raised to at least 1.
    pub fn filled(width: u32, height: u32, colour: Rgb) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        Self {
            width,
            height,
            pixels: vec![colour; width as usize * height as usize],
        }
    }

    /// Build an image by calling `f(x, y)` for every pixel.
    pub fn from_fn(width: u32, height: u32, mut f: impl FnMut(u32, u32) -> Rgb) -> Self {
        let mut img = Self::filled(width, height, [0; 3]);
        let w = img.width;
        for (i, p) in img.pixels.iter_mut().enumerate() {
            *p = f(i as u32 % w, i as u32 / w);
        }
        img
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[Rgb] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [Rgb] {
        &mut self.pixels
    }

    /// Pixel at `(x, y)`; coordinates outside the image are clamped to the edge.
    pub fn get(&self, x: i64, y: i64) -> Rgb {
        let x = x.clamp(0, i64::from(self.width) - 1) as usize;
        let y = y.clamp(0, i64::from(self.height) - 1) as usize;
        self.pixels[y * self.width as usize + x]
    }

    /// The part of `r` that lies inside the image, if any.
    pub fn clip(&self, r: Rect) -> Option<Rect> {
        if r.x >= self.width || r.y >= self.height || r.w == 0 || r.h == 0 {
            return None;
        }
        Some(Rect {
            w: r.w.min(self.width - r.x),
            h: r.h.min(self.height - r.y),
            ..r
        })
    }

    /// The whole image as a rectangle.
    pub fn bounds(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.width,
            h: self.height,
        }
    }
}
