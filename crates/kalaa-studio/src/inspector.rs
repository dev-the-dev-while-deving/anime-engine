//! The Object tab: whatever is selected in the Scene list. For a character: where it stands, its pose joint
//! by joint, its face, and its appearance material by material. For the camera: where it looks from and to.

use std::collections::BTreeMap;

use egui::{RichText, Ui};
use kalaa_anim::KeyValue;
use serde_json::{json, Value};

use crate::app::Studio;
use crate::theme;
use crate::widgets::{self, as_f64, as_vec3, section};

/// The Scene list's name for the shot camera.
pub const CAMERA: &str = "@camera";

/// VRM humanoid bones, grouped the way an animator poses them.
pub const BONES: [(&str, &[&str]); 6] = [
    ("Body", &["hips", "spine", "chest", "upperChest", "neck", "head"]),
    ("Left arm", &["leftShoulder", "leftUpperArm", "leftLowerArm", "leftHand"]),
    ("Right arm", &["rightShoulder", "rightUpperArm", "rightLowerArm", "rightHand"]),
    ("Left leg", &["leftUpperLeg", "leftLowerLeg", "leftFoot", "leftToes"]),
    ("Right leg", &["rightUpperLeg", "rightLowerLeg", "rightFoot", "rightToes"]),
    ("Eyes", &["leftEye", "rightEye", "jaw"]),
];

/// VRM expression presets.
pub const EXPRESSIONS: [&str; 17] = [
    "happy",
    "angry",
    "sad",
    "relaxed",
    "surprised",
    "aa",
    "ih",
    "ou",
    "ee",
    "oh",
    "blink",
    "blinkLeft",
    "blinkRight",
    "lookUp",
    "lookDown",
    "lookLeft",
    "lookRight",
];

/// Colours and numbers of a toon material an artist changes most, with their labels.
const LOOK_COLORS: [(&str, &str); 5] = [
    ("color", "Base colour"),
    ("shade", "Shadow"),
    ("shade2", "Deep shadow"),
    ("line_color", "Outline"),
    ("rim_color", "Rim light"),
];
const LOOK_NUMBERS: [(&str, &str, f32, f32); 7] = [
    ("line_width", "Outline width", 0.0, 4.0),
    ("shade_threshold", "Shadow edge", 0.0, 1.0),
    ("softness", "Shadow softness", 0.0, 1.0),
    ("rim", "Rim strength", 0.0, 2.0),
    ("specular", "Shine", 0.0, 1.0),
    ("specular_size", "Shine size", 0.0, 1.0),
    ("emissive", "Glow", 0.0, 2.0),
];

#[derive(Default)]
pub struct State {
    /// The joint being posed.
    pub joint: String,
}

