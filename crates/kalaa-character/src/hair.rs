//! Hair: a cap that follows the scalp, plus locks (tapered, flattened strands swept from the scalp) from a
//! style library, with extra locks from the spec. Everything is bound to the head joint.

use glam::Vec3;
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::build::{tint, Anatomy};
use crate::geom::Geo;
use crate::model::Mesh;
use crate::spec::{CharacterSpec, Lock};

pub const STYLES: &[&str] = &["short", "spiky", "bob", "long", "ponytail", "none"];

fn lock(az: f32, el: f32, length: f32, width: f32, fall: f32, sweep: f32, curl: f32) -> Lock {
    Lock { azimuth_deg: az, elevation_deg: el, length, width, fall, sweep, curl }
}

fn fringe(out: &mut Vec<Lock>, amount: f32, fall: f32, length: f32) {
    if amount <= 0.0 {
        return;
    }
    for i in 0..7 {
        let az = -42.0 + 14.0 * i as f32;
        let sweep = if i % 2 == 0 { 0.25 } else { -0.2 } * (az / 42.0 + 0.3);
        out.push(lock(az, 42.0 + (i % 2) as f32 * 6.0, length * amount, 0.034, fall, sweep, 0.25));
    }
}

/// The locks of a named style (before the spec's length, volume and fall).
pub fn style_locks(style: &str, fringe_amount: f32) -> Vec<Lock> {
    let mut v = Vec::new();
    match style {
        "spiky" => {
            fringe(&mut v, fringe_amount, 0.7, 0.1);
            for (el, n, len, fall) in [(80.0, 4, 0.13, 0.05), (58.0, 9, 0.15, 0.15), (32.0, 11, 0.15, 0.25), (8.0, 9, 0.12, 0.4)] {
                for i in 0..n {
                    let az = 360.0 * i as f32 / n as f32 + el * 0.7;
                    let a = ((az + 180.0) % 360.0) - 180.0;
                    if a.abs() < 40.0 && el < 60.0 {
                        continue; // keep the face clear; the fringe covers the front
                    }
                    v.push(lock(az, el, len, 0.05, fall, if i % 2 == 0 { 0.3 } else { -0.3 }, -0.1));
                }
            }
        }
        "bob" => {
            fringe(&mut v, fringe_amount, 0.95, 0.1);
            for (el, n) in [(70.0, 6), (45.0, 12), (20.0, 14)] {
                for i in 0..n {
                    let az = 360.0 * i as f32 / n as f32;
                    let a = ((az + 180.0) % 360.0) - 180.0;
                    if a.abs() < 45.0 && el < 50.0 {
                        continue;
                    }
                    v.push(lock(az, el, 0.17, 0.06, 0.96, 0.0, 0.3));
                }
            }
        }
        "long" | "ponytail" => {
            fringe(&mut v, fringe_amount, 0.95, 0.11);
            let long = style == "long";
            for (el, n) in [(72.0, 6), (48.0, 12), (24.0, 14)] {
                for i in 0..n {
                    let az = 360.0 * i as f32 / n as f32;
                    let a = ((az + 180.0) % 360.0) - 180.0;
                    if a.abs() < 45.0 && el < 50.0 {
                        continue;
                    }
                    if long {
                        let len = if a.abs() < 75.0 { 0.3 } else { 0.46 };
                        v.push(lock(az, el, len, 0.06, 0.98, 0.0, 0.15));
                    } else {
                        // Swept back, close to the head, towards the tie.
                        v.push(lock(az, el, 0.07, 0.06, 0.85, 0.0, -0.4));
                    }
                }
            }
            if !long {
                for i in 0..7 {
                    let a = (i as f32 - 3.0) * 7.0;
                    v.push(lock(180.0 + a, 22.0 + (i % 3) as f32 * 5.0, 0.42, 0.05, 0.93, a / 120.0, 0.2));
                }
            }
        }
        "none" => {}
        _ => {
            // short
            fringe(&mut v, fringe_amount, 0.85, 0.085);
            for (el, n, len) in [(75.0, 5, 0.07), (50.0, 11, 0.08), (25.0, 13, 0.08), (0.0, 9, 0.07)] {
                for i in 0..n {
                    let az = 360.0 * i as f32 / n as f32 + el * 0.5;
                    let a = ((az + 180.0) % 360.0) - 180.0;
                    if a.abs() < 45.0 && el < 55.0 {
                        continue;
                    }
                    v.push(lock(az, el, len, 0.05, 0.7, 0.0, -0.1));
                }
            }
        }
    }
    v
}

