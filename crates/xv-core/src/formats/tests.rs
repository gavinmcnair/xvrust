use super::*;

const RED: Rgb = [255, 0, 0];
const WHITE: Rgb = [255; 3];
const BLACK: Rgb = [0; 3];

fn be(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}

fn check(data: &[u8], ext: &str, format: &str, size: (u32, u32), pixels: &[Rgb]) {
    let d = decode_plain(data, ext).unwrap_or_else(|e| panic!("{format}: {e}"));
    assert_eq!(d.format, format);
    assert_eq!((d.width, d.height), size, "{format}");
    assert_eq!(&d.pixels[..pixels.len()], pixels, "{format}");
}

const XBM: &[u8] = b"#define t_width 3\n#define t_height 1\nstatic char t_bits[] = { 0x05 };\n";
const XPM: &[u8] = b"/* XPM */\nstatic char *t[] = {\n\"2 1 2 1\",\n\"a c #ff0000\",\n\
\"b c white\",\n\"ab\"};\n";

fn sun() -> Vec<u8> {
    let mut v = be(&[0x59a6_6a95, 2, 1, 24, 6, 1, 0, 0]);
    v.extend([0, 0, 255, 255, 255, 255]);
    v
}

fn pcx() -> Vec<u8> {
    let mut v = vec![0; 128];
    v[..4].copy_from_slice(&[10, 5, 1, 8]);
    v[8] = 1; // xmax
    v[65] = 3; // planes
    v[66] = 2; // bytes per line
    v.extend([0xc2, 255, 0xc1, 255, 0, 0xc1, 255, 0]);
    v
}

fn sgi() -> Vec<u8> {
    let mut v = vec![0; 512];
    v[..12].copy_from_slice(&[1, 0xda, 0, 1, 0, 3, 0, 1, 0, 1, 0, 3]);
    v.extend([255, 0, 0]);
    v
}

fn ilbm() -> Vec<u8> {
    let mut v = b"FORM\0\0\0\0ILBM".to_vec();
    v.extend(b"BMHD");
    v.extend(be(&[20]));
    let mut hd = [0u8; 20];
    hd[1] = 2; // width
    hd[3] = 1; // height
    hd[8] = 1; // planes
    hd[10] = 1; // packed
    v.extend(hd);
    v.extend(b"CMAP");
    v.extend(be(&[6]));
    v.extend([255, 0, 0, 255, 255, 255]);
    v.extend(b"BODY");
    v.extend(be(&[3]));
    v.extend([1, 0x40, 0]);
    v
}

fn fits() -> Vec<u8> {
    let card = |s: &str| format!("{s:<80}");
    let mut text: String = [
        "SIMPLE  =                    T",
        "BITPIX  =                    8",
        "NAXIS   =                    2",
        "NAXIS1  =                    2",
        "NAXIS2  =                    1",
        "END",
    ]
    .iter()
    .map(|s| card(s))
    .collect();
    while text.len() < 2880 {
        text.push(' ');
    }
    let mut v = text.into_bytes();
    v.extend([10, 20]);
    v
}

fn pm() -> Vec<u8> {
    let mut v = b"VIEW".to_vec();
    v.extend(be(&[3, 1, 1, 1, 0x8001, 0]));
    v.extend([255, 0, 0]);
    v
}

fn rle() -> Vec<u8> {
    // 2x1, three channels, no background, no map: then one run per channel.
    let mut v = vec![0x52, 0xcc, 0, 0, 0, 0, 2, 0, 1, 0, 2, 3, 8, 0, 8, 0];
    for (channel, value) in [(0, 255), (1, 0), (2, 0)] {
        v.extend([2, channel, 6, 1, value, 0]);
    }
    v.extend([7, 0]);
    v
}

