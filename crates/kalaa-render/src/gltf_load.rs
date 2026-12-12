//! Loading models exported from Blender (or anything else) as glTF 2.0 (`.gltf` or `.glb`).
//!
//! This first pass loads static geometry: every triangle mesh in the file's default scene, with node transforms
//! applied, merged into one [`MeshData`]. Vertex colours are the glTF base colour factor times `COLOR_0`.
//! [`load_character`] reads rigged characters (VRM from VRoid Studio, or the character creator's glTF) with
//! skins, morph targets, textures and toon materials.

use glam::{Mat4, Vec3};
use std::path::Path;

use crate::mesh::{MeshData, Vertex};

#[derive(Debug)]
pub enum LoadError {
    Gltf(gltf::Error),
    NoTriangles,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Gltf(e) => write!(f, "glTF: {e}"),
            LoadError::NoTriangles => write!(f, "the glTF file has no triangle meshes"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Load every triangle mesh of a glTF file into one mesh, in the file's units (metres from Blender).
pub fn load(path: &Path) -> Result<MeshData, LoadError> {
    let (doc, buffers, _images) = gltf::import(path).map_err(LoadError::Gltf)?;
    let mut out = MeshData::default();
    let scene = doc.default_scene().or_else(|| doc.scenes().next());
    let roots: Vec<gltf::Node> = match scene {
        Some(s) => s.nodes().collect(),
        None => doc.nodes().collect(),
    };
    for node in roots {
        add_node(&node, Mat4::IDENTITY, &buffers, &mut out);
    }
    if out.indices.is_empty() {
        return Err(LoadError::NoTriangles);
    }
    out.fix_winding();
    out.bake_line_normals();
    Ok(out)
}

fn add_node(node: &gltf::Node, parent: Mat4, buffers: &[gltf::buffer::Data], out: &mut MeshData) {
    let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = positions.collect();
            let factor = prim.material().pbr_metallic_roughness().base_color_factor();
            let colors: Vec<[f32; 3]> = match reader.read_colors(0) {
                Some(c) => c
                    .into_rgb_f32()
                    .map(|c| [c[0] * factor[0], c[1] * factor[1], c[2] * factor[2]])
                    .collect(),
                None => vec![[factor[0], factor[1], factor[2]]; positions.len()],
            };
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            let normals: Vec<[f32; 3]> = match reader.read_normals() {
                Some(n) => n.collect(),
                None => face_normals(&positions, &indices),
            };
            let mut part = MeshData {
                vertices: positions
                    .iter()
                    .zip(&normals)
                    .zip(&colors)
                    .map(|((p, n), c)| Vertex {
                        pos: *p,
                        normal: *n,
                        color: *c,
                        line_normal: *n,
                        uv: [0.0; 2],
                    })
                    .collect(),
                indices,
                texture: None,
            };
            part.indices.retain(|&i| (i as usize) < part.vertices.len());
            part.indices.truncate(part.indices.len() / 3 * 3);
            out.append(&part, world);
        }
    }
    for child in node.children() {
        add_node(&child, world, buffers, out);
    }
}

/// Smooth normals for a mesh that came without any: each vertex gets the area-weighted sum of its faces.
fn face_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut n = vec![Vec3::ZERO; positions.len()];
    for t in indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
        if a.max(b).max(c) >= positions.len() {
            continue;
        }
        let p = |i: usize| Vec3::from(positions[i]);
        let f = (p(b) - p(a)).cross(p(c) - p(a));
        n[a] += f;
        n[b] += f;
        n[c] += f;
    }
    n.into_iter()
        .map(|v| v.normalize_or(Vec3::Y).to_array())
        .collect()
}

/// One material's worth of a character, posed.
#[derive(Clone, Debug)]
pub struct CharacterPart {
    pub material: String,
    /// The Kalaa toon material for this part: stored with the glTF material (`extras.kalaa_toon`) by the
    /// character creator, or made from a VRM's MToon material.
    pub toon: Option<serde_json::Value>,
    /// Line-pass group: parts in the same group get no line between them.
    pub line_group: Option<u32>,
    pub mesh: MeshData,
}

