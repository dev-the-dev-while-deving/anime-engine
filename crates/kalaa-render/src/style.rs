//! The style dials: every look-wide choice of a shot (light, line art, finish), as JSON. A preset is a saved set
//! of dials, and a scene can start from a preset and override any dial.
//!
//! Colours are `#rrggbb` in sRGB, as an artist picks them; the renderer converts them to linear light.

use serde::{Deserialize, Serialize};

/// Most palette entries the renderer accepts (baked into a perceptual OKLab LUT).
pub const MAX_PALETTE: usize = 128;

/// Every dial that shapes the look of a shot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleDials {
    pub name: String,

    /// Internal resolution over output resolution. 2 renders 4 samples per output pixel (finals); 1 is one
    /// sample; below 1 is a fast, soft preview.
    pub render_scale: f32,

    // Line art.
    /// Multiplies every material's hull outline width (`line_width` in the material), 0 turns them off.
    pub hull_lines: f32,
    /// Width of the screen-pass lines (silhouettes, object edges, creases) in output pixels, 0 turns them off.
    pub edge_width: f32,
    /// How dark the screen-pass lines are, 0 (invisible) to 1.
    pub edge_strength: f32,
    /// Colour of the screen-pass lines.
    pub edge_color: String,
    /// Strength of crease lines (sharp folds inside one object), 0 off to 1.
    pub crease_strength: f32,
    /// Folds sharper than this angle get a crease line, degrees.
    pub crease_angle_deg: f32,
    /// Lines thin out with distance: at this many metres from the camera they are at full width, farther away
    /// they shrink (down to 30%). 0 keeps every line at full width.
    pub line_falloff_m: f32,

    // Light.
    /// Key light height above the horizon, degrees.
    pub key_elevation_deg: f32,
    /// Key light direction around the vertical, degrees (0 = from +x, 90 = from +z, the side a default camera looks from).
    pub key_azimuth_deg: f32,
    pub key_color: String,
    /// Key light brightness on lit faces; 1 shows materials' lit colours as picked.
    pub key_intensity: f32,
    /// Multiplies shade colours (the light that reaches shadowed faces).
    pub ambient_color: String,
    /// Added to every material's band softness: 0 keeps hard cel edges.
    pub band_softness: f32,
    /// Objects cast shadows onto each other (and themselves).
    pub cast_shadows: bool,
    /// Blur of cast shadow edges, 0 (hard) to 1.
    pub shadow_softness: f32,
    /// Multiplies every material's rim light.
    pub rim: f32,

    // Background (where nothing is drawn).
    pub sky_top: String,
    pub sky_horizon: String,

    // Finish.
    /// Glow around bright pixels, 0 off.
    pub bloom: f32,
    /// Linear brightness above which pixels glow (1 = white).
    pub bloom_threshold: f32,
    pub saturation: f32,
    pub contrast: f32,
    /// Grade: shadows lifted towards this colour (black = no lift).
    pub lift: String,
    /// Grade: highlights multiplied by this colour (white = no change).
    pub gain: String,
    /// Darkened corners, 0 off to 1.
    pub vignette: f32,
    /// Film grain, 0 off to 1.
    pub grain: f32,
    /// Colours every pixel snaps to, as `#rrggbb`. Empty means full colour (the usual for anime).
    pub palette: Vec<String>,
    /// Ordered dithering strength between palette colours, 0 to 1.
    pub dither: f32,
}

/// Values used for any dial a preset or scene leaves out: a clean TV-anime daylight look.
impl Default for StyleDials {
    fn default() -> Self {
        Self {
            name: "Custom".into(),
            render_scale: 2.0,
            hull_lines: 1.0,
            edge_width: 1.5,
            edge_strength: 1.0,
            edge_color: "#2a1d24".into(),
            crease_strength: 0.6,
            crease_angle_deg: 55.0,
            line_falloff_m: 6.0,
            key_elevation_deg: 40.0,
            key_azimuth_deg: 60.0,
            key_color: "#fff6e8".into(),
            key_intensity: 1.0,
            ambient_color: "#ffffff".into(),
            band_softness: 0.0,
            cast_shadows: true,
            shadow_softness: 0.2,
            rim: 1.0,
            sky_top: "#5d8fd8".into(),
            sky_horizon: "#dceeff".into(),
            bloom: 0.25,
            bloom_threshold: 0.95,
            saturation: 1.0,
            contrast: 1.0,
            lift: "#000000".into(),
            gain: "#ffffff".into(),
            vignette: 0.0,
            grain: 0.0,
            palette: Vec::new(),
            dither: 0.0,
        }
    }
}

/// Built-in presets, as editable JSON files in `crates/kalaa-render/presets/`.
pub const PRESETS: [(&str, &str); 3] = [
    ("tv-anime", include_str!("../presets/tv-anime.json")),
    ("cinematic", include_str!("../presets/cinematic.json")),
    ("preview", include_str!("../presets/preview.json")),
];

impl StyleDials {
    pub fn preset(name: &str) -> Option<Self> {
        Self::preset_json(name).and_then(|v| serde_json::from_value(v).ok())
    }