/// 2x1 RGB: red then white, stored plane by plane.
fn psd(packed: bool) -> Vec<u8> {
    let mut v = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
    v.extend(be(&[1, 2]));
    v.extend([0, 8, 0, 3]);
    v.extend(be(&[0, 0, 0]));
    v.extend([0, u8::from(packed)]);
    let planes = [[255, 255], [0, 255], [0, 255]];
    if packed {
        v.extend([0, 3].repeat(3));
    }
    for plane in planes {
        if packed {
            v.push(1);
        }
        v.extend(plane);
    }
    v
}

fn samples() -> Vec<(Vec<u8>, &'static str)> {
    vec![
        (psd(false), "psd"),
        (psd(true), "psd"),
        (XBM.to_vec(), "xbm"),
        (XPM.to_vec(), "xpm"),
        (sun(), "ras"),
        (pcx(), "pcx"),
        (sgi(), "sgi"),
        (ilbm(), "iff"),
        (fits(), "fits"),
        (pm(), "pm"),
        (rle(), "rle"),
        (vec![0, 0, 3, 1, 0xa0], "wbmp"),
        (vec![0; 6912], "scr"),
    ]
}

#[test]
fn old_formats_decode() {
    for packed in [false, true] {
        check(&psd(packed), "", "Photoshop", (2, 1), &[RED, WHITE]);
    }
    check(XBM, "", "XBM", (3, 1), &[BLACK, WHITE, BLACK]);
    check(XPM, "", "XPM", (2, 1), &[RED, WHITE]);
    check(&sun(), "", "Sun raster", (2, 1), &[RED, WHITE]);
    check(&pcx(), "", "PCX", (2, 1), &[WHITE, RED]);
    check(&sgi(), "", "SGI", (1, 1), &[RED]);
    check(&ilbm(), "", "IFF ILBM", (2, 1), &[RED, WHITE]);
    check(&fits(), "", "FITS", (2, 1), &[BLACK, WHITE]);
    check(&pm(), "", "PM", (1, 1), &[RED]);
    check(&rle(), "", "Utah RLE", (2, 1), &[RED, RED]);
    check(
        &[0, 0, 3, 1, 0xa0],
        "wbmp",
        "WBMP",
        (3, 1),
        &[WHITE, BLACK, WHITE],
    );
    check(&vec![0; 6912], "scr", "ZX Spectrum", (256, 192), &[BLACK]);
}

#[test]
fn svg_renders_and_cannot_read_other_files() {
    let secret = std::env::temp_dir().join(format!("xvr-secret-{}.png", std::process::id()));
    let red = crate::Image::filled(4, 4, RED);
    crate::save(&red, &secret, crate::SaveFormat::Png, false).unwrap();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="300">
        <image href="{}" width="300" height="300"/></svg>"#,
        secret.display()
    );
    let d = decode_plain(svg.as_bytes(), "svg").unwrap();
    assert_eq!((d.format, d.pixels[0]), ("SVG", WHITE));
    std::fs::remove_file(secret).unwrap();
}

#[test]
fn compressed_files_are_unwrapped() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(XBM).unwrap();
    let (d, _) = decode(&gz.finish().unwrap(), "xbm", 0).unwrap();
    assert_eq!((d.format, d.width), ("XBM", 3));
    let mut xz = Vec::new();
    lzma_rs::xz_compress(&mut &XPM[..], &mut xz).unwrap();
    let (d, _) = decode(&xz, "xpm", 0).unwrap();
    assert_eq!((d.format, d.pixels[0]), ("XPM", RED));
}

/// Truncations and random corruption must give errors, never panics. The
/// decoders are called directly so that the panic guard cannot hide one.
#[test]
fn damaged_old_files_do_not_panic() {
    let mut seed = 0x9e37_79b9u32;
    let mut rand = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % n.max(1)
    };
    for (good, ext) in samples() {
        for len in 0..good.len().min(700) {
            let _ = legacy::try_decode(&good[..len], ext);
        }
        for _ in 0..800 {
            let mut bad = good.clone();
            for _ in 0..1 + rand(4) {
                // Headers are where the interesting values are.
                let at = rand(bad.len().min(48));
                bad[at] = [0, 1, 0x7f, 0x80, 0xff, rand(256) as u8][rand(6)];
            }
            let _ = legacy::try_decode(&bad, ext);
        }
    }
}