/// Build the hair mesh.
pub fn build(spec: &CharacterSpec, a: &Anatomy, materials: &mut BTreeMap<String, Value>) -> (Mesh, Vec<String>) {
    let h = &spec.hair;
    let mut warnings = Vec::new();
    if !STYLES.contains(&h.style.as_str()) {
        warnings.push(format!("unknown hair style {:?}, using \"short\" (styles: {})", h.style, STYLES.join(", ")));
    }
    let k = (a.top_y() - a.chin_y()) / 0.215;
    let c = a.skull_c;
    let r = a.skull_r;
    let cap = (0.006 + 0.006 * h.volume) * k;
    let mut mesh = Mesh { name: "hair".into(), ..Default::default() };

    // Cap: the scalp's vertices pushed out, above a hairline that runs from the forehead down to the nape.
    let body = &a.body;
    let brow_y = a.face_y(0.62);
    let nape_y = c.y - r.y * 0.75;
    let mut map = vec![u32::MAX; body.positions.len()];
    let mut cap_pos = Vec::new();
    for (i, p) in body.positions.iter().enumerate() {
        let w: f32 = (0..4).filter(|&q| body.joints[i][q] == a.head_joint).map(|q| body.weights[i][q]).sum();
        let d = *p - c;
        let back = (1.0 - (d.z / r.z).clamp(-1.0, 1.0)) * 0.5; // 0 front .. 1 back
        let line = brow_y + 0.012 * k + (nape_y - brow_y) * back.powf(0.8);
        if w > 0.5 && p.y > line {
            map[i] = cap_pos.len() as u32;
            cap_pos.push(*p + body.normals[i] * cap);
        }
    }
    let base = mesh.push_rigid(&cap_pos, a.head_joint);
    let mut cap_tris = Vec::new();
    for prim in &body.primitives {
        for t in prim.indices.chunks_exact(3) {
            let m = [t[0], t[1], t[2]].map(|i| map[i as usize]);
            if m.iter().all(|&x| x != u32::MAX) {
                cap_tris.extend(m.map(|x| x + base));
            }
        }
    }
    mesh.primitive("hair").extend(cap_tris);

    // Locks.
    let style = if STYLES.contains(&h.style.as_str()) { h.style.as_str() } else { "short" };
    let mut locks = style_locks(style, h.fringe);
    locks.extend(h.locks.iter().cloned());
    let mut g = Geo::default();
    let shell = |p: Vec3| -> f32 { ((p - c) / (r + Vec3::splat(cap * 1.6))).length() };
    for l in &locks {
        let (az, el) = (l.azimuth_deg.to_radians(), l.elevation_deg.to_radians());
        let dir = Vec3::new(az.sin() * el.cos(), el.sin(), az.cos() * el.cos());
        let origin = c + Vec3::Y * r.y * 0.1;
        let root = match a.head_surface.cast(origin, dir) {
            Some(hit) => hit.point + hit.normal * cap * 0.4,
            None => origin + dir * r.max_element(),
        };
        let fall = h.fall.unwrap_or(l.fall).clamp(0.0, 1.0);
        let len = l.length * h.length.max(0.05) * k;
        let width = l.width * h.volume.max(0.2) * k;
        let out0 = (root - c).normalize_or(Vec3::Y);
        let side0 = Vec3::Y.cross(out0).normalize_or(Vec3::X);
        let steps = 12;
        let mut pts = vec![root];
        let mut d = out0;
        let mut p = root;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let target = (out0 * (1.0 - fall) - Vec3::Y * fall + side0 * l.sweep * 0.5).normalize_or(-Vec3::Y);
            d = (d + (target - d) * 0.35).normalize_or(target);
            let outward = (p - c).normalize_or(Vec3::Y);
            d = (d + outward * l.curl * t * 0.25).normalize_or(d);
            p += d * len / steps as f32;
            // Keep strands outside the head.
            let e = shell(p);
            if e < 1.0 {
                p = c + (p - c) / e;
            }
            pts.push(p);
        }
        let ring = 6;
        let tip = *pts.last().unwrap();
        let mut lg = Geo::default();
        lg.sweep(
            steps,
            ring,
            |i, q| {
                let t = i as f32 / steps as f32;
                let p = pts[i];
                let along = (pts[(i + 1).min(steps)] - pts[i.saturating_sub(1)]).normalize_or(-Vec3::Y);
                let out = (p - c).normalize_or(Vec3::Y);
                let side = along.cross(out).normalize_or(side0);
                let up = side.cross(along).normalize_or(out);
                let w = width * 0.5 * (1.0 - t).powf(0.75) * (0.75 + 0.25 * (1.0 - t));
                let a = std::f32::consts::TAU * q as f32 / ring as f32;
                p + side * a.cos() * w + up * a.sin() * w * 0.38
            },
            Some(tip),
            false,
        );
        // Face every triangle away from the strand's centre line.
        lg.orient_away(|q| {
            *pts.iter().min_by(|x, y| (**x - q).length_squared().total_cmp(&(**y - q).length_squared())).unwrap()
        });
        let off = g.positions.len() as u32;
        g.positions.extend(lg.positions);
        g.indices.extend(lg.indices.iter().map(|i| i + off));
    }
    let base = mesh.push_rigid(&g.positions, a.head_joint);
    mesh.primitive("hair").extend(g.indices.iter().map(|i| i + base));
    let col = &h.color;
    materials.insert(
        "hair".into(),
        json!({ "color": col, "shade": tint(col, -0.35), "shade_threshold": 0.2, "specular": 0.55, "specular_size": 0.3,
                 "rim": 0.35, "rim_color": tint(col, 0.55), "line_color": tint(col, -0.8), "line_width": 1.8 }),
    );
    (mesh, warnings)
}
