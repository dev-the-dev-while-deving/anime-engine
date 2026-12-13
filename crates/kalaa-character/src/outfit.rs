//! Clothing from a small library. Most pieces are shells of the body: the body's own triangles in a region
//! (cut by planes set from the skeleton, so hems follow the character's proportions), pushed out along the
//! normals and keeping the body's skin weights, so they move with the rig. Skirts and coat tails are lathed
//! around the hips instead, because they hang free of the legs.

use glam::Vec3;
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::build::{tint, Anatomy};
use crate::model::{Mesh, Model};
use crate::spec::{CharacterSpec, OutfitPiece};

pub const PIECES: &[&str] = &[
    "shirt", "kosode", "jacket", "pants", "hakama", "skirt", "coat_tails", "sash", "belt", "boots", "shoes", "gloves", "scarf",
];

/// Where a shell piece covers and how far it stands off.
struct Shell<'a> {
    include: Box<dyn Fn(Vec3) -> bool + 'a>,
    offset: Box<dyn Fn(Vec3, Vec3) -> Vec3 + 'a>,
}

fn shell(mesh: &mut Mesh, body: &Mesh, material: &str, s: &Shell) {
    let mut map = vec![u32::MAX; body.positions.len()];
    for (i, p) in body.positions.iter().enumerate() {
        if (s.include)(*p) {
            map[i] = mesh.positions.len() as u32;
            mesh.positions.push(*p + (s.offset)(*p, body.normals[i]));
            mesh.normals.push(body.normals[i]);
            mesh.joints.push(body.joints[i]);
            mesh.weights.push(body.weights[i]);
        }
    }
    let mut tris = Vec::new();
    for prim in &body.primitives {
        for t in prim.indices.chunks_exact(3) {
            let m = [t[0], t[1], t[2]].map(|i| map[i as usize]);
            if m.iter().all(|&x| x != u32::MAX) {
                tris.extend(m);
            }
        }
    }
    mesh.primitive(material).extend(tris);
}

/// The body's half-width and half-depth at a height (torso only).
fn girth(body: &Mesh, y: f32, max_x: f32) -> (f32, f32, f32) {
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for p in &body.positions {
        if (p.y - y).abs() < 0.012 && p.x.abs() < max_x {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
    }
    if lo.x > hi.x {
        return (0.15, 0.1, 0.0);
    }
    ((hi.x - lo.x) * 0.5, (hi.z - lo.z) * 0.5, (hi.z + lo.z) * 0.5)
}

/// A flared tube around the hips from `top` down to `bottom`, optionally open at the front.
#[allow(clippy::too_many_arguments)]
fn lathe(mesh: &mut Mesh, model: &Model, a: &Anatomy, material: &str, top: f32, bottom: f32, flare: f32, open_front_deg: f32) {
    let hips = model.joint("hips").unwrap_or(0) as u16;
    let ul = model.joint("leftUpperLeg").unwrap_or(0) as u16;
    let ur = model.joint("rightUpperLeg").unwrap_or(0) as u16;
    let hip_x = a.j("leftUpperLeg").x.abs() + 0.12;
    // Widest point of the hips and seat over the skirt's upper half, so it clears the body all round.
    let (_, _, cz) = girth(&a.body, top, hip_x);
    let (mut gx, mut gz) = (0.0f32, 0.0f32);
    for s in 0..6 {
        let (x, z, c) = girth(&a.body, top + (bottom - top) * 0.5 * s as f32 / 5.0, hip_x + 0.05);
        gx = gx.max(x);
        gz = gz.max(z + (c - cz).abs());
    }
    let (bx, bz) = (gx, gz);
    let rows = 10;
    let cols = 48;
    let open = open_front_deg.to_radians();
    let base = mesh.positions.len() as u32;
    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let y = top + (bottom - top) * t;
        let rx = (gx + 0.012) + ((bx.max(gx) + 0.02) * flare - gx) * t.powf(0.9);
        let rz = (gz + 0.012) + ((bz.max(gz) + 0.02) * flare - gz) * t.powf(0.9);
        for k in 0..cols {
            let ang = open + (std::f32::consts::TAU - 2.0 * open) * k as f32 / (cols - 1) as f32;
            let p = Vec3::new(ang.sin() * rx, y, cz + ang.cos() * rz);
            let leg = (t * 0.8).min(0.8);
            let side = (p.x / rx).clamp(-1.0, 1.0) * 0.5 + 0.5;
            mesh.positions.push(p);
            mesh.normals.push(Vec3::new(ang.sin(), 0.0, ang.cos()));
            mesh.joints.push([hips, ul, ur, 0]);
            mesh.weights.push([1.0 - leg, leg * side, leg * (1.0 - side), 0.0]);
        }
    }
    let idx = mesh.primitive(material);
    for r in 0..rows - 1 {
        for k in 0..cols - 1 {
            let i = base + (r * cols + k) as u32;
            let j = i + cols as u32;
            idx.extend([i, j, i + 1, i + 1, j, j + 1]);
        }
    }
}

