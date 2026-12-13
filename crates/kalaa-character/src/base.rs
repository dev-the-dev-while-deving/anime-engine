//! Kalaa's own base body, made entirely in code (so it is MIT/Apache like the rest of the engine): an anime
//! proportioned figure of about 7 heads, in a T-pose, facing +z, on a VRM-style humanoid skeleton, with
//! shape sliders as morph targets. The character builder works on any base with the same joint names, so a
//! base sculpted in Blender can replace this one.

use glam::{Quat, Vec3};
use serde_json::json;

use crate::model::{Joint, Mesh, Model, Target};
use crate::sdf::{surface_nets, Field, Prim, Shape};

/// The humanoid joints, VRM names, with parent and rest position (metres, y up, facing +z, the character's
/// left on +x). Fingers are not split yet: hands are mittens.
pub const SKELETON: &[(&str, Option<&str>, [f32; 3])] = &[
    ("hips", None, [0.0, 0.90, 0.0]),
    ("spine", Some("hips"), [0.0, 0.99, 0.0]),
    ("chest", Some("spine"), [0.0, 1.11, 0.0]),
    ("upperChest", Some("chest"), [0.0, 1.22, 0.0]),
    ("neck", Some("upperChest"), [0.0, 1.345, -0.01]),
    ("head", Some("neck"), [0.0, 1.435, 0.0]),
    ("leftShoulder", Some("upperChest"), [0.03, 1.315, -0.01]),
    ("leftUpperArm", Some("leftShoulder"), [0.165, 1.32, -0.015]),
    ("leftLowerArm", Some("leftUpperArm"), [0.425, 1.32, -0.02]),
    ("leftHand", Some("leftLowerArm"), [0.655, 1.32, -0.01]),
    ("rightShoulder", Some("upperChest"), [-0.03, 1.315, -0.01]),
    ("rightUpperArm", Some("rightShoulder"), [-0.165, 1.32, -0.015]),
    ("rightLowerArm", Some("rightUpperArm"), [-0.425, 1.32, -0.02]),
    ("rightHand", Some("rightLowerArm"), [-0.655, 1.32, -0.01]),
    ("leftUpperLeg", Some("hips"), [0.085, 0.865, 0.0]),
    ("leftLowerLeg", Some("leftUpperLeg"), [0.085, 0.47, 0.005]),
    ("leftFoot", Some("leftLowerLeg"), [0.085, 0.075, -0.015]),
    ("leftToes", Some("leftFoot"), [0.085, 0.02, 0.105]),
    ("rightUpperLeg", Some("hips"), [-0.085, 0.865, 0.0]),
    ("rightLowerLeg", Some("rightUpperLeg"), [-0.085, 0.47, 0.005]),
    ("rightFoot", Some("rightLowerLeg"), [-0.085, 0.075, -0.015]),
    ("rightToes", Some("rightFoot"), [-0.085, 0.02, 0.105]),
];

/// The shape sliders the base carries as morph targets. A spec sets them from -1 to 1.
pub const SHAPES: &[&str] = &[
    "body_muscle",
    "body_weight",
    "body_bust",
    "body_waist",
    "body_hips",
    "body_belly",
    "face_width",
    "face_jaw",
    "face_chin",
    "face_cheeks",
    "face_length",
];

/// Multipliers on the base body's shapes; every slider is one of these pushed to its +1 value.
#[derive(Clone, Copy, Debug)]
struct Shaping {
    limb: f32,
    torso: f32,
    shoulder: f32,
    bust: f32,
    waist: f32,
    hips: f32,
    belly: f32,
    face_w: f32,
    jaw: f32,
    chin: f32,
    cheeks: f32,
    face_len: f32,
}

impl Default for Shaping {
    fn default() -> Self {
        Self {
            limb: 1.0,
            torso: 1.0,
            shoulder: 1.0,
            bust: 0.0,
            waist: 1.0,
            hips: 1.0,
            belly: 0.0,
            face_w: 1.0,
            jaw: 1.0,
            chin: 0.0,
            cheeks: 0.0,
            face_len: 0.0,
        }
    }
}

impl Shaping {
    fn slider(name: &str) -> Shaping {
        let mut s = Shaping::default();
        match name {
            "body_muscle" => {
                s.limb = 1.3;
                s.torso = 1.1;
                s.shoulder = 1.25;
            }
            "body_weight" => {
                s.limb = 1.12;
                s.waist = 1.15;
                s.hips = 1.08;
                s.belly = 0.6;
            }
            "body_bust" => s.bust = 1.0,
            "body_waist" => s.waist = 1.25,
            "body_hips" => s.hips = 1.18,
            "body_belly" => s.belly = 1.0,
            "face_width" => s.face_w = 1.12,
            "face_jaw" => s.jaw = 1.3,
            "face_chin" => s.chin = 1.0,
            "face_cheeks" => s.cheeks = 1.0,
            "face_length" => s.face_len = 1.0,
            _ => {}
        }
        s
    }
}

