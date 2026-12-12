//! Weapons, rigidly bound to a hand or the hips. First: the katana, held or sheathed at the left hip.

use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::build::Anatomy;
use crate::geom::Geo;
use crate::model::{Mesh, Model};
use crate::spec::Weapon;

/// Katana parts in the weapon's own frame: the blade runs along +z from the guard at z = 0, the edge faces
/// -y, the handle runs back along -z.
fn katana(w: &Weapon, sheathed: bool) -> Vec<(&'static str, Geo)> {
    let l = w.length.clamp(0.2, 1.5);
    let mut out = Vec::new();
    let curve = |z: f32| 0.025 * (z / l).powi(2) * l / 0.7; // the back curves up towards the tip
    let n = 24;
    // Blade: a lens section, wider at the base, ending in a point.
    let mut blade = Geo::default();
    blade.sweep(
        n,
        6,
        |i, k| {
            let t = i as f32 / (n - 1) as f32 * 0.94;
            let z = 0.012 + t * l;
            let width = 0.031 - 0.008 * t;
            let thick = 0.0065 - 0.002 * t;
            let pts = [(0.0, -0.5), (0.5, -0.1), (0.35, 0.5), (0.0, 0.5), (-0.35, 0.5), (-0.5, -0.1)];
            let (x, y) = pts[k];
            Vec3::new(x * thick, y * width + curve(z), z)
        },
        Some(Vec3::new(0.0, curve(l) - 0.004, l + 0.012)),
        true,
    );
    // Guard (tsuba): a flat disc.
    let mut guard = Geo::default();
    guard.sweep(2, 24, |i, k| {
        let a = std::f32::consts::TAU * k as f32 / 24.0;
        Vec3::new(a.cos() * 0.036, a.sin() * 0.04, i as f32 * 0.009)
    }, None, true);
    let mut gb = Geo::default();
    gb.fan(&(0..24).rev().map(|k| {
        let a = std::f32::consts::TAU * k as f32 / 24.0;
        Vec3::new(a.cos() * 0.036, a.sin() * 0.04, 0.009)
    }).collect::<Vec<_>>(), Vec3::new(0.0, 0.0, 0.009));
    let off = guard.positions.len() as u32;
    guard.positions.extend(gb.positions);
    guard.indices.extend(gb.indices.iter().map(|i| i + off));
    // Handle (tsuka).
    let mut handle = Geo::default();
    handle.sweep(6, 8, |i, k| {
        let z = -0.24 * i as f32 / 5.0;
        let a = std::f32::consts::TAU * k as f32 / 8.0;
        Vec3::new(a.cos() * 0.013, a.sin() * 0.016, z)
    }, None, true);
    let end = handle.positions.len();
    handle.positions.push(Vec3::new(0.0, 0.0, -0.245));
    for k in 0..8u32 {
        handle.indices.extend([40 + k, end as u32, 40 + (k + 1) % 8]);
    }
    out.push(("handle", handle));
    out.push(("guard", guard));
    if sheathed {
        let mut sheath = Geo::default();
        sheath.sweep(n, 10, |i, k| {
            let t = i as f32 / (n - 1) as f32;
            let z = 0.01 + t * (l + 0.03);
            let a = std::f32::consts::TAU * k as f32 / 10.0;
            Vec3::new(a.cos() * 0.011, a.sin() * 0.022 + curve(z), z)
        }, Some(Vec3::new(0.0, curve(l + 0.04), l + 0.05)), true);
        out.push(("sheath", sheath));
    } else {
        out.push(("blade", blade));
    }
    for (_, g) in &mut out {
        // Each part is roughly a tube along z: face triangles away from the axis.
        g.orient_away(|p| Vec3::new(0.0, p.y.clamp(-0.01, 0.03) * 0.0 + if p.z > 0.0 { curve(p.z) } else { 0.0 }, p.z));
    }
    out
}

pub fn build(w: &Weapon, a: &Anatomy, model: &Model, materials: &mut BTreeMap<String, Value>) -> (Mesh, Vec<String>) {
    let mut mesh = Mesh { name: "weapon".into(), ..Default::default() };
    let mut warnings = Vec::new();
    if w.kind != "katana" {
        warnings.push(format!("unknown weapon {:?}; only \"katana\" exists so far", w.kind));
        return (mesh, warnings);
    }
    let k = (a.top_y() - a.chin_y()) / 0.215;
    let (joint, place, sheathed) = match w.at.as_str() {
        "hand_right" | "hand_left" => {
            let side = if w.at == "hand_right" { "right" } else { "left" };
            let hand = a.j(&format!("{side}Hand"));
            let sx = if side == "right" { -1.0 } else { 1.0 };
            // Grip in the fist (a little past the wrist), blade pointing forward, edge down.
            let grip = hand + Vec3::new(sx * 0.055 * k, -0.01 * k, 0.0);
            (format!("{side}Hand"), Mat4::from_translation(grip + Vec3::Z * 0.06), false)
        }
        other => {
            if other != "hip_left" {
                warnings.push(format!("unknown weapon place {other:?}; using \"hip_left\""));
            }
            // Through the sash at the left hip: handle forward and up, tip back and down, edge up.
            let hips = a.j("hips");
            let at = hips + Vec3::new(0.15 * k, 0.11 * k, 0.07 * k);
            let rot = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.05, -0.38, -1.0).normalize()) * Quat::from_rotation_z(std::f32::consts::PI);
            ("hips".to_string(), Mat4::from_rotation_translation(rot, at), true)
        }
    };
    let ji = model.joint(&joint).unwrap_or(0) as u16;
    for (mat, g) in katana(w, sheathed) {
        let pts: Vec<Vec3> = g.positions.iter().map(|p| place.transform_point3(*p * k.sqrt())).collect();
        let base = mesh.push_rigid(&pts, ji);
        mesh.primitive(mat).extend(g.indices.iter().map(|i| i + base));
    }
    let m = |c: &str, extra: Value| {
        let mut v = json!({ "color": c, "line_width": 1.2 });
        if let (Value::Object(o), Value::Object(e)) = (&mut v, extra) {
            o.extend(e);
        }
        v
    };
    materials.insert("blade".into(), m(&w.blade, json!({ "specular": 1.2, "specular_size": 0.25, "rim": 0.6 })));
    materials.insert("guard".into(), m(&w.guard, json!({ "specular": 0.8 })));
    materials.insert("handle".into(), m(&w.handle, json!({})));
    materials.insert("sheath".into(), m(&w.sheath, json!({ "specular": 0.7, "specular_size": 0.2 })));
    (mesh, warnings)
}
