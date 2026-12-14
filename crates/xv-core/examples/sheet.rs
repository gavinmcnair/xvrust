//! Put thumbnails of the files named on one sheet: `sheet OUT.png FILES...`

use xv_core::{ops, Image, SaveFormat};

fn main() -> Result<(), xv_core::Error> {
    let mut args = std::env::args_os().skip(1);
    let Some(out) = args.next() else {
        return Ok(());
    };
    let files: Vec<_> = args.collect();
    let (cell, across) = (300u32, 4u32);
    let down = (files.len() as u32).div_ceil(across).max(1);
    let mut thumbs = Vec::new();
    for f in &files {
        let img = xv_core::load(f.as_ref())?.image;
        let long = img.width().max(img.height());
        let (w, h) = (img.width() * cell / long, img.height() * cell / long);
        thumbs.push(ops::scale_smooth(&img, w.max(1), h.max(1)));
    }
    let sheet = Image::from_fn(cell * across, cell * down, |x, y| {
        let i = (y / cell * across + x / cell) as usize;
        match thumbs.get(i) {
            Some(t) if x % cell < t.width() && y % cell < t.height() => {
                t.get((x % cell).into(), (y % cell).into())
            }
            _ => [128, 0, 128],
        }
    });
    xv_core::save(&sheet, out.as_ref(), SaveFormat::Png, false).map(drop)
}