fn j(name: &str) -> usize {
    SKELETON.iter().position(|(n, _, _)| *n == name).expect("known joint")
}

fn p(name: &str) -> Vec3 {
    Vec3::from(SKELETON[j(name)].2)
}

fn ell(c: Vec3, r: Vec3, joint: &str, blend: f32) -> Prim {
    Prim { shape: Shape::Ellipsoid { c, r }, joint: j(joint), blend }
}

fn cone(a: Vec3, b: Vec3, ra: f32, rb: f32, depth: f32, joint: &str, blend: f32) -> Prim {
    Prim { shape: Shape::Cone { a, b, ra, rb, depth }, joint: j(joint), blend }
}

fn body(s: &Shaping) -> Field {
    let mut v = Vec::new();
    let l = s.limb;
    // Torso: pelvis, belly, waist, ribcage.
    v.push(ell(Vec3::new(0.0, 0.905, -0.005), Vec3::new(0.135 * s.hips, 0.1, 0.095), "hips", 0.0));
    v.push(ell(Vec3::new(0.0, 1.02, 0.0), Vec3::new(0.105 * s.waist, 0.1, 0.075 * s.waist.sqrt()), "spine", 0.06));
    if s.belly > 0.0 {
        v.push(ell(Vec3::new(0.0, 0.98, 0.03), Vec3::new(0.1, 0.08, 0.075) * (0.9 + 0.2 * s.belly), "spine", 0.05));
    }
    v.push(ell(Vec3::new(0.0, 1.19, -0.005), Vec3::new(0.125 * s.torso, 0.135, 0.088 * s.torso), "chest", 0.06));
    v.push(ell(Vec3::new(0.0, 1.27, -0.012), Vec3::new(0.14 * s.torso * s.shoulder.sqrt(), 0.07, 0.075), "upperChest", 0.05));
    if s.bust > 0.0 {
        for x in [-1.0f32, 1.0] {
            v.push(ell(Vec3::new(0.052 * x, 1.2, 0.055), Vec3::new(0.055, 0.05, 0.045) * s.bust.sqrt(), "chest", 0.04));
        }
    }
    // Glutes.
    for x in [-1.0f32, 1.0] {
        v.push(ell(Vec3::new(0.06 * x, 0.86, -0.04), Vec3::new(0.07 * s.hips, 0.075, 0.065), "hips", 0.05));
    }
    // Neck.
    v.push(cone(p("neck") - Vec3::Y * 0.04, p("head") + Vec3::Y * 0.04, 0.045 * s.limb.sqrt(), 0.037, 1.0, "neck", 0.04));
    // Head: cranium, then a tapered jaw to a small anime chin, ears.
    let hc = p("head") + Vec3::new(0.0, 0.12, -0.005);
    let fw = s.face_w;
    v.push(ell(hc, Vec3::new(0.092 * fw, 0.103, 0.1), "head", 0.0));
    let chin = Vec3::new(0.0, 1.452 - 0.012 * s.face_len - 0.006 * s.chin, 0.068 + 0.008 * s.chin);
    v.push(cone(hc + Vec3::new(0.0, -0.035, 0.01), chin, 0.078 * fw, 0.016 + 0.005 * (s.jaw - 1.0), 1.0, "head", 0.03));
    for x in [-1.0f32, 1.0] {
        // Jaw corners give the face its width at the bottom.
        v.push(ell(Vec3::new(0.05 * x * fw * s.jaw.sqrt(), 1.5 - 0.006 * s.face_len, 0.03), Vec3::new(0.04, 0.045, 0.05) * s.jaw.powf(0.3), "head", 0.035));
        if s.cheeks > 0.0 {
            v.push(ell(Vec3::new(0.05 * x * fw, 1.525, 0.06), Vec3::splat(0.028 * s.cheeks.sqrt()), "head", 0.03));
        }
        v.push(ell(Vec3::new(0.09 * x * fw, 1.54, -0.005), Vec3::new(0.012, 0.025, 0.017), "head", 0.01));
    }
    for (side, x) in [("left", 1.0f32), ("right", -1.0)] {
        let jn = |n: &str| format!("{side}{n}");
        let sh = p(&jn("Shoulder"));
        let ua = p(&jn("UpperArm"));
        let la = p(&jn("LowerArm"));
        let hand = p(&jn("Hand"));
        // Shoulder cap (deltoid), arm, forearm, mitten hand with a thumb.
        v.push(cone(sh + Vec3::new(0.02 * x, 0.0, 0.0), ua + Vec3::new(0.015 * x, 0.0, 0.0), 0.05 * l, 0.048 * l * s.shoulder.sqrt(), 1.0, &jn("Shoulder"), 0.04));
        v.push(cone(ua, la, 0.041 * l, 0.031 * l, 1.0, &jn("UpperArm"), 0.03));
        v.push(cone(la, hand, 0.031 * l, 0.022 * l, 0.85, &jn("LowerArm"), 0.02));
        v.push(ell(hand + Vec3::new(0.075 * x, 0.0, 0.0), Vec3::new(0.068, 0.016, 0.04), &jn("Hand"), 0.025));
        v.push(cone(hand + Vec3::new(0.025 * x, -0.005, 0.03), hand + Vec3::new(0.07 * x, -0.01, 0.05), 0.012, 0.009, 1.0, &jn("Hand"), 0.012));
        let ul = p(&jn("UpperLeg"));
        let ll = p(&jn("LowerLeg"));
        let foot = p(&jn("Foot"));
        let toes = p(&jn("Toes"));
        // Thigh, shin with a calf, foot.
        v.push(cone(ul + Vec3::Y * 0.02, ll, 0.075 * l * s.hips.sqrt(), 0.047 * l, 1.0, &jn("UpperLeg"), 0.05));
        v.push(cone(ll, foot, 0.045 * l, 0.03 * l, 1.0, &jn("LowerLeg"), 0.03));
        v.push(ell(ll + Vec3::new(0.0, -0.13, -0.02), Vec3::new(0.042, 0.1, 0.043) * l, &jn("LowerLeg"), 0.04));
        v.push(cone(foot + Vec3::new(0.0, -0.025, -0.02), toes + Vec3::new(0.0, 0.0, 0.01), 0.04, 0.033, 1.0, &jn("Foot"), 0.03));
        v.push(cone(toes + Vec3::new(0.0, 0.0, 0.0), toes + Vec3::new(0.0, -0.005, 0.05), 0.026, 0.022, 1.0, &jn("Toes"), 0.02));
    }
    Field::new(v)
}

