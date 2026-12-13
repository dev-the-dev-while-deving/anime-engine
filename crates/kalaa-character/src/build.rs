//! Turn a base body and a [`CharacterSpec`] into a finished, rigged character.
//!
//! 1. Shape sliders: the base's morph targets are mixed in and baked (they are design choices, not
//!    animation).
//! 2. Proportions: each joint can stretch along its bone, thicken across it or scale as a whole; the
//!    skeleton moves to match and the skin follows its weights, so the rig stays right for the new body.
//! 3. Height: everything scales to the asked height.
//! 4. Parts: face (eyes, brows, mouth with expression morphs), hair, outfit, weapon, each bound to the rig.
//! 5. Toon materials for every part, overridable from the spec.

use glam::{Mat3, Mat4, Vec3};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

use crate::geom::RayMesh;
use crate::model::{Mesh, Model, ModelError};
use crate::spec::CharacterSpec;

/// Joint positions and the head's measurements on a finished body, for placing parts.
pub struct Anatomy {
    pub joints: BTreeMap<String, Vec3>,
    pub head_joint: u16,
    /// Head (skull and face, from the vertices the head bone moves) bounding box.
    pub head_lo: Vec3,
    pub head_hi: Vec3,
    /// Centre and radii of the cranium (head above the eyes), for hair.
    pub skull_c: Vec3,
    pub skull_r: Vec3,
    /// The head's surface, for rays.
    pub head_surface: RayMesh,
    pub body: Mesh,
}

impl Anatomy {
    pub fn j(&self, name: &str) -> Vec3 {
        self.joints.get(name).copied().unwrap_or(Vec3::ZERO)
    }
    pub fn chin_y(&self) -> f32 {
        self.head_lo.y
    }
    pub fn top_y(&self) -> f32 {
        self.head_hi.y
    }
    /// A height on the face, 0 at the chin to 1 at the top of the head.
    pub fn face_y(&self, f: f32) -> f32 {
        self.chin_y() + (self.top_y() - self.chin_y()) * f
    }

    fn new(model: &Model) -> Result<Self, ModelError> {
        let head = model
            .joint("head")
            .ok_or_else(|| ModelError("the base has no joint called \"head\"".into()))? as u16;
        let world = model.world();
        let joints = model
            .joints
            .iter()
            .zip(&world)
            .map(|(j, w)| (j.name.clone(), w.w_axis.truncate()))
            .collect();
        let body = model
            .mesh("body")
            .or(model.meshes.first())
            .ok_or_else(|| ModelError("the base has no mesh".into()))?
            .clone();
        let head_w = |i: usize| -> f32 {
            (0..4).filter(|&k| body.joints[i][k] == head).map(|k| body.weights[i][k]).sum()
        };
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        let mut head_verts = Vec::new();
        for i in 0..body.positions.len() {
            if head_w(i) > 0.5 {
                lo = lo.min(body.positions[i]);
                hi = hi.max(body.positions[i]);
                head_verts.push(body.positions[i]);
            }
        }
        if head_verts.is_empty() {
            return Err(ModelError("no vertices are bound to the head joint".into()));
        }
        let eye_y = lo.y + (hi.y - lo.y) * 0.42;
        let mut slo = Vec3::splat(f32::MAX);
        let mut shi = Vec3::splat(f32::MIN);
        for p in head_verts.iter().filter(|p| p.y > eye_y) {
            slo = slo.min(*p);
            shi = shi.max(*p);
        }
        let skull_c = Vec3::new((slo.x + shi.x) * 0.5, eye_y, (slo.z + shi.z) * 0.5);
        let skull_r = Vec3::new((shi.x - slo.x) * 0.5, shi.y - eye_y, (shi.z - slo.z) * 0.5);
        let mut tris = Vec::new();
        let mut norms = Vec::new();
        for prim in &body.primitives {
            for t in prim.indices.chunks_exact(3) {
                let t = [t[0], t[1], t[2]].map(|i| i as usize);
                if t.iter().any(|&i| head_w(i) > 0.2) {
                    tris.push(t.map(|i| body.positions[i]));
                    norms.push(t.map(|i| body.normals[i]));
                }
            }
        }
        Ok(Self {
            joints,
            head_joint: head,
            head_lo: lo,
            head_hi: hi,
            skull_c,
            skull_r,
            head_surface: RayMesh::new(tris, norms),
            body,
        })
    }
}