pub fn show(app: &mut Studio, ui: &mut Ui) {
    let Some(name) = app.doc.selected_object.clone() else {
        ui.label(RichText::new("Pick the camera or an object in the Scene list.").color(theme::MUTED));
        return;
    };
    if name == CAMERA {
        camera(app, ui);
        return;
    }
    let Some(obj) = object(&app.doc.clip.shot, &name).cloned() else {
        ui.label("That object is not in this shot any more.");
        return;
    };
    let base = format!("objects.{name}");
    let is_character = obj.get("mesh").and_then(|m| m.get("gltf")).is_some();
    let mesh = match obj.get("mesh") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(m)) => m.keys().next().cloned().unwrap_or_default(),
        _ => String::new(),
    };
    ui.horizontal(|ui| {
        ui.heading(&name);
        ui.label(RichText::new(if is_character { "character".to_string() } else { mesh }).color(theme::MUTED));
    });
    let visible = obj.get("visible").and_then(Value::as_bool).unwrap_or(true);
    widgets::toggle(app, ui, "Visible", &format!("{base}.visible"), visible);
    if let Some(a) = obj.get("attach") {
        ui.label(
            RichText::new(format!(
                "Rides on {}'s {}: its transform is in that joint's space.",
                a.get("to").and_then(Value::as_str).unwrap_or("?"),
                a.get("joint").and_then(Value::as_str).unwrap_or("?")
            ))
            .color(theme::MUTED)
            .small(),
        );
    }

    section(ui, "Transform", true, |ui| {
        let p = now_vec3(app, &format!("{base}.position"), [0.0; 3]);
        widgets::vec3(app, ui, "Position", &format!("{base}.position"), p, 0.01);
        let r = now_vec3(app, &format!("{base}.rotation_deg"), [0.0; 3]);
        widgets::vec3(app, ui, "Rotation °", &format!("{base}.rotation_deg"), r, 0.5);
        let target = format!("{base}.scale");
        match app.doc.value_at(&target, app.t) {
            Some(Value::Array(_)) => {
                let s = now_vec3(app, &target, [1.0; 3]);
                widgets::vec3(app, ui, "Scale", &target, s, 0.01);
            }
            v => {
                let s = as_f64(v.as_ref()).unwrap_or(1.0);
                widgets::scalar(app, ui, "Scale", &target, s, 0.01..=20.0);
            }
        }
    });

    if is_character {
        section(ui, "Character", true, |ui| {
            let plant = app.doc.value_at(&format!("{base}.plant"), app.t);
            let mut planted = plant.as_ref().is_some_and(|v| !v.is_null());
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                if ui
                    .checkbox(&mut planted, "Feet on the ground")
                    .on_hover_text("Keep the lowest foot on the ground, whatever the legs do")
                    .changed()
                {
                    app.doc.set_shot_value(
                        &format!("{base}.plant"),
                        if planted { json!(0.0) } else { Value::Null },
                        None,
                    );
                }
            });
            if planted {
                let h = as_f64(plant.as_ref()).unwrap_or(0.0);
                widgets::scalar(app, ui, "Ground height", &format!("{base}.plant"), h, -5.0..=5.0);
            }
            let springs = obj.get("springs").and_then(Value::as_bool).unwrap_or(false);
            widgets::toggle(app, ui, "Hair and cloth", &format!("{base}.springs"), springs);
            if springs {
                let w = now_vec3(app, &format!("{base}.wind"), [0.0; 3]);
                widgets::vec3(app, ui, "Wind", &format!("{base}.wind"), w, 0.05);
            }
        });
        section(ui, "Pose", true, |ui| pose(app, ui, &name, &obj));
        section(ui, "Face", false, |ui| face(app, ui, &name, &obj));
        section(ui, "Appearance", true, |ui| appearance(app, ui, &name, &obj));
    }
}

fn object<'a>(shot: &'a Value, name: &str) -> Option<&'a Value> {
    shot.get("objects")?.as_array()?.iter().find(|o| o.get("name").and_then(Value::as_str) == Some(name))
}

fn object_mut<'a>(shot: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    shot.get_mut("objects")?.as_array_mut()?.iter_mut().find(|o| o.get("name").and_then(Value::as_str) == Some(name))
}

fn now_vec3(app: &Studio, target: &str, default: [f64; 3]) -> [f64; 3] {
    as_vec3(app.doc.value_at(target, app.t).as_ref()).unwrap_or(default)
}

