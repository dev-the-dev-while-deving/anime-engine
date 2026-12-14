//! The Look & FX tab: the shot's style dials (the after-effects pass), every number keyable on the timeline,
//! plus one-click effect stamps at the playhead (an impact hit, a flash, a shake).

use egui::{RichText, Ui};
use kalaa_anim::{Ease, KeyValue};
use serde_json::{json, Value};

use crate::app::Studio;
use crate::theme;
use crate::widgets::{self, section};

enum Dial {
    /// A number with its range.
    N(&'static str, &'static str, f64, f64),
    /// A colour.
    C(&'static str, &'static str),
    /// On or off.
    B(&'static str, &'static str),
}
use Dial::{B, C, N};

const GROUPS: [(&str, bool, &[Dial]); 5] = [
    (
        "Action effects",
        true,
        &[
            N("speed_lines", "Speed lines", 0.0, 1.0),
            N("speed_x", "Speed lines x", -2.0, 3.0),
            N("speed_y", "Speed lines y", -2.0, 3.0),
            N("impact", "Impact frame", 0.0, 1.0),
            C("impact_color", "Impact colour"),
            N("flash", "Flash", 0.0, 1.0),
            N("letterbox", "Letterbox", 0.0, 0.45),
        ],
    ),
    (
        "Atmosphere",
        false,
        &[
            N("fog_density", "Fog", 0.0, 0.2),
            N("fog_start_m", "Fog starts at m", 0.0, 200.0),
            C("fog_color", "Fog colour"),
            N("snow", "Snow", 0.0, 1.0),
            N("snow_wind", "Snow wind", -4.0, 4.0),
            C("sky_top", "Sky top"),
            C("sky_horizon", "Sky horizon"),
            N("clouds", "Clouds", 0.0, 1.0),
            C("cloud_color", "Cloud colour"),
            N("sun_size", "Sun size", 0.0, 4.0),
            C("sun_color", "Sun colour"),
        ],
    ),
    (
        "Light",
        false,
        &[
            N("key_elevation_deg", "Sun height °", -10.0, 90.0),
            N("key_azimuth_deg", "Sun direction °", -180.0, 180.0),
            N("key_intensity", "Sun strength", 0.0, 4.0),
            C("key_color", "Sun colour"),
            C("ambient_color", "Shadow fill"),
            N("band_softness", "Shadow band softness", 0.0, 1.0),
            B("cast_shadows", "Cast shadows"),
            N("shadow_softness", "Shadow softness", 0.0, 1.0),
            N("rim", "Rim light", 0.0, 4.0),
        ],
    ),
    (
        "Line art",
        false,
        &[
            N("edge_width", "Line width", 0.0, 8.0),
            N("edge_strength", "Line strength", 0.0, 1.0),
            C("edge_color", "Line colour"),
            N("hull_lines", "Outline shell", 0.0, 8.0),
            N("crease_strength", "Crease lines", 0.0, 1.0),
            N("crease_angle_deg", "Crease angle °", 5.0, 175.0),
            N("line_falloff_m", "Lines fade at m", 0.0, 200.0),
        ],
    ),
    (
        "Grade",
        true,
        &[
            N("bloom", "Bloom", 0.0, 4.0),
            N("bloom_threshold", "Bloom threshold", 0.0, 4.0),
            N("saturation", "Saturation", 0.0, 3.0),
            N("contrast", "Contrast", 0.2, 3.0),
            C("lift", "Shadows tint"),
            C("gain", "Highlights tint"),
            N("vignette", "Vignette", 0.0, 1.0),
            N("grain", "Film grain", 0.0, 1.0),
            N("dither", "Dither", 0.0, 1.0),
        ],
    ),
];

/// The value of a style dial now: its track, the shot's override, or what the preset gives it.
fn dial_value(app: &Studio, field: &str) -> Option<Value> {
    app.doc.value_at(&format!("style.{field}"), app.t).or_else(|| {
        let style = app.preview.as_ref().and_then(|p| p.style.clone()).or_else(|| {
            let preset = app
                .doc
                .clip
                .shot
                .get("style")
                .and_then(|s| s.get("preset"))
                .and_then(Value::as_str)
                .unwrap_or("tv-anime");
            kalaa_render::StyleDials::preset(preset)
        })?;
        serde_json::to_value(style).ok()?.get(field).cloned()
    })
}