/// How one joint changes: stretch along its bone, thickness across it, overall scale.
#[derive(Clone, Copy, Debug)]
struct JointScale {
    length: f32,
    thickness: f32,
    uniform: f32,
}

impl Default for JointScale {
    fn default() -> Self {
        Self { length: 1.0, thickness: 1.0, uniform: 1.0 }
    }
}

fn joint_scales(spec: &CharacterSpec) -> BTreeMap<&'static str, JointScale> {
    let b = &spec.body;
    let mut m: BTreeMap<&'static str, JointScale> = BTreeMap::new();
    let mut set = |names: &[&'static str], f: &dyn Fn(&mut JointScale)| {
        for n in names {
            f(m.entry(n).or_default());
        }
    };
    set(&["head"], &|s| s.uniform = b.head_size);
    set(&["neck"], &|s| s.length = b.neck);
    set(&["spine", "chest", "upperChest"], &|s| s.length = b.torso);
    set(&["leftShoulder", "rightShoulder"], &|s| s.length = b.shoulders);
    set(&["leftUpperArm", "rightUpperArm", "leftLowerArm", "rightLowerArm"], &|s| {
        s.length = b.arms;
        s.thickness = b.arm_thickness;
    });
    set(&["leftHand", "rightHand"], &|s| s.uniform = b.hands);
    set(&["leftUpperLeg", "rightUpperLeg", "leftLowerLeg", "rightLowerLeg"], &|s| {
        s.length = b.legs;
        s.thickness = b.leg_thickness;
    });
    set(&["leftFoot", "rightFoot", "leftToes", "rightToes"], &|s| s.uniform = b.feet);
    m
}