/// Skin weights from the shapes: each shape's influence falls off with how far its surface is from the
/// vertex, relative to the nearest shape, so joints blend over a few centimetres.
fn weights(field: &Field, p: Vec3) -> ([u16; 4], [f32; 4]) {
    let sigma = 0.018;
    let d: Vec<f32> = field.prims.iter().map(|pr| pr.shape.dist(p)).collect();
    let dmin = d.iter().copied().fold(f32::MAX, f32::min);
    let mut per_joint = vec![0f32; SKELETON.len()];
    for (pr, di) in field.prims.iter().zip(&d) {
        let x = (di - dmin) / sigma;
        if x < 6.0 {
            per_joint[pr.joint] += (-x * x).exp();
        }
    }
    let mut ranked: Vec<(usize, f32)> = per_joint.into_iter().enumerate().filter(|(_, w)| *w > 1e-4).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.truncate(4);
    let sum: f32 = ranked.iter().map(|r| r.1).sum();
    let mut js = [0u16; 4];
    let mut ws = [0f32; 4];
    for (k, (ji, w)) in ranked.iter().enumerate() {
        js[k] = *ji as u16;
        ws[k] = w / sum;
    }
    (js, ws)
}

/// Build the base body. `cell` is the mesh resolution in metres (0.006 for finals; coarser is faster).
pub fn kalaa_base(cell: f32) -> Model {
    let joints: Vec<Joint> = SKELETON
        .iter()
        .map(|(name, parent, pos)| {
            let parent_i = parent.map(j);
            let ppos = parent_i.map(|pi| Vec3::from(SKELETON[pi].2)).unwrap_or(Vec3::ZERO);
            Joint {
                name: (*name).into(),
                parent: parent_i,
                translation: Vec3::from(*pos) - ppos,
                rotation: Quat::IDENTITY,
            }
        })
        .collect();
    let field = body(&Shaping::default());
    let (positions, indices) = surface_nets(&field, cell);
    let mut mesh = Mesh {
        name: "body".into(),
        normals: positions.iter().map(|&q| field.grad(q)).collect(),
        ..Default::default()
    };
    for &q in &positions {
        let (js, ws) = weights(&field, q);
        mesh.joints.push(js);
        mesh.weights.push(ws);
    }
    // Sliders: move every vertex onto the slider's version of the surface.
    for name in SHAPES {
        let f = body(&Shaping::slider(name));
        let deltas = positions
            .iter()
            .map(|&q| {
                let moved = f.project(q, 6);
                let d = moved - q;
                // Guard against a projection jumping to a different part of the body.
                if d.length() > 0.05 { Vec3::ZERO } else { d }
            })
            .collect();
        mesh.targets.push(Target { name: (*name).into(), positions: deltas });
    }
    mesh.positions = positions;
    mesh.primitive("skin").extend(indices);
    let mut model = Model { joints, meshes: vec![mesh], ..Default::default() };
    model.materials.insert("skin".into(), json!({ "color": "#ffe6d8" }));
    model.extras.insert("kalaa_base".into(), json!({ "name": "kalaa-base", "version": 1, "cell": cell }));
    model
}
