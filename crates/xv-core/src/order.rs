//! Which files belong in a folder listing, and in what order.

use std::cmp::Ordering;
use std::path::Path;

/// Extensions of the formats we can read, lower case.
const EXTENSIONS: &[&str] = &[
    "3fr", "arw", "avif", "bmp", "cr2", "cr3", "crw", "dcr", "dds", "dng", "eps", "erf", "exr",
    "fax", "ff", "fits", "fts", "g3", "gif", "hdr", "heic", "heif", "hips", "icns", "ico", "iff",
    "ilbm", "j2k", "jfif", "jp2", "jpe", "jpeg", "jpg", "jxl", "kdc", "lbm", "mac", "mef", "mrw",
    "nef", "nrw", "orf", "pbm", "pcx", "pdf", "pef", "pgm", "pm", "png", "pnm", "ppm", "ps", "psb",
    "psd", "qoi", "raf", "ras", "raw", "rgb", "rle", "rw2", "sgi", "srf", "srw", "sun", "svg",
    "svgz", "tga", "tif", "tiff", "vic", "wbmp", "webp", "x3f", "xbm", "xpm",
];

/// Does the name look like a picture? Compression suffixes are looked through.
pub fn supported_extension(path: &Path) -> bool {
    let lower = |p: &Path| {
        p.extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    };
    let mut ext = lower(path);
    if matches!(ext.as_str(), "gz" | "bz2" | "xz" | "zst") {
        ext = lower(&path.with_extension(""));
    }
    EXTENSIONS.contains(&ext.as_str())
}

/// Compare names as people do: `photo2` before `photo10`, case ignored.
pub fn natural_order(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let number = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(d) = it.next_if(char::is_ascii_digit) {
                        if !digits.is_empty() || d != '0' {
                            digits.push(d);
                        }
                    }
                    digits
                };
                let (m, n) = (number(&mut x), number(&mut y));
                // Longer means larger once leading zeros are gone.
                let order = (m.len(), &m).cmp(&(n.len(), &n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(p), Some(q)) => {
                let order = p.to_lowercase().cmp(q.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_sort_by_value() {
        let mut names = [
            "b.png",
            "img10.jpg",
            "Img2.jpg",
            "img002.jpg",
            "a.png",
            "img1.jpg",
        ];
        names.sort_by(|a, b| natural_order(a, b));
        assert_eq!(
            names,
            [
                "a.png",
                "b.png",
                "img1.jpg",
                "Img2.jpg",
                "img002.jpg",
                "img10.jpg"
            ]
        );
    }

    #[test]
    fn compressed_pictures_count() {
        assert!(supported_extension(Path::new("a/B.JPG")));
        assert!(supported_extension(Path::new("x.xbm.gz")));
        assert!(!supported_extension(Path::new("notes.txt")));
        assert!(!supported_extension(Path::new("x.tar.gz")));
    }
}