fn pose(app: &mut Studio, ui: &mut Ui, name: &str, obj: &Value) {
    // Joints posed in the shot or animated by a track.
    let prefix = format!("objects.{name}.pose.");
    let mut posed: Vec<String> =
        obj.get("pose").and_then(Value::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default();
    for t in &app.doc.clip.tracks {
        if let Some(j) = t.target.strip_prefix(&prefix) {
            if !posed.iter().any(|p| p == j) {
                posed.push(j.to_string());
            }
        }
    }
    if app.inspect.joint.is_empty() {
        app.inspect.joint = posed.first().cloned().unwrap_or_else(|| "head".into());
    }
    for (group, bones) in BONES {
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([70.0, 18.0], egui::Label::new(RichText::new(group).small().color(theme::MUTED)));
            for b in bones {
                let used = posed.iter().any(|p| p == b);
                let text = RichText::new(short_bone(b)).small().color(if used { theme::POSE } else { theme::TEXT });
                if ui.selectable_label(app.inspect.joint == *b, text).on_hover_text(*b).clicked() {
                    app.inspect.joint = b.to_string();
                }
            }
        });
    }
    let others: Vec<&String> = posed.iter().filter(|p| !BONES.iter().any(|(_, bs)| bs.contains(&p.as_str()))).collect();
    if !others.is_empty() {
        ui.horizontal(|ui| {
            ui.add_sized([70.0, 18.0], egui::Label::new(RichText::new("Fingers…").small().color(theme::MUTED)));
            let shown = if others.iter().any(|o| **o == app.inspect.joint) {
                app.inspect.joint.clone()
            } else {
                format!("{} more joints", others.len())
            };
            egui::ComboBox::from_id_salt("other-joints").selected_text(RichText::new(shown).small()).show_ui(
                ui,
                |ui| {
                    for o in others {
                        if ui
                            .selectable_label(app.inspect.joint == *o, RichText::new(o.as_str()).color(theme::POSE))
                            .clicked()
                        {
                            app.inspect.joint = o.clone();
                        }
                    }
                },
            );
        });
    }
    ui.add_space(4.0);
    let joint = app.inspect.joint.clone();
    let target = format!("{prefix}{joint}");
    let rot = now_vec3(app, &target, [0.0; 3]);
    ui.horizontal(|ui| {
        widgets::key_button(app, ui, &target, &json!(rot));
        ui.label(RichText::new(&joint).strong().color(theme::POSE));
        if ui.small_button("Zero").on_hover_text("Back to the model's rest pose").clicked() {
            widgets::change(app, &target, json!([0.0, 0.0, 0.0]));
        }
    });
    let mut v = rot;
    let mut changed = false;
    for (c, axis) in v.iter_mut().zip(["Bend (x)", "Turn (y)", "Tilt (z)"]) {
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.add_sized([96.0, 18.0], egui::Label::new(RichText::new(axis).color(theme::MUTED)));
            changed |= ui.add(egui::Slider::new(c, -180.0..=180.0).suffix("°")).changed();
        });
    }
    if changed {
        widgets::change(app, &target, json!(v));
    }
}

fn short_bone(b: &str) -> String {
    let s = b.trim_start_matches("left").trim_start_matches("right");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => b.to_string(),
    }
}

fn face(app: &mut Studio, ui: &mut Ui, name: &str, obj: &Value) {
    let mut names: Vec<String> = EXPRESSIONS.iter().map(|s| s.to_string()).collect();
    if let Some(m) = obj.get("expression").and_then(Value::as_object) {
        for k in m.keys() {
            if !names.contains(k) {
                names.push(k.clone());
            }
        }
    }
    for e in names {
        let target = format!("objects.{name}.expression.{e}");
        let v = as_f64(app.doc.value_at(&target, app.t).as_ref()).unwrap_or(0.0);
        widgets::scalar(app, ui, &e, &target, v, 0.0..=1.0);
    }
}