pub fn show(app: &mut Studio, ui: &mut Ui) {
    ui.heading("Look & FX");
    ui.label(RichText::new("The shot's finish. The diamond keys a dial on this frame; a keyed dial animates on the timeline under Look & FX.").color(theme::MUTED).small());

    ui.horizontal(|ui| {
        ui.add_sized([122.0, 18.0], egui::Label::new(RichText::new("Starting look").color(theme::MUTED)));
        let current = app
            .doc
            .clip
            .shot
            .get("style")
            .and_then(|s| s.get("preset"))
            .and_then(Value::as_str)
            .unwrap_or("tv-anime")
            .to_string();
        egui::ComboBox::from_id_salt("preset").selected_text(&current).show_ui(ui, |ui| {
            for (name, _) in kalaa_render::style::PRESETS {
                if ui.selectable_label(current == name, name).clicked() && current != name {
                    app.doc.set_shot_value("style.preset", json!(name), None);
                }
            }
        });
    });

    section(ui, "Quick effects at the playhead", true, |ui| {
        ui.label(
            RichText::new("Each stamps keys starting on this frame; tweak them on the timeline after.")
                .color(theme::MUTED)
                .small(),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("💥 Impact hit").on_hover_text("Impact frame, white flash and a camera jolt").clicked() {
                stamp(
                    app,
                    "impact hit",
                    &[("style.impact", 1.0, 2, 6), ("style.flash", 0.8, 1, 5), ("camera.shake", 0.12, 0, 10)],
                );
            }
            if ui.button("⚡ Flash").clicked() {
                stamp(app, "flash", &[("style.flash", 1.0, 1, 6)]);
            }
            if ui.button("〰 Shake").clicked() {
                stamp(app, "shake", &[("camera.shake", 0.08, 0, 16)]);
            }
            if ui.button("💨 Speed lines").on_hover_text("Speed lines for one second").clicked() {
                let f = app.fps().round() as u32;
                stamp(app, "speed lines", &[("style.speed_lines", 0.8, f, 4)]);
            }
            if ui.button("🎬 Letterbox in").clicked() {
                ramp(app, "letterbox in", "style.letterbox", 0.12, 12);
            }
            if ui.button("🎬 Letterbox out").clicked() {
                ramp(app, "letterbox out", "style.letterbox", 0.0, 12);
            }
        });
    });

    section(ui, "Camera", false, |ui| crate::inspector::shake(app, ui));

    for (group, open, dials) in GROUPS {
        section(ui, group, open, |ui| {
            for d in dials {
                match *d {
                    N(field, label, lo, hi) => {
                        let v = dial_value(app, field).and_then(|v| v.as_f64()).unwrap_or(lo.max(0.0));
                        widgets::scalar(app, ui, label, &format!("style.{field}"), v, lo..=hi);
                    }
                    C(field, label) => {
                        let hex = dial_value(app, field)
                            .and_then(|v| v.as_str().map(String::from))
                            .unwrap_or("#ffffff".into());
                        widgets::color(app, ui, label, &format!("style.{field}"), &hex);
                    }
                    B(field, label) => {
                        let on = dial_value(app, field).and_then(|v| v.as_bool()).unwrap_or(false);
                        widgets::toggle(app, ui, label, &format!("style.{field}"), on);
                    }
                }
            }
        });
    }

    let overrides = app
        .doc
        .clip
        .shot
        .get("style")
        .and_then(Value::as_object)
        .map(|m| m.keys().filter(|k| *k != "preset").count())
        .unwrap_or(0);
    ui.add_space(6.0);
    if ui
        .add_enabled(
            overrides > 0,
            egui::Button::new(format!("Reset {overrides} unkeyed changes to the starting look")),
        )
        .clicked()
    {
        app.doc.edit("reset look", None, |clip| {
            if let Some(s) = clip.shot.get_mut("style").and_then(Value::as_object_mut) {
                s.retain(|k, _| k == "preset");
            }
        });
    }
}

/// For each `(target, peak, hold_frames, fade_frames)`: jump to `peak` on this frame, hold, then ease back to
/// what it was before. One undo step.
fn stamp(app: &mut Studio, label: &str, parts: &[(&str, f64, u32, u32)]) {
    let fps = app.fps();
    let t = app.t;
    let snap = 0.5 / fps;
    let base: Vec<f64> = parts.iter().map(|(target, ..)| before(app, target, t - 1.0 / fps)).collect();
    app.doc.edit(&format!("stamp {label}"), None, |clip| {
        for ((target, peak, hold, fade), b) in parts.iter().zip(base) {
            let tr = clip.track_mut(target);
            if t >= 1.0 / fps {
                tr.set_key(t - 1.0 / fps, KeyValue::Scalar(b), snap);
            }
            let i = tr.set_key(t, KeyValue::Scalar(*peak), snap);
            tr.keys[i].ease = Ease::Step;
            let end_hold = t + *hold as f32 / fps;
            if *hold > 0 {
                tr.set_key(end_hold, KeyValue::Scalar(*peak), snap);
            }
            let j = tr.set_key(end_hold + *fade.max(&1) as f32 / fps, KeyValue::Scalar(b), snap);
            tr.keys[j].ease = Ease::Smooth;
        }
    });
    app.doc.selected_keys.clear();
    app.status = format!("Stamped {label} at frame {}", app.frame());
}

/// Ease `target` from its value now to `to` over `frames`.
fn ramp(app: &mut Studio, label: &str, target: &str, to: f64, frames: u32) {
    let fps = app.fps();
    let t = app.t;
    let snap = 0.5 / fps;
    let from = before(app, target, t);
    app.doc.edit(label, None, |clip| {
        let tr = clip.track_mut(target);
        tr.set_key(t, KeyValue::Scalar(from), snap);
        tr.set_key(t + frames as f32 / fps, KeyValue::Scalar(to), snap);
    });
    app.doc.selected_keys.clear();
}

/// A number's value at `t`, from its track or the shot (0 when neither has one).
fn before(app: &Studio, target: &str, t: f32) -> f64 {
    if let Some(v) = app.doc.clip.track(target).and_then(|tr| tr.sample(t)) {
        return v.components().first().copied().unwrap_or(0.0);
    }
    if target == "camera.shake" {
        return 0.0;
    }
    let field = target.trim_start_matches("style.");
    dial_value(app, field).and_then(|v| v.as_f64()).unwrap_or(0.0)
}
