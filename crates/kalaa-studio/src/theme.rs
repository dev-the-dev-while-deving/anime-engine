//! The Studio's look: a dark workspace so the picture is the brightest thing on screen, one sakura accent.

use egui::{Color32, CornerRadius, Stroke, Visuals};

pub const ACCENT: Color32 = Color32::from_rgb(0xff, 0x8f, 0xb3);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x3a, 0x2a, 0x36);
pub const BG: Color32 = Color32::from_rgb(0x14, 0x15, 0x1a);
pub const PANEL: Color32 = Color32::from_rgb(0x1b, 0x1c, 0x22);
pub const RAISED: Color32 = Color32::from_rgb(0x24, 0x26, 0x2e);
pub const LINE: Color32 = Color32::from_rgb(0x2c, 0x2e, 0x37);
pub const TEXT: Color32 = Color32::from_rgb(0xe4, 0xe6, 0xec);
pub const MUTED: Color32 = Color32::from_rgb(0x9e, 0xa3, 0xb0);
pub const GOOD: Color32 = Color32::from_rgb(0x8f, 0xe3, 0xdb);
pub const WARN: Color32 = Color32::from_rgb(0xff, 0xcf, 0x7a);
/// Track colours by kind of track.
pub const CAMERA: Color32 = Color32::from_rgb(0x9d, 0xbd, 0xff);
pub const POSE: Color32 = Color32::from_rgb(0x7a, 0xa7, 0xff);
pub const FACE: Color32 = Color32::from_rgb(0xc4, 0x9b, 0xff);
pub const FX: Color32 = Color32::from_rgb(0xff, 0x8f, 0xb3);
pub const MOVE: Color32 = Color32::from_rgb(0x5c, 0xc8, 0xc0);

pub fn apply(ctx: &egui::Context) {
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = RAISED;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, LINE);
    let r = CornerRadius::same(6);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x30, 0x32, 0x3c);
    v.widgets.active.weak_bg_fill = ACCENT_DIM;
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.slider_trailing_fill = true;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.slider_width = 150.0;
    });
}