fn appearance(app: &mut Studio, ui: &mut Ui, name: &str, obj: &Value) {
    let materials = app.preview.as_ref().and_then(|p| p.materials.get(name)).cloned().unwrap_or_default();
    if materials.is_empty() {
        ui.label(
            RichText::new("The model's materials show here once it has drawn in the viewport.").color(theme::MUTED),
        );
        return;
    }
    let look: BTreeMap<String, Value> = obj
        .get("look")
        .and_then(Value::as_object)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Change a material, or every material at once with All.").color(theme::MUTED).small());
        if ui.add_enabled(!look.is_empty(), egui::Button::new("Reset all").small()).clicked() {
            edit_look(app, name, None, None, None);
        }
    });
    let mut rows: Vec<(String, Option<Value>)> = vec![("*".into(), None)];
    rows.extend(materials.iter().cloned());
    for (mat, toon) in rows {
        let effective = kalaa_render::scene_file::looked_material(toon.as_ref(), &look, &mat).ok();
        let changed = look.get(&mat).and_then(Value::as_object).is_some_and(|m| !m.is_empty());
        let title = if mat == "*" { "All materials".to_string() } else { mat.clone() };
        let header = RichText::new(title).color(if changed { theme::ACCENT } else { theme::TEXT });
        egui::CollapsingHeader::new(header).id_salt(("look", name, &mat)).show(ui, |ui| {
            let m = effective.as_ref().map(|m| serde_json::to_value(m).unwrap_or_default()).unwrap_or_default();
            // One picker for the whole part: its lit colour and both shadow tones follow.
            ui.horizontal(|ui| {
                ui.add_sized([110.0, 18.0], egui::Label::new(RichText::new("Recolour").strong()));
                let hex = look.get(&mat).and_then(|l| l.get("color")).and_then(Value::as_str).unwrap_or("#ffffff");
                let mut rgb = widgets::parse_hex(hex).unwrap_or([255, 255, 255]);
                if egui::color_picker::color_edit_button_srgb(ui, &mut rgb)
                    .on_hover_text("Colour, shadow and deep shadow together. Colours multiply the model's painted texture: white keeps it as drawn.")
                    .changed()
                {
                    recolour(app, name, &mat, rgb, &materials);
                }
            });
            for (field, label) in LOOK_COLORS {
                let hex = look
                    .get(&mat)
                    .and_then(|l| l.get(field))
                    .and_then(Value::as_str)
                    .or_else(|| m.get(field).and_then(Value::as_str))
                    .unwrap_or(if field == "line_color" { "#202020" } else { "#ffffff" })
                    .to_string();
                ui.horizontal(|ui| {
                    ui.add_sized([110.0, 18.0], egui::Label::new(RichText::new(label).color(theme::MUTED)));
                    let mut rgb = widgets::parse_hex(&hex).unwrap_or([255, 255, 255]);
                    if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
                        edit_look(app, name, Some(&mat), Some(field), Some(json!(widgets::to_hex(rgb))));
                    }
                    if look.get(&mat).and_then(|l| l.get(field)).is_some() && ui.small_button("↺").on_hover_text("Back to the model's own").clicked() {
                        edit_look(app, name, Some(&mat), Some(field), None);
                    }
                });
            }
            for (field, label, lo, hi) in LOOK_NUMBERS {
                let mut v = look
                    .get(&mat)
                    .and_then(|l| l.get(field))
                    .and_then(Value::as_f64)
                    .or_else(|| m.get(field).and_then(Value::as_f64))
                    .unwrap_or(0.0) as f32;
                ui.horizontal(|ui| {
                    ui.add_sized([110.0, 18.0], egui::Label::new(RichText::new(label).color(theme::MUTED)));
                    if ui.add(egui::Slider::new(&mut v, lo..=hi)).changed() {
                        edit_look(app, name, Some(&mat), Some(field), Some(json!(v)));
                    }
                });
            }
            if changed && ui.button("Reset this material").clicked() {
                edit_look(app, name, Some(&mat), None, None);
            }
        });
    }
}

/// Tint a whole part (or every part, for `"*"`): its lit colour becomes `rgb`, and where the model paints
/// its own shadow tones they follow, keeping the model's light-to-shadow ratio.
fn recolour(app: &mut Studio, name: &str, mat: &str, rgb: [u8; 3], materials: &[(String, Option<Value>)]) {
    let parts: Vec<&(String, Option<Value>)> = materials.iter().filter(|(m, _)| mat == "*" || m == mat).collect();
    let mut shades: Vec<(String, &str, String)> = Vec::new();
    for (m, toon) in parts {
        let Ok(base) = kalaa_render::scene_file::looked_material(toon.as_ref(), &BTreeMap::new(), m) else {
            continue;
        };
        let lit = widgets::parse_hex(&base.color).unwrap_or([255, 255, 255]);
        for (field, shade) in [("shade", &base.shade), ("shade2", &base.shade2)] {
            let Some(s) = shade.as_deref().and_then(widgets::parse_hex) else {
                continue;
            };
            let mut out = [0u8; 3];
            for c in 0..3 {
                let ratio = (s[c] as f32 / (lit[c] as f32).max(1.0)).clamp(0.0, 1.0);
                out[c] = (rgb[c] as f32 * ratio).round() as u8;
            }
            shades.push((m.clone(), field, widgets::to_hex(out)));
        }
    }
    let tint = widgets::to_hex(rgb);
    app.doc.edit(&format!("recolour {name} {mat}"), Some(&format!("recolour.{name}.{mat}")), |clip| {
        let Some(o) = object_mut(&mut clip.shot, name).and_then(Value::as_object_mut) else {
            return;
        };
        let look = o.entry("look").or_insert_with(|| json!({}));
        if !look.is_object() {
            *look = json!({});
        }
        let look = look.as_object_mut().unwrap();
        let mut set = |m: &str, f: &str, v: &str| {
            let e = look.entry(m).or_insert_with(|| json!({}));
            if !e.is_object() {
                *e = json!({});
            }
            e[f] = json!(v);
        };
        set(mat, "color", &tint);
        for (m, f, v) in &shades {
            set(m, f, v);
        }
    });
}