/// Bake the spec's shape sliders into the body.
fn apply_shapes(model: &mut Model, spec: &CharacterSpec) -> Vec<String> {
    let b = &spec.body;
    let f = &spec.face;
    let mut weights: BTreeMap<String, f32> = [
        ("body_muscle", b.muscle),
        ("body_weight", b.weight),
        ("body_bust", b.bust),
        ("body_waist", b.waist),
        ("body_hips", b.hips),
        ("body_belly", b.belly),
        ("face_width", f.width),
        ("face_jaw", f.jaw),
        ("face_chin", f.chin),
        ("face_cheeks", f.cheeks),
        ("face_length", f.length),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    for (k, v) in &spec.shapes {
        weights.insert(k.clone(), *v);
    }
    let mut unknown = Vec::new();
    for (name, w) in &weights {
        if *w == 0.0 {
            continue;
        }
        let mut found = false;
        for mesh in &mut model.meshes {
            if let Some(t) = mesh.target(name) {
                let d = t.positions.clone();
                for (p, d) in mesh.positions.iter_mut().zip(d) {
                    *p += d * w.clamp(-1.5, 1.5);
                }
                found = true;
            }
        }
        if !found {
            unknown.push(name.clone());
        }
    }
    for mesh in &mut model.meshes {
        mesh.targets.clear();
    }
    unknown
}

/// Stretch and scale joints, moving the skeleton and baking the change into the skin.
fn apply_proportions(model: &mut Model, spec: &CharacterSpec) {
    let scales = joint_scales(spec);
    let world = model.world();
    let old: Vec<Vec3> = world.iter().map(|w| w.w_axis.truncate()).collect();
    let n = model.joints.len();
    let scale_of = |i: usize| scales.get(model.joints[i].name.as_str()).copied().unwrap_or_default();
    // New joint positions: a child's offset grows with its parent's length and overall scale.
    let mut new = old.clone();
    for i in 0..n {
        if let Some(p) = model.joints[i].parent {
            let s = scale_of(p);
            new[i] = new[p] + (old[i] - old[p]) * s.length * s.uniform;
        }
    }
    // Each joint's deformation: about its old position, along its bone direction, then moved.
    let deform: Vec<Mat4> = (0..n)
        .map(|i| {
            let s = scale_of(i);
            let child = (0..n).find(|&c| model.joints[c].parent == Some(i));
            let dir = match (child, model.joints[i].parent) {
                (Some(c), _) => old[c] - old[i],
                (None, Some(p)) => old[i] - old[p],
                _ => Vec3::Y,
            }
            .normalize_or(Vec3::Y);
            let dd = Mat3::from_cols(dir * dir.x, dir * dir.y, dir * dir.z);
            let m = (dd * s.length + (Mat3::IDENTITY - dd) * s.thickness) * s.uniform;
            Mat4::from_translation(new[i]) * Mat4::from_mat3(m) * Mat4::from_translation(-old[i])
        })
        .collect();
    for mesh in &mut model.meshes {
        for (v, p) in mesh.positions.iter_mut().enumerate() {
            let mut q = Vec3::ZERO;
            for k in 0..4 {
                let w = mesh.weights[v][k];
                if w > 0.0 {
                    q += deform[mesh.joints[v][k] as usize].transform_point3(*p) * w;
                }
            }
            *p = q;
        }
    }
    // Write the joints back as local offsets (rotations unchanged).
    let rot: Vec<glam::Quat> = world.iter().map(|w| w.to_scale_rotation_translation().1).collect();
    for i in 0..n {
        model.joints[i].translation = match model.joints[i].parent {
            Some(p) => rot[p].inverse() * (new[i] - new[p]),
            None => new[i],
        };
    }
}

fn apply_height(model: &mut Model, height: f32) {
    let top = model
        .mesh("body")
        .or(model.meshes.first())
        .map(|m| m.positions.iter().map(|p| p.y).fold(f32::MIN, f32::max))
        .unwrap_or(1.0);
    if !(height > 0.3 && top > 0.0) {
        return;
    }
    let s = height / top;
    for j in &mut model.joints {
        j.translation *= s;
    }
    for m in &mut model.meshes {
        for p in &mut m.positions {
            *p *= s;
        }
    }
}

/// Lighten (+) or darken (-) an sRGB hex colour, shifting darker shades towards violet like anime colour
/// models do.
pub fn tint(hex: &str, amount: f32) -> String {
    let Some(c) = crate::model::hex_linear(hex) else { return hex.to_string() };
    let c = if amount >= 0.0 {
        c.map(|x| x + (1.0 - x) * amount)
    } else {
        let a = -amount;
        let cool = [0.32, 0.22, 0.48];
        [0, 1, 2].map(|i| c[i] * (1.0 - a) * (1.0 - 0.25 * a) + c[i] * cool[i] * a * 0.6)
    };
    crate::model::linear_hex(c)
}

/// The finished character and what the build had to say.
pub struct Built {
    pub model: Model,
    pub warnings: Vec<String>,
}

/// Build a character. `base_dir` is where a relative `base` path starts; `cell` is the built-in base's
/// mesh resolution (0.006 m for finals).
pub fn build(spec: &CharacterSpec, base_dir: &Path, cell: f32) -> Result<Built, ModelError> {
    let mut model = if spec.base.is_empty() || spec.base == "kalaa-base" {
        crate::base::kalaa_base(cell)
    } else {
        Model::load(&base_dir.join(&spec.base))?
    };
    let mut warnings = Vec::new();
    for name in apply_shapes(&mut model, spec) {
        warnings.push(format!("the base has no shape called {name:?}"));
    }
    apply_proportions(&mut model, spec);
    apply_height(&mut model, spec.height);
    for m in &mut model.meshes {
        m.recompute_normals();
        // The body takes its skin material from the spec.
        for p in &mut m.primitives {
            if p.material == "default" {
                p.material = "skin".into();
            }
        }
    }
    let anatomy = Anatomy::new(&model)?;

    let mut materials: BTreeMap<String, Value> = BTreeMap::new();
    let mut groups: BTreeMap<String, u32> = BTreeMap::new();
    let skin = &spec.skin;
    let center = anatomy.skull_c - Vec3::Y * 0.02;
    materials.insert(
        "skin".into(),
        json!({ "color": skin, "shade": tint(skin, -0.28), "shade_threshold": 0.15, "rim": 0.3,
                 "rim_color": tint(skin, 0.4), "line_color": tint(skin, -0.75), "line_width": 1.6 }),
    );
    // Faces get sphere-bent normals around the head for clean anime face shadows; that needs its own
    // material, so the head part of the skin uses `face_skin`.
    materials.insert(
        "face_skin".into(),
        json!({ "base": "skin", "sphere_normals": 0.75, "sphere_center": center.to_array() }),
    );
    groups.insert("skin".into(), 1);
    groups.insert("face_skin".into(), 1);
    split_face_skin(&mut model, &anatomy);

    let face = crate::face::build(spec, &anatomy, &mut materials);
    for m in face.primitives.iter() {
        groups.insert(m.material.clone(), 1);
    }
    model.meshes.push(face);
    if spec.hair.style != "none" {
        let (hair, mut w) = crate::hair::build(spec, &anatomy, &mut materials);
        warnings.append(&mut w);
        groups.insert("hair".into(), 2);
        model.meshes.push(hair);
    }
    if !spec.outfit.is_empty() {
        let (outfit, mut w) = crate::outfit::build(spec, &anatomy, &model, &mut materials);
        warnings.append(&mut w);
        for (i, p) in outfit.primitives.iter().enumerate() {
            groups.entry(p.material.clone()).or_insert(10 + i as u32);
        }
        model.meshes.push(outfit);
    }
    if let Some(wp) = &spec.weapon {
        let (weapon, mut w) = crate::weapon::build(wp, &anatomy, &model, &mut materials);
        warnings.append(&mut w);
        for p in &weapon.primitives {
            groups.insert(p.material.clone(), 30);
        }
        model.meshes.push(weapon);
    }
    // Spec overrides, then resolve "base" references so every material stands alone.
    for (name, over) in &spec.materials {
        let entry = materials.entry(name.clone()).or_insert_with(|| json!({}));
        if let Value::Object(m) = entry {
            for (k, v) in over {
                m.insert(k.clone(), v.clone());
            }
        }
    }
    let resolved: BTreeMap<String, Value> = materials
        .keys()
        .map(|k| (k.clone(), Value::Object(resolve(&materials, k, 0))))
        .collect();
    for m in &mut model.meshes {
        m.recompute_normals();
    }
    model.materials = resolved;
    model.extras.insert("kalaa_character".into(), serde_json::to_value(spec).unwrap_or(Value::Null));
    model.extras.insert("kalaa_line_groups".into(), json!(groups));
    Ok(Built { model, warnings })
}

fn resolve(all: &BTreeMap<String, Value>, name: &str, depth: usize) -> Map<String, Value> {
    let Some(Value::Object(m)) = all.get(name) else { return Map::new() };
    let mut out = match m.get("base").and_then(Value::as_str) {
        Some(b) if depth < 8 && b != name => resolve(all, b, depth + 1),
        _ => Map::new(),
    };
    for (k, v) in m {
        if k != "base" {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// Give the head's triangles the `face_skin` material.
fn split_face_skin(model: &mut Model, anatomy: &Anatomy) {
    let head = anatomy.head_joint;
    let neck_top = anatomy.chin_y() - 0.01;
    let Some(body) = model.mesh_mut("body") else { return };
    let mut keep = Vec::new();
    let mut face = Vec::new();
    for prim in std::mem::take(&mut body.primitives) {
        for t in prim.indices.chunks_exact(3) {
            let on_head = t.iter().all(|&i| {
                let i = i as usize;
                let w: f32 = (0..4).filter(|&k| body.joints[i][k] == head).map(|k| body.weights[i][k]).sum();
                w > 0.5 && body.positions[i].y > neck_top
            });
            if on_head && prim.material == "skin" {
                face.extend_from_slice(t);
            } else {
                keep.push((prim.material.clone(), [t[0], t[1], t[2]]));
            }
        }
    }
    for (m, t) in keep {
        body.primitive(&m).extend(t);
    }
    body.primitive("face_skin").extend(face);
}