/// The JSON chunk of a `.glb`/`.vrm`, or the whole file for a `.gltf`.
fn raw_json(path: &Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() >= 20 && &bytes[0..4] == b"glTF" {
        let len = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
        serde_json::from_slice(bytes.get(20..20 + len)?).ok()
    } else {
        serde_json::from_slice(&bytes).ok()
    }
}

/// What a VRM file says about its rig, expressions and materials.
#[derive(Default)]
struct Vrm {
    /// VRM 0.x models face -z; Kalaa (like VRM 1.0) faces +z, so they are turned around.
    legacy: bool,
    /// Humanoid bone name (VRM 1.0 spelling, e.g. `leftUpperArm`) to node index.
    bones: std::collections::BTreeMap<String, usize>,
    /// Expression name to (mesh index, morph target index, weight).
    expressions: std::collections::BTreeMap<String, Vec<(usize, usize, f32)>>,
    /// MToon materials converted to Kalaa materials, by glTF material index.
    materials: std::collections::BTreeMap<usize, serde_json::Value>,
    constraints: Vec<Constraint>,
}

#[derive(Clone, Copy)]
enum ConstraintKind {
    Roll,
    Aim,
    Rotation,
}

/// A VRMC_node_constraint: `dst` follows `src` (its twist about `axis`, its full rotation, or aims `axis`
/// at it), by `weight`.
struct Constraint {
    dst: usize,
    src: usize,
    kind: ConstraintKind,
    axis: Vec3,
    weight: f32,
}

fn parse_constraints(json: &serde_json::Value) -> Vec<Constraint> {
    let mut out = Vec::new();
    for (i, node) in json.get("nodes").and_then(|n| n.as_array()).into_iter().flatten().enumerate() {
        let Some(c) = node.pointer("/extensions/VRMC_node_constraint/constraint") else { continue };
        let axis = |name: Option<&str>| match name.unwrap_or("X") {
            "X" | "PositiveX" => Vec3::X,
            "NegativeX" => -Vec3::X,
            "Y" | "PositiveY" => Vec3::Y,
            "NegativeY" => -Vec3::Y,
            "Z" | "PositiveZ" => Vec3::Z,
            _ => -Vec3::Z,
        };
        for (key, kind, axis_key) in [
            ("roll", ConstraintKind::Roll, "rollAxis"),
            ("aim", ConstraintKind::Aim, "aimAxis"),
            ("rotation", ConstraintKind::Rotation, ""),
        ] {
            let Some(v) = c.get(key) else { continue };
            let Some(src) = v.get("source").and_then(|s| s.as_u64()) else { continue };
            out.push(Constraint {
                dst: i,
                src: src as usize,
                kind,
                axis: axis(v.get(axis_key).and_then(|a| a.as_str())),
                weight: v.get("weight").and_then(|w| w.as_f64()).unwrap_or(1.0) as f32,
            });
        }
    }
    out
}