/// Change `look[mat][field]` of object `name`; `None` value removes the override, `None` field the
/// material's overrides, `None` material every override.
fn edit_look(app: &mut Studio, name: &str, mat: Option<&str>, field: Option<&str>, value: Option<Value>) {
    let merge = format!("look.{name}.{}.{}", mat.unwrap_or(""), field.unwrap_or(""));
    let merge = value.as_ref().map(|_| merge);
    app.doc.edit(&format!("appearance of {name}"), merge.as_deref(), |clip| {
        let Some(o) = object_mut(&mut clip.shot, name) else {
            return;
        };
        let Some(obj) = o.as_object_mut() else { return };
        let Some(mat) = mat else {
            obj.remove("look");
            return;
        };
        let look = obj.entry("look").or_insert_with(|| json!({}));
        if !look.is_object() {
            *look = json!({});
        }
        let look = look.as_object_mut().unwrap();
        match (field, value) {
            (Some(f), Some(v)) => {
                let m = look.entry(mat).or_insert_with(|| json!({}));
                if !m.is_object() {
                    *m = json!({});
                }
                m[f] = v;
            }
            (Some(f), None) => {
                if let Some(m) = look.get_mut(mat).and_then(Value::as_object_mut) {
                    m.remove(f);
                }
            }
            (None, _) => {
                look.remove(mat);
            }
        }
        look.retain(|_, m| m.as_object().is_none_or(|m| !m.is_empty()));
        if look.is_empty() {
            obj.remove("look");
        }
    });
}

fn camera(app: &mut Studio, ui: &mut Ui) {
    ui.heading("Camera");
    ui.label(
        RichText::new("The shot camera. Keys here animate the camera move; the viewport's free camera does not.")
            .color(theme::MUTED)
            .small(),
    );
    section(ui, "Lens and framing", true, |ui| {
        let eye = now_vec3(app, "camera.eye", [0.0, 1.2, 4.0]);
        widgets::vec3(app, ui, "Eye", "camera.eye", eye, 0.01);
        let target = now_vec3(app, "camera.target", [0.0, 1.0, 0.0]);
        widgets::vec3(app, ui, "Looks at", "camera.target", target, 0.01);
        let fov = as_f64(app.doc.value_at("camera.fov_deg", app.t).as_ref()).unwrap_or(30.0);
        widgets::scalar(app, ui, "Field of view °", "camera.fov_deg", fov, 5.0..=120.0);
        let roll = as_f64(app.doc.value_at("camera.roll_deg", app.t).as_ref()).unwrap_or(0.0);
        widgets::scalar(app, ui, "Roll °", "camera.roll_deg", roll, -45.0..=45.0);
        shake(app, ui);
    });
    ui.add_space(6.0);
    if ui
        .button("Key camera from the free view")
        .on_hover_text("Frame the shot by orbiting the viewport, then key the shot camera there on this frame")
        .clicked()
    {
        let (eye, target, t) = (app.orbit.eye(), app.orbit.target, app.t);
        let snap = 0.5 / app.fps();
        app.doc.edit("key camera from free view", None, |clip| {
            clip.track_mut("camera.eye").set_key(
                t,
                KeyValue::Vector(vec![eye.x as f64, eye.y as f64, eye.z as f64]),
                snap,
            );
            clip.track_mut("camera.target").set_key(
                t,
                KeyValue::Vector(vec![target.x as f64, target.y as f64, target.z as f64]),
                snap,
            );
        });
        app.free_cam = false;
        app.status = "Keyed the shot camera from the free view".into();
    }
}

/// Hand-held shake: only ever a track (the shot file has no shake field).
pub fn shake(app: &mut Studio, ui: &mut Ui) {
    let v = app.doc.clip.track("camera.shake").and_then(|t| t.sample(app.t)).map(|v| v.components()[0]).unwrap_or(0.0);
    ui.horizontal(|ui| {
        widgets::key_button(app, ui, "camera.shake", &json!(v));
        ui.add_sized([104.0, 18.0], egui::Label::new(RichText::new("Shake").color(theme::MUTED)));
        let mut s = v;
        if ui.add(egui::Slider::new(&mut s, 0.0..=0.3)).changed() {
            app.doc.key_value("camera.shake", app.t, KeyValue::Scalar(s), Some("camera.shake"));
        }
    });
}
