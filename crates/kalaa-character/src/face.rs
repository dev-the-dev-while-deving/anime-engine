//! Anime face parts drawn onto the head as thin layers that follow its surface: eyes (white, iris with a
//! darker top, pupil, highlight, lashes), brows, a nose mark and a mouth. Expressions are morph targets
//! named as in VRM 1.0 (`blink`, `happy`, `aa`, ...), so animation drives them by weight.

use glam::{Vec2, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::build::{tint, Anatomy};
use crate::geom::Geo;
use crate::model::{Mesh, Target};
use crate::spec::CharacterSpec;

/// Expression morph targets on the face mesh, VRM 1.0 preset names.
pub const EXPRESSIONS: &[&str] = &[
    "blink", "blinkLeft", "blinkRight", "happy", "angry", "sad", "relaxed", "surprised", "aa", "ih", "ou", "ee", "oh",
];

#[derive(Clone, Copy, Default)]
struct Expr {
    close_l: f32,
    close_r: f32,
    happy: f32,
    angry: f32,
    sad: f32,
    relaxed: f32,
    surprised: f32,
    /// Mouth: how open, how wide (1 normal), how much the corners turn up.
    open: f32,
    wide: f32,
    smile: f32,
}

impl Expr {
    fn named(name: &str) -> Expr {
        let mut e = Expr { wide: 1.0, ..Default::default() };
        match name {
            "blink" => {
                e.close_l = 1.0;
                e.close_r = 1.0;
            }
            "blinkLeft" => e.close_l = 1.0,
            "blinkRight" => e.close_r = 1.0,
            "happy" => {
                e.happy = 1.0;
                e.smile = 1.0;
                e.open = 0.25;
                e.wide = 1.1;
            }
            "angry" => {
                e.angry = 1.0;
                e.smile = -0.6;
                e.wide = 0.85;
            }
            "sad" => {
                e.sad = 1.0;
                e.smile = -0.8;
                e.wide = 0.9;
            }
            "relaxed" => {
                e.relaxed = 1.0;
                e.smile = 0.5;
            }
            "surprised" => {
                e.surprised = 1.0;
                e.open = 0.6;
                e.wide = 0.6;
            }
            "aa" => {
                e.open = 1.0;
                e.wide = 0.85;
            }
            "ih" => {
                e.open = 0.3;
                e.wide = 1.15;
            }
            "ou" => {
                e.open = 0.55;
                e.wide = 0.55;
            }
            "ee" => {
                e.open = 0.45;
                e.wide = 1.1;
            }
            "oh" => {
                e.open = 0.8;
                e.wide = 0.7;
            }
            _ => {}
        }
        e
    }
}

/// One drawn layer: a material, how far it sits off the skin, and its 2D shape on the face plane.
struct Layer {
    material: &'static str,
    lift: f32,
    kind: Kind,
}

enum Kind {
    /// Filled outline with a centre point.
    Fan(Vec<Vec2>, Vec2),
    /// Strip between two rows.
    Strip(Vec<Vec2>, Vec<Vec2>),
}

struct EyeCurves {
    w: f32,
    upper: Vec<f32>,
    lower: Vec<f32>,
    baseline: Vec<f32>,
}

const N: usize = 17;

/// All the face's layers for one expression. `u` runs to the character's left (+x), `v` up, in metres from
/// the face's centre line and the eye line.
fn layers(spec: &CharacterSpec, e: &Expr) -> Vec<Layer> {
    let eyes = &spec.face.eyes;
    let mut out = Vec::new();
    let w = 0.040 * eyes.size;
    let h = w / eyes.aspect.clamp(0.6, 2.5) * (1.0 + 0.18 * e.surprised);
    let ex = 0.036 * eyes.spacing * eyes.size.sqrt();
    let tilt = eyes.tilt_deg.to_radians().tan();
    let (arch_up, arch_lo) = match eyes.shape.as_str() {
        "round" => (1.0, 1.0),
        "narrow" => (0.8, 0.45),
        _ => (0.75, 0.7),
    };
    for (s, close) in [(1.0f32, e.close_l), (-1.0, e.close_r)] {
        // Lid curves from the inner corner (t = 0) to the outer (t = 1).
        let mut c = EyeCurves { w, upper: vec![], lower: vec![], baseline: vec![] };
        for i in 0..N {
            let t = i as f32 / (N - 1) as f32;
            let base = t * w * tilt;
            let peak = (std::f32::consts::PI * t.powf(0.85)).sin().max(0.0);
            let mut up = base + h * 0.62 * peak.powf(arch_up);
            let mut lo = base - h * 0.38 * (std::f32::consts::PI * t).sin().max(0.0).powf(arch_lo + 0.3);
            // Happy: eyes close into upward arcs.
            let arc = base + h * 0.22 * (std::f32::consts::PI * t).sin();
            let happy = e.happy * 0.85;
            up += (arc + 0.001 - up) * happy;
            lo += (arc - lo) * happy;
            up -= e.angry * h * 0.28 * (1.0 - t) * peak + e.sad * h * 0.22 * t * peak + e.relaxed * h * 0.25 * peak;
            // Blink: both lids meet a little above the lower lid.
            let line = lo + (up - lo) * 0.25;
            up += (line - up) * close;
            lo += (line - lo) * close;
            c.upper.push(up);
            c.lower.push(lo.min(up));
            c.baseline.push(base);
        }
        eye_layers(&mut out, &c, s, ex, eyes, e);
        brow_layer(&mut out, spec, s, ex, w, h, e);
    }
    nose_layer(&mut out);
    mouth_layer(&mut out, spec, e);
    out
}

fn eye_layers(out: &mut Vec<Layer>, c: &EyeCurves, s: f32, ex: f32, eyes: &crate::spec::Eyes, e: &Expr) {
    let to_face = |x: f32, y: f32| Vec2::new(s * (ex - c.w * 0.5 + x), y);
    let t_of = |x: f32| (x / c.w).clamp(0.0, 1.0) * (N - 1) as f32;
    let sample = |v: &[f32], x: f32| {
        let f = t_of(x);
        let i = (f.floor() as usize).min(N - 2);
        v[i] + (v[i + 1] - v[i]) * (f - i as f32)
    };
    let clamp_in = |x: f32, y: f32| {
        let x = x.clamp(0.0, c.w);
        let (lo, up) = (sample(&c.lower, x), sample(&c.upper, x));
        to_face(x, y.clamp(lo, up))
    };
    // White.
    let mut outline: Vec<Vec2> = (0..N).map(|i| to_face(c.w * i as f32 / (N - 1) as f32, c.upper[i])).collect();
    outline.extend((1..N - 1).rev().map(|i| to_face(c.w * i as f32 / (N - 1) as f32, c.lower[i])));
    let mid = N / 2;
    out.push(Layer { material: "eye_white", lift: 0.0006, kind: Kind::Fan(outline, to_face(c.w * 0.5, (c.upper[mid] + c.lower[mid]) * 0.5)) });
    // Iris, its darker top, pupil, highlight: ellipses clamped inside the lids, so blinking hides them.
    let icx = c.w * 0.5;
    let icy = c.baseline[mid] + 0.06 * c.w * 0.5 * (1.0 - e.happy);
    let iris_scale = eyes.iris_size * (1.0 - 0.2 * e.surprised);
    let (ru, rv) = (c.w * 0.3 * iris_scale, c.w * 0.42 * iris_scale);
    let ellipse = |cx: f32, cy: f32, rx: f32, ry: f32, top_only: bool| -> (Vec<Vec2>, Vec2) {
        let m = 24;
        let pts = (0..m)
            .map(|k| {
                let a = if top_only {
                    std::f32::consts::PI * k as f32 / (m - 1) as f32
                } else {
                    std::f32::consts::TAU * k as f32 / m as f32
                };
                let y = if top_only { cy + ry * a.sin() } else { cy + ry * a.sin() };
                let y = if top_only && k == 0 || top_only && k == m - 1 { cy } else { y };
                clamp_in(cx + rx * a.cos(), y)
            })
            .collect();
        (pts, clamp_in(cx, cy + if top_only { ry * 0.4 } else { 0.0 }))
    };
    let (p, cc) = ellipse(icx, icy, ru, rv, false);
    out.push(Layer { material: "iris", lift: 0.0011, kind: Kind::Fan(p, cc) });
    let (p, cc) = ellipse(icx, icy + rv * 0.05, ru * 0.98, rv * 0.95, true);
    out.push(Layer { material: "iris_dark", lift: 0.0015, kind: Kind::Fan(p, cc) });
    let (p, cc) = ellipse(icx, icy - rv * 0.05, ru * 0.42, rv * 0.5, false);
    out.push(Layer { material: "pupil", lift: 0.0019, kind: Kind::Fan(p, cc) });
    let (p, cc) = ellipse(icx + ru * 0.35 * s.signum() * 0.0 + ru * 0.3, icy + rv * 0.45, ru * 0.28, rv * 0.2, false);
    out.push(Layer { material: "eye_highlight", lift: 0.0023, kind: Kind::Fan(p, cc) });
    // Upper lash line, thicker towards the outer corner, with a small wing past it.
    let lash_n = N + 3;
    let mut a = Vec::new();
    let mut b = Vec::new();
    for i in 0..lash_n {
        let t = i as f32 / (N - 1) as f32;
        let x = c.w * t;
        let y = if t <= 1.0 {
            sample(&c.upper, x)
        } else {
            let slope = (c.upper[N - 1] - c.upper[N - 2]) * (N - 1) as f32 / c.w;
            c.upper[N - 1] + slope.min(0.0) * (x - c.w) * 0.6 - (x - c.w) * 0.25
        };
        let th = 0.0018 + 0.0042 * t.min(1.0).powf(1.3) * (1.0 - 0.6 * (t - 1.0).max(0.0) * 6.0).max(0.1);
        a.push(to_face(x, y - 0.0009));
        b.push(to_face(x, y + th));
    }
    out.push(Layer { material: "lashes", lift: 0.0027, kind: Kind::Strip(a, b) });
    // Short lower lash near the outer corner.
    let mut a = Vec::new();
    let mut b = Vec::new();
    for i in (N * 3 / 5)..N {
        let x = c.w * i as f32 / (N - 1) as f32;
        let y = c.lower[i];
        a.push(to_face(x, y - 0.0011));
        b.push(to_face(x, y + 0.0002));
    }
    out.push(Layer { material: "lashes", lift: 0.0013, kind: Kind::Strip(a, b) });
}

fn brow_layer(out: &mut Vec<Layer>, spec: &CharacterSpec, s: f32, ex: f32, w: f32, h: f32, e: &Expr) {
    let br = &spec.face.brows;
    let tan = br.angle_deg.to_radians().tan();
    let lift = h * 0.62 + 0.011 + br.height_cm * 0.01 + e.surprised * 0.008 + e.happy * 0.002;
    let mut a = Vec::new();
    let mut b = Vec::new();
    let n = 12;
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let x = -w * 0.55 + w * 1.2 * t;
        let inner = 1.0 - t;
        let y = lift + 0.004 * (std::f32::consts::PI * t).sin() - tan * inner * w * 0.5 - e.angry * 0.006 * inner + e.sad * 0.006 * inner
            + w * 0.6 * spec.face.eyes.tilt_deg.to_radians().tan() * t;
        let th = 0.0032 * br.thickness * (1.0 - 0.6 * t);
        a.push(Vec2::new(s * (ex + x), y));
        b.push(Vec2::new(s * (ex + x), y + th));
    }
    out.push(Layer { material: "brows", lift: 0.0012, kind: Kind::Strip(a, b) });
}

