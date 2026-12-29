//! Oklab colour space conversions.
//!
//! Ported from Microsoft's `edit` (`crates/edit/src/oklab.rs`, MIT License,
//! Copyright (c) Microsoft Corporation). <https://github.com/microsoft/edit>
//! Oklab is defined at <https://bottosson.github.io/posts/oklab/>.
//!
//! Oklab is perceptually uniform, unlike sRGB, so raising a colour's lightness
//! keeps its hue and saturation far better than a naive "lerp toward white".

#![allow(clippy::excessive_precision)]

/// Convert a packed `0xRRGGBB` sRGB colour to Oklab `[L, a, b]`.
pub fn rgb_to_oklab(color: u32) -> [f32; 3] {
    let r = srgb_to_linear(((color >> 16) & 0xFF) as u8);
    let g = srgb_to_linear(((color >> 8) & 0xFF) as u8);
    let b = srgb_to_linear((color & 0xFF) as u8);

    let l = 0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_993 * b;
    let m = 0.211_903_5 * r + 0.680_699_55 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    [
        0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_,
        1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_,
        0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_,
    ]
}

/// Convert Oklab `[L, a, b]` back to a packed `0xRRGGBB` sRGB colour.
pub fn oklab_to_rgb(lab: [f32; 3]) -> u32 {
    let [l, a, b] = lab;
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let r = linear_to_srgb(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s);
    let g = linear_to_srgb(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s);
    let b = linear_to_srgb(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s);

    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

/// Raise the lightness of a packed `0xRRGGBB` colour to at least
/// `min_lightness`, keeping its hue and chroma. Colours already at or above
/// the target are returned unchanged.
pub fn lighten(color: u32, min_lightness: f32) -> u32 {
    let mut lab = rgb_to_oklab(color);
    if lab[0] >= min_lightness {
        return color;
    }
    lab[0] = min_lightness;
    oklab_to_rgb(lab)
}

/// Lower the lightness of a packed `0xRRGGBB` colour to at most
/// `max_lightness`, keeping its hue and chroma. Colours already at or below
/// the target are returned unchanged.
pub fn darken(color: u32, max_lightness: f32) -> u32 {
    let mut lab = rgb_to_oklab(color);
    if lab[0] <= max_lightness {
        return color;
    }
    lab[0] = max_lightness;
    oklab_to_rgb(lab)
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_primary_colours() {
        for color in [
            0x000000u32,
            0xFFFFFF,
            0xFF0000,
            0x00FF00,
            0x0000FF,
            0x123456,
        ] {
            let round_trip = oklab_to_rgb(rgb_to_oklab(color));
            // Allow a rounding error of one step per channel.
            for shift in [16, 8, 0] {
                let a = (color >> shift) & 0xFF;
                let b = (round_trip >> shift) & 0xFF;
                assert!(
                    a.abs_diff(b) <= 1,
                    "colour {color:06X} shifted at {shift}: {a} vs {b}"
                );
            }
        }
    }

    #[test]
    fn lighten_only_raises_dark_colours() {
        // Already bright: unchanged.
        assert_eq!(lighten(0xFFCC00, 0.72), 0xFFCC00);
        // Dark navy becomes visibly brighter.
        let adapted = lighten(0x000080, 0.72);
        assert_ne!(adapted, 0x000080);
        let lum = ((adapted >> 16) & 0xFF) + ((adapted >> 8) & 0xFF) + (adapted & 0xFF);
        assert!(lum > 300, "expected a brighter colour, got {adapted:06X}");
        // Hue is roughly preserved (blue dominates).
        assert!((adapted & 0xFF) > ((adapted >> 16) & 0xFF));
    }

    #[test]
    fn darken_only_lowers_bright_colours() {
        // Already dark: unchanged.
        assert_eq!(darken(0x202020, 0.38), 0x202020);
        // Pale yellow becomes visibly darker but keeps the yellow tint.
        let adapted = darken(0xFEFDE0, 0.38);
        assert_ne!(adapted, 0xFEFDE0);
        let lum = ((adapted >> 16) & 0xFF) + ((adapted >> 8) & 0xFF) + (adapted & 0xFF);
        assert!(lum < 250, "expected a darker colour, got {adapted:06X}");
        assert!(
            ((adapted >> 16) & 0xFF) > (adapted & 0xFF),
            "expected warm hue to survive, got {adapted:06X}"
        );
    }
}