fn linear_hex(c: &[f64]) -> String {
    let s = |x: f64| {
        let x = x.clamp(0.0, 1.0);
        let v = if x <= 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", s(c[0]), s(c[1]), s(c[2]))
}

fn vrm_info(json: &serde_json::Value) -> Option<Vrm> {
    use serde_json::{json, Value};
    let ext = json.get("extensions")?;
    let f = |v: Option<&Value>, d: f64| v.and_then(Value::as_f64).unwrap_or(d);
    let arr = |v: Option<&Value>, d: [f64; 3]| -> Vec<f64> {
        v.and_then(Value::as_array)
            .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect::<Vec<_>>())
            .filter(|a| a.len() >= 3)
            .unwrap_or(d.to_vec())
    };
    let mut vrm = Vrm { constraints: parse_constraints(json), ..Vrm::default() };
    let mats = json.get("materials").and_then(Value::as_array).cloned().unwrap_or_default();
    // Kalaa material from MToon-style dials. `shift` and `toony` follow MToon: the band sits where
    // N.L = -shift and is (1 - toony) wide on each side.
    let toon = |base: Vec<f64>, shade: Vec<f64>, shift: f64, toony: f64, line: f64, line_color: Vec<f64>,
                cutoff: f64, emissive: f64| {
        json!({
            "color": linear_hex(&base),
            "shade": linear_hex(&shade),
            "shade_threshold": (-shift).clamp(-1.0, 1.0),
            "softness": ((1.0 - toony) * 2.0).clamp(0.0, 1.0),
            "rim": 0.0,
            "line_width": line,
            "line_color": linear_hex(&line_color),
            "alpha_cutoff": cutoff,
            "emissive": emissive,
        })
    };
    if let Some(v1) = ext.get("VRMC_vrm") {
        if let Some(b) = v1.pointer("/humanoid/humanBones").and_then(Value::as_object) {
            for (name, bone) in b {
                if let Some(n) = bone.get("node").and_then(Value::as_u64) {
                    vrm.bones.insert(name.clone(), n as usize);
                }
            }
        }
        let meshes_of_node = |n: u64| json.pointer(&format!("/nodes/{n}/mesh")).and_then(Value::as_u64);
        for group in ["preset", "custom"] {
            let Some(list) = v1.pointer(&format!("/expressions/{group}")).and_then(Value::as_object) else { continue };
            for (name, e) in list {
                let binds = e.get("morphTargetBinds").and_then(Value::as_array).cloned().unwrap_or_default();
                let v = binds
                    .iter()
                    .filter_map(|b| {
                        let mesh = meshes_of_node(b.get("node")?.as_u64()?)?;
                        Some((mesh as usize, b.get("index")?.as_u64()? as usize, f(b.get("weight"), 1.0) as f32))
                    })
                    .collect();
                vrm.expressions.insert(name.clone(), v);
            }
        }
        for (i, m) in mats.iter().enumerate() {
            let Some(mt) = m.pointer("/extensions/VRMC_materials_mtoon") else { continue };
            let base = arr(m.pointer("/pbrMetallicRoughness/baseColorFactor"), [1.0; 3]);
            let shade = arr(mt.get("shadeColorFactor"), [0.0; 3]);
            let line = match mt.get("outlineWidthMode").and_then(Value::as_str) {
                Some("worldCoordinates") | Some("screenCoordinates") => {
                    // VRoid's usual 0.0008 m reads as about a 1.5 px line in a full-body shot.
                    (f(mt.get("outlineWidthFactor"), 0.0) / 0.0008 * 1.5).clamp(0.0, 4.0)
                }
                _ => 0.0,
            };
            let cutoff = match m.get("alphaMode").and_then(Value::as_str) {
                Some("MASK") => f(m.get("alphaCutoff"), 0.5),
                Some("BLEND") => 0.4,
                _ => 0.0,
            };
            let emissive = arr(m.get("emissiveFactor"), [0.0; 3]).iter().cloned().fold(0.0, f64::max);
            vrm.materials.insert(
                i,
                toon(
                    base,
                    shade,
                    f(mt.get("shadingShiftFactor"), 0.0),
                    f(mt.get("shadingToonyFactor"), 0.9),
                    line,
                    arr(mt.get("outlineColorFactor"), [0.0; 3]),
                    cutoff,
                    if emissive > 0.9 { 1.0 } else { 0.0 },
                ),
            );
        }
        return Some(vrm);
    }
    let v0 = ext.get("VRM")?;
    vrm.legacy = true;
    for b in v0.pointer("/humanoid/humanBones").and_then(Value::as_array).into_iter().flatten() {
        if let (Some(name), Some(n)) = (b.get("bone").and_then(Value::as_str), b.get("node").and_then(Value::as_u64)) {
            // VRM 0.x spells the thumb bones differently from 1.0.
            let name = match name {
                "leftThumbIntermediate" => "leftThumbProximal".to_string(),
                "rightThumbIntermediate" => "rightThumbProximal".to_string(),
                "leftThumbProximal" => "leftThumbMetacarpal".to_string(),
                "rightThumbProximal" => "rightThumbMetacarpal".to_string(),
                n => n.to_string(),
            };
            vrm.bones.insert(name, n as usize);
        }
    }
    for g in v0.pointer("/blendShapeMaster/blendShapeGroups").and_then(Value::as_array).into_iter().flatten() {
        let preset = g.get("presetName").and_then(Value::as_str).unwrap_or("unknown");
        let name = match preset {
            "a" => "aa",
            "i" => "ih",
            "u" => "ou",
            "e" => "ee",
            "o" => "oh",
            "joy" => "happy",
            "sorrow" => "sad",
            "fun" => "relaxed",
            "blink_l" => "blinkLeft",
            "blink_r" => "blinkRight",
            "lookup" => "lookUp",
            "lookdown" => "lookDown",
            "lookleft" => "lookLeft",
            "lookright" => "lookRight",
            "unknown" => g.get("name").and_then(Value::as_str).unwrap_or("unknown"),
            p => p,
        };
        let binds = g.get("binds").and_then(Value::as_array).cloned().unwrap_or_default();
        let v = binds
            .iter()
            .filter_map(|b| {
                Some((b.get("mesh")?.as_u64()? as usize, b.get("index")?.as_u64()? as usize, (f(b.get("weight"), 100.0) / 100.0) as f32))
            })
            .collect();
        vrm.expressions.insert(name.to_string(), v);
    }
    let props = v0.get("materialProperties").and_then(Value::as_array).cloned().unwrap_or_default();
    for (i, m) in mats.iter().enumerate() {
        let name = m.get("name").and_then(Value::as_str).unwrap_or("");
        let Some(p) = props.iter().find(|p| p.get("name").and_then(Value::as_str) == Some(name)) else { continue };
        if p.get("shader").and_then(Value::as_str) != Some("VRM/MToon") {
            continue;
        }
        let fp = |k: &str, d: f64| f(p.pointer(&format!("/floatProperties/{k}")), d);
        let base = arr(m.pointer("/pbrMetallicRoughness/baseColorFactor"), [1.0; 3]);
        let shade = arr(p.pointer("/vectorProperties/_ShadeColor"), [0.8; 3]);
        // VRM 0.x stores MToon colours in sRGB.
        let shade: Vec<f64> = shade.iter().map(|&c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }).collect();
        let line = if fp("_OutlineWidthMode", 0.0) > 0.5 { (fp("_OutlineWidth", 0.0) / 0.08 * 1.5).clamp(0.0, 4.0) } else { 0.0 };
        let cutoff = match m.get("alphaMode").and_then(Value::as_str) {
            Some("MASK") => f(m.get("alphaCutoff"), 0.5),
            Some("BLEND") => 0.4,
            _ => 0.0,
        };
        // 0.x shift/toony are already in MToon's -1..1 terms.
        vrm.materials.insert(i, toon(base, shade, fp("_ShadeShift", 0.0), fp("_ShadeToony", 0.9), line, vec![0.1, 0.07, 0.08], cutoff, 0.0));
    }
    Some(vrm)
}