fn nose_layer(out: &mut Vec<Layer>) {
    // A small shadow mark under the nose tip, slightly to the side away from the key light.
    let y = -0.034;
    let pts = vec![Vec2::new(-0.004, y), Vec2::new(0.001, y - 0.0012), Vec2::new(0.0005, y + 0.003)];
    out.push(Layer { material: "nose", lift: 0.0005, kind: Kind::Fan(pts, Vec2::new(-0.0005, y + 0.0004)) });
}

fn mouth_layer(out: &mut Vec<Layer>, spec: &CharacterSpec, e: &Expr) {
    let m = &spec.face.mouth;
    let cy = -0.061 + m.height_cm * 0.01;
    let hw = 0.0125 * m.width * e.wide;
    let smile = 0.15 + e.smile;
    let n = 13;
    let mut upper = Vec::new();
    let mut lower = Vec::new();
    for i in 0..n {
        let x = -hw + 2.0 * hw * i as f32 / (n - 1) as f32;
        let f = x / hw;
        let curve = smile * 0.0045 * f * f;
        let up = curve + 0.0005 - 0.0012 * e.open * (1.0 - f * f);
        let drop = 0.0013 + 0.017 * e.open * (1.0 - f * f).max(0.0).powf(0.7);
        upper.push(Vec2::new(x, cy + up));
        lower.push(Vec2::new(x, cy + up - drop));
    }
    let mut outline = upper.clone();
    outline.extend(lower[1..n - 1].iter().rev());
    let c = (upper[n / 2] + lower[n / 2]) * 0.5;
    out.push(Layer { material: "mouth", lift: 0.0007, kind: Kind::Fan(outline, c) });
}