pub fn build(spec: &CharacterSpec, a: &Anatomy, model: &Model, materials: &mut BTreeMap<String, Value>) -> (Mesh, Vec<String>) {
    let mut mesh = Mesh { name: "outfit".into(), ..Default::default() };
    let mut warnings = Vec::new();
    let body = &a.body;
    let j = |n: &str| a.j(n);
    let hips = j("hips");
    let neck = j("neck");
    let ua = j("leftUpperArm").x.abs();
    let la = j("leftLowerArm").x.abs();
    let hand = j("leftHand").x.abs();
    let knee = j("leftLowerLeg").y;
    let ankle = j("leftFoot").y;
    let chest = j("chest");
    let k = (a.top_y() - a.chin_y()) / 0.215;
    for (layer, piece) in spec.outfit.iter().enumerate() {
        let OutfitPiece { piece: kind, color, material, length, looseness } = piece;
        let mat = material.clone().unwrap_or_else(|| kind.clone());
        let loose = looseness.max(0.1);
        let lift = 0.004 * k * (1.0 + layer as f32 * 0.35) * loose;
        let sleeve = |len: f32| ua + (hand - 0.015 - ua) * len;
        let arm_or_torso = |p: Vec3, sleeve_x: f32, hem: f32| p.y > hem && p.y < neck.y - 0.015 && p.x.abs() < sleeve_x;
        let normal_push = move |_p: Vec3, n: Vec3| n * lift;
        match kind.as_str() {
            "shirt" | "jacket" => {
                let sx = sleeve(length.unwrap_or(if kind == "shirt" { 0.4 } else { 1.0 }));
                let hem = if kind == "shirt" { hips.y + 0.06 * k } else { hips.y - 0.04 * k };
                let extra = if kind == "jacket" { 2.0 } else { 1.0 };
                shell(&mut mesh, body, &mat, &Shell { include: Box::new(move |p| arm_or_torso(p, sx, hem)), offset: Box::new(move |_, n| n * lift * extra) });
            }
            "kosode" => {
                let sx = sleeve(length.unwrap_or(0.92));
                let hem = hips.y - 0.02 * k;
                let v_top = chest.y + 0.02 * k;
                shell(
                    &mut mesh,
                    body,
                    &mat,
                    &Shell {
                        include: Box::new(move |p| {
                            // Crossed-collar V at the front.
                            let v = p.z > 0.0 && p.y > v_top && p.x.abs() < (p.y - v_top) * 0.9;
                            arm_or_torso(p, sx, hem) && !v
                        }),
                        offset: Box::new(move |p, n| {
                            // Wide sleeves hang below the arm.
                            let along = ((p.x.abs() - ua) / (hand - ua)).clamp(0.0, 1.0);
                            n * lift + Vec3::new(0.0, -1.0, 0.0) * (0.06 * k * along * (-n.y).max(0.0) * loose) + n * 0.012 * k * along
                        }),
                    },
                );
            }
            "pants" | "hakama" => {
                let len = length.unwrap_or(1.0);
                let top = hips.y + if kind == "hakama" { 0.12 } else { 0.07 } * k;
                let bottom = knee + (ankle + 0.02 * k - knee) * len;
                let flare = if kind == "hakama" { 0.16 * k * loose } else { 0.0 };
                let span = (top - bottom).max(0.01);
                shell(
                    &mut mesh,
                    body,
                    &mat,
                    &Shell {
                        include: Box::new(move |p| p.y < top && p.y > bottom),
                        offset: Box::new(move |p, n| {
                            let t = ((top - p.y) / span).clamp(0.0, 1.0);
                            let flat = Vec3::new(n.x, 0.0, n.z).normalize_or(n);
                            n * lift + flat * flare * t.powf(1.2)
                        }),
                    },
                );
            }
            "skirt" => {
                let len = length.unwrap_or(0.7);
                let top = hips.y + 0.07 * k;
                lathe(&mut mesh, model, a, &mat, top, top + (knee - top) * len * 1.1, 1.35 * loose, 0.0);
            }
            "coat_tails" => {
                let len = length.unwrap_or(1.0);
                let top = hips.y + 0.1 * k;
                lathe(&mut mesh, model, a, &mat, top, top + (knee - 0.05 * k - top) * len, 1.25 * loose, 16.0);
            }
            "sash" | "belt" => {
                let (lo, hi) = if kind == "sash" { (hips.y + 0.07 * k, hips.y + 0.15 * k) } else { (hips.y + 0.05 * k, hips.y + 0.085 * k) };
                let off = 0.006 * k * (spec.outfit.len() as f32 * 0.35 + 1.0) * loose + if kind == "sash" { 0.012 * k } else { 0.006 * k };
                shell(&mut mesh, body, &mat, &Shell { include: Box::new(move |p| p.y > lo && p.y < hi), offset: Box::new(move |_, n| n * off) });
            }
            "boots" => {
                let len = length.unwrap_or(0.65);
                let top = ankle + (knee - ankle) * len;
                shell(&mut mesh, body, &mat, &Shell { include: Box::new(move |p| p.y < top), offset: Box::new(move |_, n| n * lift * 1.8) });
            }
            "shoes" => {
                let top = ankle + 0.025 * k;
                shell(&mut mesh, body, &mat, &Shell { include: Box::new(move |p| p.y < top), offset: Box::new(normal_push) });
            }
            "gloves" => {
                let len = length.unwrap_or(0.3);
                let cuff = hand - (hand - la) * len;
                let arm_y = j("leftHand").y;
                shell(&mut mesh, body, &mat, &Shell { include: Box::new(move |p| p.x.abs() > cuff && (p.y - arm_y).abs() < 0.2), offset: Box::new(normal_push) });
            }
            "scarf" => {
                let lo = neck.y - 0.03 * k;
                let hi = a.chin_y() + 0.005;
                shell(&mut mesh, body, &mat, &Shell { include: Box::new(move |p| p.y > lo && p.y < hi), offset: Box::new(move |_, n| n * 0.02 * k * loose) });
            }
            other => {
                warnings.push(format!("unknown outfit piece {other:?} (pieces: {})", PIECES.join(", ")));
                continue;
            }
        }
        materials.entry(mat.clone()).or_insert_with(|| {
            json!({ "color": color, "shade": tint(color, -0.3), "shade2": tint(color, -0.5), "shade2_threshold": -0.55,
                     "rim": 0.25, "rim_color": tint(color, 0.5), "line_color": tint(color, -0.85), "line_width": 1.8 })
        });
    }
    (mesh, warnings)
}