fn to_texture(img: &gltf::image::Data) -> Option<crate::mesh::TextureData> {
    use gltf::image::Format;
    let px = &img.pixels;
    let n = (img.width * img.height) as usize;
    let rgba: Vec<u8> = match img.format {
        Format::R8G8B8A8 => px.clone(),
        Format::R8G8B8 => px.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        Format::R8 => px.iter().flat_map(|&c| [c, c, c, 255]).collect(),
        Format::R8G8 => px.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        Format::R16G16B16A16 => px.chunks_exact(2).map(|c| c[1]).collect(),
        Format::R16G16B16 => px.chunks_exact(6).flat_map(|c| [c[1], c[3], c[5], 255]).collect(),
        _ => return None,
    };
    (rgba.len() == n * 4).then_some(crate::mesh::TextureData { width: img.width, height: img.height, rgba })
}

/// Where a joint of a character sits in its rest pose (a humanoid bone name for a VRM, else a node name).
pub fn rest_joint(path: &Path, name: &str) -> Option<Vec3> {
    let parts = load_character_full(path, &Default::default(), &Default::default(), Some(name)).ok()?;
    parts.1
}

/// Load a rigged character and pose it: a VRM from VRoid Studio (1.0 or 0.x), a file from the Kalaa
/// character creator, or any skinned glTF. Morph weights are set by name (VRM expression names, or glTF
/// target names) and the pose maps joints (VRM humanoid bone names, or node names) to a rotation in
/// Euler degrees (y, x, z order) about the model's own axes at that joint. The model is skinned on the
/// CPU and split by material, with textures.
pub fn load_character(
    path: &Path,
    pose: &std::collections::BTreeMap<String, Vec3>,
    morphs: &std::collections::BTreeMap<String, f32>,
) -> Result<Vec<CharacterPart>, LoadError> {
    load_character_full(path, pose, morphs, None).map(|r| r.0)
}