/// Build the face mesh with its expression targets, bound to the head joint.
pub fn build(spec: &CharacterSpec, a: &Anatomy, materials: &mut BTreeMap<String, Value>) -> Mesh {
    let eye_y = a.face_y(0.42) + spec.face.eyes.height_cm * 0.01;
    let cx = (a.head_lo.x + a.head_hi.x) * 0.5;
    // Face-plane sizes were designed for a head about 0.215 m tall; scale with the real one.
    let k = (a.top_y() - a.chin_y()) / 0.215;
    let place = |p: Vec2, lift: f32| -> Vec3 {
        let x = cx + p.x * k;
        let y = eye_y + p.y * k;
        match a.head_surface.front(x, y) {
            Some(hit) => hit.point + hit.normal * lift,
            None => Vec3::new(x, y, a.skull_c.z + a.skull_r.z),
        }
    };
    let geometry = |e: &Expr| -> Vec<(&'static str, Geo)> {
        layers(spec, e)
            .into_iter()
            .map(|l| {
                let mut g = Geo::default();
                match l.kind {
                    Kind::Fan(pts, c) => {
                        let pts: Vec<Vec3> = pts.iter().map(|p| place(*p, l.lift)).collect();
                        g.fan(&pts, place(c, l.lift));
                    }
                    Kind::Strip(x, y) => {
                        let x: Vec<Vec3> = x.iter().map(|p| place(*p, l.lift)).collect();
                        let y: Vec<Vec3> = y.iter().map(|p| place(*p, l.lift)).collect();
                        g.strip(&x, &y);
                    }
                }
                (l.material, g)
            })
            .collect()
    };
    let neutral = geometry(&Expr { wide: 1.0, ..Default::default() });
    let mut mesh = Mesh { name: "face".into(), ..Default::default() };
    let skull = a.skull_c;
    for (mat, mut g) in neutral {
        // Face the layers outwards (winding chosen on the neutral shape, shared by every target).
        g.orient_away(|_| skull - Vec3::Z * 0.05);
        let base = mesh.push_rigid(&g.positions, a.head_joint);
        mesh.primitive(mat).extend(g.indices.iter().map(|i| i + base));
    }
    for name in EXPRESSIONS {
        let moved: Vec<Vec3> = geometry(&Expr::named(name)).into_iter().flat_map(|(_, g)| g.positions).collect();
        let deltas = moved.iter().zip(&mesh.positions).map(|(m, p)| *m - *p).collect();
        mesh.targets.push(Target { name: (*name).into(), positions: deltas });
    }
    let eyes = &spec.face.eyes;
    let hair = &spec.hair.color;
    let brow = spec.face.brows.color.clone().unwrap_or_else(|| tint(hair, -0.45));
    let flat = |c: &str| json!({ "color": c, "shade": c, "line_width": 0.0, "receive_shadows": false });
    materials.insert("eye_white".into(), json!({ "color": "#fbfbff", "shade": "#d9dcf0", "line_width": 0.0, "receive_shadows": false }));
    materials.insert("iris".into(), json!({ "color": eyes.iris, "shade": tint(&eyes.iris, -0.35), "line_width": 0.0, "receive_shadows": false }));
    materials.insert("iris_dark".into(), flat(&tint(&eyes.iris, -0.6)));
    materials.insert("pupil".into(), flat(&tint(&eyes.iris, -0.85)));
    materials.insert("eye_highlight".into(), json!({ "color": "#ffffff", "emissive": 1.2, "line_width": 0.0 }));
    materials.insert("lashes".into(), flat(&eyes.lashes));
    materials.insert("brows".into(), flat(&brow));
    materials.insert("nose".into(), flat(&tint(&spec.skin, -0.3)));
    materials.insert("mouth".into(), flat(&spec.face.mouth.color));
    mesh
}
