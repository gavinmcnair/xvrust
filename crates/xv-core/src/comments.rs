//! The text comments stored in JPEG, PNG, GIF and PNM files.

/// Every comment found, one entry per comment. Unknown files have none.
pub fn comments(data: &[u8]) -> Vec<String> {
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\0', ": ");
    let mut out = Vec::new();
    if data.starts_with(&[0xff, 0xd8]) {
        let mut at = 2;
        while let Some(&[0xff, marker, hi, lo]) = data.get(at..at + 4) {
            let len = usize::from(u16::from_be_bytes([hi, lo]));
            // Compressed data follows the start-of-scan marker.
            if marker == 0xda || len < 2 {
                break;
            }
            if marker == 0xfe {
                if let Some(b) = data.get(at + 4..at + 2 + len) {
                    out.push(text(b));
                }
            }
            at += 2 + len;
        }
    } else if data.starts_with(b"\x89PNG") {
        let mut at = 8;
        while let Some(head) = data.get(at..at + 8) {
            let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
            let Some(body) = data.get(at + 8..).and_then(|d| d.get(..len)) else {
                break;
            };
            if &head[4..] == b"tEXt" {
                out.push(text(body));
            }
            at += 12 + len;
        }
    } else if data.starts_with(b"GIF8") {
        // Comment extensions: 21 FE, then length-prefixed blocks.
        let mut at = 13;
        if let Some(&flags) = data.get(10) {
            if flags & 0x80 != 0 {
                at += 3 << ((flags & 7) + 1);
            }
        }
        while let Some(&kind) = data.get(at) {
            let (comment, start) = match (kind, data.get(at + 1)) {
                (0x21, Some(&label)) => (label == 0xfe, at + 2),
                (0x2c, _) => {
                    let Some(&flags) = data.get(at + 9) else {
                        break;
                    };
                    let table = if flags & 0x80 != 0 {
                        3 << ((flags & 7) + 1)
                    } else {
                        0
                    };
                    (false, at + 11 + table)
                }
                _ => break,
            };
            at = start;
            let mut body = Vec::new();
            while let Some(&n) = data.get(at) {
                let next = at + 1 + usize::from(n);
                if comment {
                    body.extend_from_slice(data.get(at + 1..next).unwrap_or_default());
                }
                at = next;
                if n == 0 {
                    break;
                }
            }
            if comment {
                out.push(text(&body));
            }
        }
    } else if matches!(data.get(..2), Some([b'P', b'1'..=b'7'])) {
        out.extend(
            data.split(|&b| b == b'\n')
                .take(64)
                .filter_map(|l| l.strip_prefix(b"#"))
                .map(|l| text(l.trim_ascii())),
        );
    }
    out.truncate(1000);
    out
}

#[cfg(test)]
mod tests {
    use super::comments;

    #[test]
    fn finds_comments_and_survives_truncation() {
        let jpeg = b"\xff\xd8\xff\xfe\0\x07hello\xff\xd9";
        assert_eq!(comments(jpeg), ["hello"]);
        assert_eq!(comments(b"P5\n# made here\n1 1\n255\n\0"), ["made here"]);
        for n in 0..jpeg.len() {
            comments(&jpeg[..n]);
        }
        let gif = b"GIF89a\x01\0\x01\0\0\0\0\x21\xfe\x02hi\0\x3b";
        assert_eq!(comments(gif), ["hi"]);
        for n in 0..gif.len() {
            comments(&gif[..n]);
        }
    }
}