type Loaded = (Vec<CharacterPart>, Option<Vec3>);

fn load_character_full(
    path: &Path,
    pose: &std::collections::BTreeMap<String, Vec3>,
    morphs: &std::collections::BTreeMap<String, f32>,
    find_joint: Option<&str>,
) -> Result<Loaded, LoadError> {
    use glam::{EulerRot, Quat};
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Arc;
    let (doc, buffers, images) = gltf::import(path).map_err(LoadError::Gltf)?;
    let vrm = raw_json(path).as_ref().and_then(vrm_info).unwrap_or_default();
    let flip = if vrm.legacy { Quat::from_rotation_y(std::f32::consts::PI) } else { Quat::IDENTITY };
    let nodes: Vec<gltf::Node> = doc.nodes().collect();
    let mut parent = vec![None; nodes.len()];
    for n in &nodes {
        for c in n.children() {
            parent[c.index()] = Some(n.index());
        }
    }
    // Extra rotation per node, from the pose.
    let mut extra: HashMap<usize, Quat> = HashMap::new();
    for (name, e) in pose {
        let node = vrm.bones.get(name).copied().or_else(|| nodes.iter().position(|n| n.name() == Some(name.as_str())));
        if let Some(i) = node {
            let q = Quat::from_euler(EulerRot::YXZ, e.y.to_radians(), e.x.to_radians(), e.z.to_radians());
            extra.insert(i, flip.inverse() * q * flip);
        }
    }
    let local_rest = |i: usize| {
        let (t, r, s) = nodes[i].transform().decomposed();
        (Vec3::from(t), Quat::from_array(r), Vec3::from(s))
    };
    // Rest-pose world rotations, so a pose rotation turns about the model's axes whatever the bone's own
    // axes are (VRM's "normalized" humanoid convention).
    let mut order: Vec<usize> = (0..nodes.len()).filter(|&i| parent[i].is_none()).collect();
    let mut k = 0;
    while k < order.len() {
        order.extend(nodes[order[k]].children().map(|c| c.index()));
        k += 1;
    }
    let mut rest_rot = vec![Quat::IDENTITY; nodes.len()];
    for &i in &order {
        let p = parent[i].map(|p| rest_rot[p]).unwrap_or(Quat::IDENTITY);
        rest_rot[i] = p * local_rest(i).1;
    }
    let mut local_rot: Vec<Quat> = (0..nodes.len())
        .map(|i| {
            let r = local_rest(i).1;
            match extra.get(&i) {
                Some(q) => {
                    let pw = parent[i].map(|p| rest_rot[p]).unwrap_or(Quat::IDENTITY);
                    (pw.inverse() * *q * pw) * r
                }
                None => r,
            }
        })
        .collect();
    let compute_world = |local_rot: &[Quat]| {
        let mut world = vec![Mat4::IDENTITY; nodes.len()];
        for &i in &order {
            let (t, _, s) = local_rest(i);
            let m = Mat4::from_scale_rotation_translation(s, local_rot[i], t);
            world[i] = match parent[i] {
                Some(p) => world[p] * m,
                None => Mat4::from_quat(flip) * m,
            };
        }
        world
    };
    let mut world = compute_world(&local_rot);
    // Node constraints (VRMC_node_constraint): twist and helper bones that follow the posed skeleton.
    if !vrm.constraints.is_empty() {
        let before = local_rot.clone();
        for c in &vrm.constraints {
            if c.dst >= nodes.len() || c.src >= nodes.len() {
                continue;
            }
            let dst_rest = local_rest(c.dst).1;
            let src_rest = local_rest(c.src).1;
            let q = match c.kind {
                ConstraintKind::Rotation => src_rest.inverse() * before[c.src],
                ConstraintKind::Roll => {
                    let in_parent = before[c.src] * src_rest.inverse();
                    let in_dst = dst_rest.inverse() * in_parent * dst_rest;
                    let to = in_dst * c.axis;
                    Quat::from_rotation_arc(c.axis, to.normalize_or(c.axis)).inverse() * in_dst
                }
                ConstraintKind::Aim => {
                    let pw = parent[c.dst].map(|p| world[p]).unwrap_or(Mat4::from_quat(flip));
                    let dst_pos = world[c.dst].w_axis.truncate();
                    let src_pos = world[c.src].w_axis.truncate();
                    let to = pw.inverse().transform_vector3(src_pos - dst_pos).normalize_or_zero();
                    let from = (dst_rest * c.axis).normalize_or_zero();
                    if to == Vec3::ZERO || from == Vec3::ZERO {
                        continue;
                    }
                    // Expressed in the node's own frame, so it composes after the rest rotation.
                    dst_rest.inverse() * Quat::from_rotation_arc(from, to) * dst_rest
                }
            };
            local_rot[c.dst] = dst_rest * Quat::IDENTITY.slerp(q.normalize(), c.weight.clamp(0.0, 1.0));
        }
        world = compute_world(&local_rot);
    }
    let joint_pos = find_joint.and_then(|name| {
        let i = vrm.bones.get(name).copied().or_else(|| nodes.iter().position(|n| n.name() == Some(name)))?;
        Some(world[i].w_axis.truncate())
    });
    let extras = |e: &gltf::json::Extras| -> Option<serde_json::Value> {
        e.as_ref().and_then(|r| serde_json::from_str(r.get()).ok())
    };
    let groups: BTreeMap<String, u32> = doc
        .default_scene()
        .and_then(|s| extras(s.extras()))
        .and_then(|v| v.get("kalaa_line_groups").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    // Morph weights per (mesh, target).
    let mut weights: HashMap<(usize, usize), f32> = HashMap::new();
    for (name, &w) in morphs {
        if let Some(binds) = vrm.expressions.get(name) {
            for &(m, t, bw) in binds {
                *weights.entry((m, t)).or_insert(0.0) += w * bw;
            }
        }
    }
    let mut textures: HashMap<usize, Option<Arc<crate::mesh::TextureData>>> = HashMap::new();
    let mut parts: Vec<(Option<usize>, CharacterPart)> = Vec::new();
    for node in &nodes {
        let Some(mesh) = node.mesh() else { continue };
        let names: Vec<String> = extras(mesh.extras())
            .and_then(|v| v.get("targetNames").cloned())
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let skin_mats: Option<Vec<Mat4>> = node.skin().map(|skin| {
            let reader = skin.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let ibm: Vec<Mat4> = reader
                .read_inverse_bind_matrices()
                .map(|r| r.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                .unwrap_or_else(|| vec![Mat4::IDENTITY; skin.joints().count()]);
            skin.joints()
                .zip(ibm)
                .map(|(j, b)| world.get(j.index()).copied().unwrap_or(Mat4::IDENTITY) * b)
                .collect()
        });
        let node_world = world[node.index()];
        let is_face = mesh.name().is_some_and(|n| n.to_ascii_lowercase().contains("face"));
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(positions) = reader.read_positions() else { continue };
            let mut pos: Vec<Vec3> = positions.map(Vec3::from).collect();
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().filter(|&i| (i as usize) < pos.len()).collect(),
                None => (0..pos.len() as u32).collect(),
            };
            let mut nrm: Vec<Vec3> = match reader.read_normals() {
                Some(n) => n.map(Vec3::from).collect(),
                None => {
                    let flat: Vec<[f32; 3]> = pos.iter().map(|p| p.to_array()).collect();
                    face_normals(&flat, &indices).into_iter().map(Vec3::from).collect()
                }
            };
            nrm.resize(pos.len(), Vec3::Y);
            for (ti, (tp, tn, _)) in reader.read_morph_targets().enumerate() {
                let by_name = names.get(ti).and_then(|n| morphs.get(n)).copied().unwrap_or(0.0);
                let w = by_name + weights.get(&(mesh.index(), ti)).copied().unwrap_or(0.0);
                if w == 0.0 {
                    continue;
                }
                if let Some(tp) = tp {
                    for (p, d) in pos.iter_mut().zip(tp) {
                        *p += Vec3::from(d) * w;
                    }
                }
                if let Some(tn) = tn {
                    for (n, d) in nrm.iter_mut().zip(tn) {
                        *n += Vec3::from(d) * w;
                    }
                }
            }
            match (&skin_mats, reader.read_joints(0), reader.read_weights(0)) {
                (Some(mats), Some(js), Some(ws)) => {
                    for (((p, n), j), w) in pos.iter_mut().zip(nrm.iter_mut()).zip(js.into_u16()).zip(ws.into_f32()) {
                        let mut m = Mat4::ZERO;
                        for k in 0..4 {
                            if let Some(sm) = mats.get(j[k] as usize) {
                                m += *sm * w[k];
                            }
                        }
                        *p = m.transform_point3(*p);
                        *n = m.transform_vector3(*n).normalize_or(Vec3::Y);
                    }
                }
                _ => {
                    let nm = node_world.inverse().transpose();
                    for (p, n) in pos.iter_mut().zip(nrm.iter_mut()) {
                        *p = node_world.transform_point3(*p);
                        *n = nm.transform_vector3(*n).normalize_or(Vec3::Y);
                    }
                }
            }
            let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
                Some(t) => t.into_f32().collect(),
                None => vec![[0.0; 2]; pos.len()],
            };
            let mat = prim.material();
            let mat_index = mat.index();
            let name = mat.name().unwrap_or("default").to_string();
            let mut toon = mat_index
                .and_then(|i| vrm.materials.get(&i).cloned())
                .or_else(|| extras(mat.extras()).and_then(|v| v.get("kalaa_toon").cloned()));
            if is_face && !vrm.bones.is_empty() {
                // Hand-drawn faces keep clean shading: no cast shadows from the nose and fringe.
                if let Some(t) = toon.as_mut() {
                    t["receive_shadows"] = serde_json::json!(false);
                }
            }
            let texture = mat.pbr_metallic_roughness().base_color_texture().and_then(|info| {
                let img = info.texture().source().index();
                textures
                    .entry(img)
                    .or_insert_with(|| images.get(img).and_then(to_texture).map(Arc::new))
                    .clone()
            });
            let mut part = MeshData {
                vertices: pos
                    .iter()
                    .zip(&nrm)
                    .enumerate()
                    .map(|(k, (p, n))| Vertex {
                        pos: p.to_array(),
                        normal: n.to_array(),
                        color: [1.0; 3],
                        line_normal: n.to_array(),
                        uv: uvs.get(k).copied().unwrap_or([0.0; 2]),
                    })
                    .collect(),
                indices,
                texture,
            };
            part.indices.truncate(part.indices.len() / 3 * 3);
            match parts.iter_mut().find(|(i, q)| *i == mat_index && q.material == name) {
                Some((_, q)) => q.mesh.append(&part, Mat4::IDENTITY),
                None => {
                    // VRM: one line group per material, except a face, whose layers (eyes, brows, lashes)
                    // are painted onto it and should not be outlined against it.
                    let line_group = groups.get(&name).copied().or_else(|| {
                        (!vrm.bones.is_empty()).then(|| if is_face { 1 } else { 2 + mat_index.unwrap_or(0) as u32 })
                    });
                    parts.push((mat_index, CharacterPart { line_group, material: name, toon, mesh: part }));
                }
            }
        }
    }
    let mut parts: Vec<CharacterPart> = parts.into_iter().map(|(_, p)| p).collect();
    for p in &mut parts {
        p.mesh.bake_line_normals();
    }
    if parts.is_empty() {
        return Err(LoadError::NoTriangles);
    }
    Ok((parts, joint_pos))
}
