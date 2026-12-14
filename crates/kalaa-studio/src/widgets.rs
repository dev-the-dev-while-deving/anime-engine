//! The controls every panel shares: a value with its key diamond. A value that is animated is keyed at the
//! playhead when it changes; one that is not changes the shot itself.

use std::ops::RangeInclusive;

use egui::{RichText, Ui};
use kalaa_anim::KeyValue;
use serde_json::{json, Value};

use crate::app::Studio;
use crate::theme;

const LABEL_W: f32 = 104.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyMark {
    /// Not animated.
    Still,
    /// Animated, with no key on this frame.
    Animated,
    /// A key on this frame.
    OnKey,
}

pub fn key_mark(app: &Studio, target: &str) -> KeyMark {
    match app.doc.clip.track(target) {
        Some(tr) if !tr.keys.is_empty() => {
            let snap = 0.5 / app.fps();
            if tr.keys.iter().any(|k| (k.t - app.t).abs() <= snap) {
                KeyMark::OnKey
            } else {
                KeyMark::Animated
            }
        }
        _ => KeyMark::Still,
    }
}

/// The diamond beside a value: click to key the value on this frame; right-click to remove the key or the
/// whole animation.
pub fn key_button(app: &mut Studio, ui: &mut Ui, target: &str, current: &Value) {
    let mark = key_mark(app, target);
    let (filled, color, tip) = match mark {
        KeyMark::OnKey => (true, theme::ACCENT, "Keyed on this frame. Right-click to remove."),
        KeyMark::Animated => (false, theme::ACCENT, "Animated. Click to key this value on this frame."),
        KeyMark::Still => (false, theme::MUTED, "Click to animate: key this value on this frame."),
    };
    let (rect, r) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), egui::Sense::click());
    let c = rect.center();
    let s = if r.hovered() { 5.5 } else { 4.5 };
    let pts = vec![c + egui::vec2(0.0, -s), c + egui::vec2(s, 0.0), c + egui::vec2(0.0, s), c + egui::vec2(-s, 0.0)];
    let fill = if filled { color } else { egui::Color32::TRANSPARENT };
    ui.painter().add(egui::Shape::convex_polygon(pts, fill, egui::Stroke::new(1.3, color)));
    let r = r.on_hover_text(tip);
    if r.clicked() {
        if let Some(v) = KeyValue::from_json(current) {
            app.doc.key_value(target, app.t, v, None);
        }
    }
    r.context_menu(|ui| {
        if ui.add_enabled(mark == KeyMark::OnKey, egui::Button::new("Remove the key on this frame")).clicked() {
            remove_key_at(app, target);
            ui.close();
        }
        if ui.add_enabled(mark != KeyMark::Still, egui::Button::new("Remove the animation (keep this value)")).clicked()
        {
            remove_animation(app, target, current.clone());
            ui.close();
        }
    });
}

pub fn remove_key_at(app: &mut Studio, target: &str) {
    let (t, snap) = (app.t, 0.5 / app.fps());
    app.doc.edit(&format!("remove key {target}"), None, |clip| {
        let tr = clip.track_mut(target);
        tr.keys.retain(|k| (k.t - t).abs() > snap);
    });
    app.doc.selected_keys.clear();
}

pub fn remove_animation(app: &mut Studio, target: &str, keep: Value) {
    app.doc.edit(&format!("remove animation {target}"), None, |clip| {
        clip.tracks.retain(|t| t.target != target);
        if target != "camera.shake" {
            let _ = kalaa_anim::set_path(&mut clip.shot, target, keep);
        }
    });
    app.doc.selected_keys.clear();
}

fn label(ui: &mut Ui, text: &str) {
    ui.add_sized([LABEL_W, 18.0], egui::Label::new(RichText::new(text).color(theme::MUTED)).truncate());
}

pub fn as_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
}

pub fn as_vec3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

/// A number: slider, key diamond. `value` is what it is now (at the playhead).
pub fn scalar(app: &mut Studio, ui: &mut Ui, text: &str, target: &str, value: f64, range: RangeInclusive<f64>) {
    ui.horizontal(|ui| {
        key_button(app, ui, target, &json!(value));
        label(ui, text);
        let mut v = value;
        if ui.add(egui::Slider::new(&mut v, range)).changed() {
            change(app, target, json!(v));
        }
    });
}

/// Three numbers (a position, a rotation in degrees).
pub fn vec3(app: &mut Studio, ui: &mut Ui, text: &str, target: &str, value: [f64; 3], speed: f64) {
    ui.horizontal(|ui| {
        key_button(app, ui, target, &json!(value));
        label(ui, text);
        let mut v = value;
        let mut changed = false;
        for (c, axis) in v.iter_mut().zip(["x", "y", "z"]) {
            changed |=
                ui.add(egui::DragValue::new(c).speed(speed).max_decimals(3).prefix(format!("{axis} "))).changed();
        }
        if changed {
            change(app, target, json!(v));
        }
    });
}

/// A colour (`#rrggbb`). Colours are not keyed: they change the shot.
pub fn color(app: &mut Studio, ui: &mut Ui, text: &str, target: &str, hex: &str) {
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        label(ui, text);
        let mut rgb = parse_hex(hex).unwrap_or([255, 255, 255]);
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
            app.doc.set_shot_value(target, json!(to_hex(rgb)), Some(target));
        }
        ui.label(RichText::new(to_hex(rgb)).monospace().small().color(theme::MUTED));
    });
}

/// An on/off value. Not keyed.
pub fn toggle(app: &mut Studio, ui: &mut Ui, text: &str, target: &str, on: bool) {
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        label(ui, text);
        let mut v = on;
        if ui.checkbox(&mut v, "").changed() {
            app.doc.set_shot_value(target, json!(v), None);
        }
    });
}

/// Change a value the way an animator expects (key it if animated, else set it).
pub fn change(app: &mut Studio, target: &str, v: Value) {
    let t = app.t;
    app.doc.change(target, t, v, Some(target));
}

pub fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([c(0)?, c(2)?, c(4)?])
}

pub fn to_hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub fn section(ui: &mut Ui, title: &str, open: bool, body: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).strong()).default_open(open).show(ui, body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        assert_eq!(parse_hex("#ff8fb3"), Some([0xff, 0x8f, 0xb3]));
        assert_eq!(to_hex([0xff, 0x8f, 0xb3]), "#ff8fb3");
        assert_eq!(parse_hex("nope"), None);
    }
}