    /// A preset as a JSON object, for layering a scene's overrides on top.
    pub fn preset_json(name: &str) -> Option<serde_json::Value> {
        PRESETS
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, json)| serde_json::from_str(json).ok())
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// The palette as 0-1 sRGB triples, at most [`MAX_PALETTE`] entries. Entries that aren't valid `#rrggbb` are
    /// skipped.
    pub fn palette_rgb(&self) -> Vec<[f32; 3]> {
        self.palette
            .iter()
            .filter_map(|h| parse_hex(h))
            .take(MAX_PALETTE)
            .collect()
    }

    /// Unit vector pointing towards the key light (y is up).
    pub fn key_dir(&self) -> [f32; 3] {
        let (e, a) = (
            self.key_elevation_deg.to_radians(),
            self.key_azimuth_deg.to_radians(),
        );
        [e.cos() * a.cos(), e.sin(), e.cos() * a.sin()]
    }

    /// Clamp every dial to the range the renderer supports (NaN becomes the default).
    pub fn sanitized(&self) -> Self {
        let d = Self::default();
        let mut s = self.clone();
        let fix = |v: f32, lo: f32, hi: f32, def: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                def
            }
        };
        s.render_scale = fix(s.render_scale, 0.25, 4.0, d.render_scale);
        s.hull_lines = fix(s.hull_lines, 0.0, 8.0, d.hull_lines);
        s.edge_width = fix(s.edge_width, 0.0, 8.0, d.edge_width);
        s.edge_strength = fix(s.edge_strength, 0.0, 1.0, d.edge_strength);
        s.crease_strength = fix(s.crease_strength, 0.0, 1.0, d.crease_strength);
        s.crease_angle_deg = fix(s.crease_angle_deg, 5.0, 175.0, d.crease_angle_deg);
        s.line_falloff_m = fix(s.line_falloff_m, 0.0, 1000.0, d.line_falloff_m);
        s.key_elevation_deg = fix(s.key_elevation_deg, -90.0, 90.0, d.key_elevation_deg);
        s.key_azimuth_deg = fix(s.key_azimuth_deg, -720.0, 720.0, d.key_azimuth_deg);
        s.key_intensity = fix(s.key_intensity, 0.0, 8.0, d.key_intensity);
        s.band_softness = fix(s.band_softness, 0.0, 1.0, d.band_softness);
        s.shadow_softness = fix(s.shadow_softness, 0.0, 1.0, d.shadow_softness);
        s.rim = fix(s.rim, 0.0, 4.0, d.rim);
        s.bloom = fix(s.bloom, 0.0, 4.0, d.bloom);
        s.bloom_threshold = fix(s.bloom_threshold, 0.0, 8.0, d.bloom_threshold);
        s.saturation = fix(s.saturation, 0.0, 3.0, d.saturation);
        s.contrast = fix(s.contrast, 0.2, 3.0, d.contrast);
        s.vignette = fix(s.vignette, 0.0, 1.0, d.vignette);
        s.grain = fix(s.grain, 0.0, 1.0, d.grain);
        s.dither = fix(s.dither, 0.0, 1.0, d.dither);
        s.palette.truncate(MAX_PALETTE);
        s
    }
}

/// `#rrggbb` (or `rrggbb`) to 0-1 sRGB.
pub fn parse_hex(hex: &str) -> Option<[f32; 3]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let c = |i: usize| {
        u8::from_str_radix(&h[i..i + 2], 16)
            .ok()
            .map(|v| v as f32 / 255.0)
    };
    Some([c(0)?, c(2)?, c(4)?])
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `#rrggbb` to linear-light RGB, or `fallback` (already linear) when it doesn't parse.
pub fn hex_linear(hex: &str, fallback: [f32; 3]) -> [f32; 3] {
    parse_hex(hex)
        .map(|c| c.map(srgb_to_linear))
        .unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_load_and_are_in_range() {
        for (name, _) in PRESETS {
            let s =
                StyleDials::preset(name).unwrap_or_else(|| panic!("preset {name} does not parse"));
            assert_eq!(s, s.sanitized(), "preset {name} has dials out of range");
            assert_eq!(s.palette_rgb().len(), s.palette.len());
            assert_eq!(StyleDials::from_json(&s.to_json()).unwrap(), s);
        }
        assert!(StyleDials::preset("no-such-preset").is_none());
    }

    #[test]
    fn missing_dials_take_defaults_and_bad_ones_are_clamped() {
        let s = StyleDials::from_json(r#"{ "render_scale": 99, "bloom": -1 }"#).unwrap();
        assert_eq!(s.edge_width, StyleDials::default().edge_width);
        let c = s.sanitized();
        assert_eq!((c.render_scale, c.bloom), (4.0, 0.0));
        let n = StyleDials {
            saturation: f32::NAN,
            ..Default::default()
        };
        assert_eq!(n.sanitized().saturation, 1.0);
    }

    #[test]
    fn key_light_points_up_and_has_unit_length() {
        let s = StyleDials::default();
        let d = s.key_dir();
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-5 && d[1] > 0.0);
    }
}
