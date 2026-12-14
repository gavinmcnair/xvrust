//! Embedded colour profiles. Screens here are taken to be sRGB, so pictures in
//! a wider space (most phone photos) are converted rather than shown as they are.

use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

use crate::Rgb;

/// Convert `pixels` from the space `icc` describes to sRGB. A profile we cannot
/// use leaves them alone.
pub(crate) fn to_srgb(pixels: &mut [Rgb], icc: &[u8]) {
    let Ok(profile) = ColorProfile::new_from_slice(icc) else {
        return;
    };
    if profile.color_space != DataColorSpace::Rgb {
        return;
    }
    let Ok(transform) = profile.create_transform_8bit(
        Layout::Rgb,
        &ColorProfile::new_srgb(),
        Layout::Rgb,
        TransformOptions::default(),
    ) else {
        return;
    };
    let mut out = [0u8; 3 * 1024];
    for chunk in pixels.chunks_mut(1024) {
        let out = &mut out[..chunk.len() * 3];
        if transform.transform(chunk.as_flattened(), out).is_err() {
            return;
        }
        chunk.as_flattened_mut().copy_from_slice(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_gamut_profile_changes_colours_and_keeps_greys() {
        let p3 = ColorProfile::new_display_p3().encode().unwrap();
        let mut pixels = vec![[200, 100, 50]; 3000];
        pixels[2999] = [128; 3];
        to_srgb(&mut pixels, &p3);
        // The same numbers mean a more saturated colour in P3.
        assert!(pixels[0][0] > 205 && pixels[0][2] < 45, "{:?}", pixels[0]);
        assert_eq!(pixels[0], pixels[2998]);
        assert!(pixels[2999].iter().all(|&v| v.abs_diff(128) <= 1));
        let mut same = vec![[1, 2, 3]];
        to_srgb(&mut same, b"not a profile");
        assert_eq!(same, [[1, 2, 3]]);
    }
}