/// A 32x24 picture: left half red, right half white.
fn halves() -> Vec<u8> {
    (0..24)
        .flat_map(|_| (0..32).flat_map(|x| if x < 16 { RED } else { WHITE }))
        .collect()
}

fn check_halves(d: &Decoded, tolerance: u8) {
    assert_eq!((d.width, d.height), (32, 24), "{}", d.format);
    for (at, want) in [(12 * 32 + 4, RED), (12 * 32 + 28, WHITE)] {
        let got = d.pixels[at];
        assert!(
            got.iter()
                .zip(want)
                .all(|(g, w)| g.abs_diff(w) <= tolerance),
            "{}: {got:?} is not {want:?}",
            d.format
        );
    }
}

#[test]
fn avif_decodes() {
    use image::ImageEncoder;
    let mut file = Vec::new();
    image::codecs::avif::AvifEncoder::new(&mut file)
        .write_image(&halves(), 32, 24, image::ExtendedColorType::Rgb8)
        .unwrap();
    let d = decode_plain(&file, "avif").unwrap();
    assert_eq!(d.format, "AVIF");
    check_halves(&d, 12);
}

#[test]
fn jpeg_xl_decodes() {
    use zune_core::{bit_depth::BitDepth, colorspace::ColorSpace, options::EncoderOptions};
    let data = halves();
    let options = EncoderOptions::new(32, 24, ColorSpace::RGB, BitDepth::Eight);
    let mut file = Vec::new();
    zune_jpegxl::JxlSimpleEncoder::new(&data, options)
        .encode(&mut file)
        .unwrap();
    let d = decode_plain(&file, "jxl").unwrap();
    assert_eq!(d.format, "JPEG XL");
    check_halves(&d, 0);
}

#[test]
fn every_frame_of_an_animation_can_be_read() {
    let mut file = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut file);
        for colour in [[255, 0, 0, 255], [255, 255, 255, 255]] {
            let frame = image::RgbaImage::from_pixel(4, 4, image::Rgba(colour));
            encoder.encode_frame(image::Frame::new(frame)).unwrap();
        }
    }
    for (page, want) in [(0, RED), (1, WHITE)] {
        let (d, pages) = decode(&file, "gif", page).unwrap();
        assert_eq!((pages, d.pixels[0]), (2, want));
    }
    assert!(decode(&file, "gif", 2).is_err());
    for n in 0..file.len() {
        pages::count(&file[..n]);
    }
}

#[test]
fn fax_lines_decode() {
    // Two all-white lines: EOL, then a white run of 1728 (make-up + zero).
    let line = "000000000001010011011".to_owned() + "00110101";
    let bits = line.repeat(2) + &"000000000001".repeat(6);
    let file: Vec<u8> = bits
        .as_bytes()
        .chunks(8)
        .map(|c| (0..8).fold(0, |v, i| v << 1 | u8::from(c.get(i) == Some(&b'1'))))
        .collect();
    let d = decode_plain(&file, "g3").unwrap();
    // The end-of-page marker may add blank lines.
    assert_eq!((d.format, d.width), ("G3 fax", 1728));
    assert!(d.height >= 2);
    assert_eq!(d.pixels[100], WHITE);
}

#[test]
fn scientific_formats_decode() {
    let hips = b"a\nb\n1\ndate\n1\n2\n8\n0\n0\nhistory\n.\n\x00\xff";
    check(hips, "hips", "HIPS", (2, 1), &[BLACK, WHITE]);
    let mut vicar = format!("{:<64}", "LBLSIZE=64 FORMAT='BYTE' NL=1 NS=2").into_bytes();
    vicar.extend([0, 255]);
    check(&vicar, "", "VICAR", (2, 1), &[BLACK, WHITE]);
}
