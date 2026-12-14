//! What a camera recorded about a photograph.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use exif::{Exif, In, Tag, Value};

/// Label and value pairs from the file's EXIF block; empty if it has none.
pub fn photo_details(path: &Path) -> Vec<(&'static str, String)> {
    // Only regular files: opening a pipe would hang the viewer.
    if !path.metadata().is_ok_and(|m| m.is_file()) {
        return Vec::new();
    }
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    read(&mut BufReader::new(file)).map_or_else(Vec::new, |e| describe(&e))
}

fn read<R: Read + Seek>(r: &mut BufReader<R>) -> Option<Exif> {
    exif::Reader::new().read_from_container(r).ok()
}

/// One field as text, without quotes or control characters, and not so long
/// that it swamps the window.
fn text(exif: &Exif, tag: Tag) -> Option<String> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    let s = match &field.value {
        Value::Ascii(parts) => String::from_utf8_lossy(parts.first()?).into_owned(),
        _ => field.display_value().with_unit(exif).to_string(),
    };
    let s: String = s.chars().filter(|c| !c.is_control()).take(48).collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

fn describe(exif: &Exif) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    let make = text(exif, Tag::Make);
    let model = text(exif, Tag::Model);
    let camera = match (make, model) {
        // Many models repeat the maker's name.
        (Some(make), Some(model)) => {
            let first = make.split_whitespace().next().unwrap_or_default();
            if model.to_lowercase().starts_with(&first.to_lowercase()) {
                Some(model)
            } else {
                Some(format!("{make} {model}"))
            }
        }
        (make, model) => model.or(make),
    };
    if let Some(c) = camera {
        rows.push(("Camera:", c));
    }
    if let Some(t) = text(exif, Tag::DateTimeOriginal).or_else(|| text(exif, Tag::DateTime)) {
        // EXIF writes dates with colons.
        rows.push(("Taken:", t.replacen(':', "-", 2)));
    }
    let exposure: Vec<String> = [
        Tag::ExposureTime,
        Tag::FNumber,
        Tag::PhotographicSensitivity,
        Tag::FocalLength,
    ]
    .into_iter()
    .filter_map(|tag| {
        let s = text(exif, tag)?;
        Some(if tag == Tag::PhotographicSensitivity {
            format!("ISO {s}")
        } else {
            s
        })
    })
    .collect();
    if !exposure.is_empty() {
        rows.push(("Exposure:", exposure.join("  ")));
    }
    if let Some(lens) = text(exif, Tag::LensModel) {
        rows.push(("Lens:", lens));
    }
    let place =
        |value, reference| Some(format!("{} {}", text(exif, value)?, text(exif, reference)?));
    let latitude = place(Tag::GPSLatitude, Tag::GPSLatitudeRef);
    let longitude = place(Tag::GPSLongitude, Tag::GPSLongitudeRef);
    if let (Some(a), Some(b)) = (latitude, longitude) {
        rows.push(("Location:", format!("{a}, {b}")));
    }
    rows
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use exif::experimental::Writer;
    use exif::{Field, Rational};

    use super::*;

    #[test]
    fn camera_fields_are_read_tidily() {
        let field = |tag, value| Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        };
        let ascii = |s: &str| Value::Ascii(vec![s.as_bytes().to_vec()]);
        let fields = [
            field(Tag::Make, ascii("Canon")),
            field(Tag::Model, ascii("Canon EOS R6")),
            field(Tag::DateTimeOriginal, ascii("2026:05:04 10:11:12")),
            field(
                Tag::ExposureTime,
                Value::Rational(vec![Rational { num: 1, denom: 200 }]),
            ),
        ];
        let mut writer = Writer::new();
        fields.iter().for_each(|f| writer.push_field(f));
        let mut tiff = Cursor::new(Vec::new());
        writer.write(&mut tiff, false).unwrap();
        tiff.set_position(0);
        let rows = describe(&read(&mut BufReader::new(tiff)).unwrap());
        assert_eq!(
            rows,
            [
                ("Camera:", "Canon EOS R6".to_owned()),
                ("Taken:", "2026-05-04 10:11:12".to_owned()),
                ("Exposure:", "1/200 s".to_owned()),
            ]
        );
        assert!(photo_details(Path::new("/nonexistent")).is_empty());
    }
}
