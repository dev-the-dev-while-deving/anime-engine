//! A rigged character kept in memory for posing many frames: the parsed glTF/VRM (skeleton, skins, morph
//! targets, textures, toon materials) plus VRM spring bones, the chains that make hair, skirts, sleeves and
//! coat tails swing and trail behind the body.
//!
//! [`Character::pose`] turns a pose (joint rotations by name) into world matrices for every node, running the
//! spring bones when given a [`SpringState`] that carries their motion from frame to frame.
//! [`Character::parts`] skins the meshes on the CPU for those matrices, split by material.

use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use crate::gltf_load::{face_normals, raw_json, to_texture, CharacterPart, ConstraintKind, LoadError, Vrm};
use crate::mesh::{MeshData, TextureData, Vertex};

struct Node {
    name: Option<String>,
    parent: Option<usize>,
    t: Vec3,
    r: Quat,
    s: Vec3,
}

struct Prim {
    node: usize,
    mesh: usize,
    skin: Option<usize>,
    is_face: bool,
    pos: Vec<Vec3>,
    nrm: Vec<Vec3>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    /// Morph target deltas (positions, normals) by target index.
    targets: Vec<(Option<Vec<Vec3>>, Option<Vec<Vec3>>)>,
    target_names: Vec<String>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    mat_index: Option<usize>,
    mat_name: String,
    toon: Option<serde_json::Value>,
    texture: Option<Arc<TextureData>>,
}

struct Skin {
    joints: Vec<usize>,
    inverse_bind: Vec<Mat4>,
}

#[derive(Clone, Copy)]
enum Shape {
    Sphere { offset: Vec3, radius: f32 },
    Capsule { offset: Vec3, tail: Vec3, radius: f32 },
}

struct Collider {
    node: usize,
    shape: Shape,
}

/// One simulated bone: `node` swings so that its child (or a virtual tail) trails behind.
struct SpringJoint {
    node: usize,
    /// The tail in the node's own space (the child's rest offset).
    tail_local: Vec3,
    stiffness: f32,
    drag: f32,
    gravity_dir: Vec3,
    gravity_power: f32,
    hit_radius: f32,
    colliders: Vec<usize>,
}

/// A character's file, parsed once.
pub struct Character {
    nodes: Vec<Node>,
    /// Nodes parents first.
    order: Vec<usize>,
    flip: Quat,
    rest_rot: Vec<Quat>,
    vrm: Vrm,
    skins: Vec<Skin>,
    prims: Vec<Prim>,
    groups: BTreeMap<String, u32>,
    springs: Vec<Vec<SpringJoint>>,
    colliders: Vec<Collider>,
}

/// Node world matrices of one pose, in the character's own space (Kalaa axes: y up, facing +z).
pub struct Posed {
    pub world: Vec<Mat4>,
}

/// What moves a character's spring bones between two frames.
#[derive(Clone, Copy, Debug)]
pub struct SpringStep {
    /// Where the character stands in the world this frame (its object matrix).
    pub model: Mat4,
    /// Seconds since the last frame.
    pub dt: f32,
    /// Wind, metres per second squared (a gentle breeze is about 1, a mountain gale 4).
    pub wind: Vec3,
    /// Scene time in seconds (gusts vary with it).
    pub time: f32,
}

/// The motion of a character's spring bones, carried from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct SpringState {
    /// Per chain, per joint: (previous tail, current tail) in world space.
    tails: Vec<Vec<(Vec3, Vec3)>>,
    model: Option<Mat4>,
}

fn v3(v: Option<&serde_json::Value>) -> Option<Vec3> {
    let a = v?.as_array()?;
    Some(Vec3::new(a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32))
}

fn xyz(v: Option<&serde_json::Value>) -> Option<Vec3> {
    let v = v?;
    let f = |k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
    Some(Vec3::new(f("x"), f("y"), f("z")))
}

impl Character {
    pub fn load(path: &Path) -> Result<Self, LoadError> {
        let (doc, buffers, images) = gltf::import(path).map_err(LoadError::Gltf)?;
        let json = raw_json(path);
        let vrm = json.as_ref().and_then(crate::gltf_load::vrm_info).unwrap_or_default();
        let flip = if vrm.legacy { Quat::from_rotation_y(std::f32::consts::PI) } else { Quat::IDENTITY };
        let gnodes: Vec<gltf::Node> = doc.nodes().collect();
        let mut nodes: Vec<Node> = gnodes
            .iter()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                Node { name: n.name().map(str::to_string), parent: None, t: t.into(), r: Quat::from_array(r), s: s.into() }
            })
            .collect();
        for n in &gnodes {
            for c in n.children() {
                nodes[c.index()].parent = Some(n.index());
            }
        }
        let mut order: Vec<usize> = (0..nodes.len()).filter(|&i| nodes[i].parent.is_none()).collect();
        let mut k = 0;
        while k < order.len() {
            order.extend(gnodes[order[k]].children().map(|c| c.index()));
            k += 1;
        }
        let mut rest_rot = vec![Quat::IDENTITY; nodes.len()];
        for &i in &order {
            let p = nodes[i].parent.map(|p| rest_rot[p]).unwrap_or(Quat::IDENTITY);
            rest_rot[i] = p * nodes[i].r;
        }
        let skins = doc
            .skins()
            .map(|skin| {
                let reader = skin.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let n = skin.joints().count();
                Skin {
                    joints: skin.joints().map(|j| j.index()).collect(),
                    inverse_bind: reader
                        .read_inverse_bind_matrices()
                        .map(|r| r.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                        .unwrap_or_else(|| vec![Mat4::IDENTITY; n]),
                }
            })
            .collect();
        let extras = |e: &gltf::json::Extras| -> Option<serde_json::Value> {
            e.as_ref().and_then(|r| serde_json::from_str(r.get()).ok())
        };
        let groups: BTreeMap<String, u32> = doc
            .default_scene()
            .and_then(|s| extras(s.extras()))
            .and_then(|v| v.get("kalaa_line_groups").cloned())
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let mut textures: HashMap<usize, Option<Arc<TextureData>>> = HashMap::new();
        let mut prims = Vec::new();
        for node in &gnodes {
            let Some(mesh) = node.mesh() else { continue };
            let target_names: Vec<String> = extras(mesh.extras())
                .and_then(|v| v.get("targetNames").cloned())
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            let is_face = mesh.name().is_some_and(|n| n.to_ascii_lowercase().contains("face"));
            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let Some(positions) = reader.read_positions() else { continue };
                let pos: Vec<Vec3> = positions.map(Vec3::from).collect();
                let mut indices: Vec<u32> = match reader.read_indices() {
                    Some(i) => i.into_u32().filter(|&i| (i as usize) < pos.len()).collect(),
                    None => (0..pos.len() as u32).collect(),
                };
                indices.truncate(indices.len() / 3 * 3);
                let mut nrm: Vec<Vec3> = match reader.read_normals() {
                    Some(n) => n.map(Vec3::from).collect(),
                    None => {
                        let flat: Vec<[f32; 3]> = pos.iter().map(|p| p.to_array()).collect();
                        face_normals(&flat, &indices).into_iter().map(Vec3::from).collect()
                    }
                };
                nrm.resize(pos.len(), Vec3::Y);
                let targets = reader
                    .read_morph_targets()
                    .map(|(tp, tn, _)| (tp.map(|i| i.map(Vec3::from).collect()), tn.map(|i| i.map(Vec3::from).collect())))
                    .collect();
                let (joints, weights) = match (reader.read_joints(0), reader.read_weights(0)) {
                    (Some(j), Some(w)) => (j.into_u16().collect(), w.into_f32().collect()),
                    _ => (Vec::new(), Vec::new()),
                };
                let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
                    Some(t) => t.into_f32().collect(),
                    None => vec![[0.0; 2]; pos.len()],
                };
                let mat = prim.material();
                let mat_index = mat.index();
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
                    textures.entry(img).or_insert_with(|| images.get(img).and_then(to_texture).map(Arc::new)).clone()
                });
                prims.push(Prim {
                    node: node.index(),
                    mesh: mesh.index(),
                    skin: node.skin().map(|s| s.index()),
                    is_face,
                    pos,
                    nrm,
                    joints,
                    weights,
                    targets,
                    target_names: target_names.clone(),
                    uvs,
                    indices,
                    mat_index,
                    mat_name: mat.name().unwrap_or("default").to_string(),
                    toon,
                    texture,
                });
            }
        }
        if prims.is_empty() {
            return Err(LoadError::NoTriangles);
        }
        let mut c = Character { nodes, order, flip, rest_rot, vrm, skins, prims, groups, springs: Vec::new(), colliders: Vec::new() };
        if let Some(j) = &json {
            c.read_springs(j);
        }
        Ok(c)
    }

    /// Spring bones and their colliders: VRMC_springBone (VRM 1.0) or secondaryAnimation (VRM 0.x).
    fn read_springs(&mut self, json: &serde_json::Value) {
        use serde_json::Value;
        let n = self.nodes.len();
        let children = |i: usize| -> Vec<usize> { (0..n).filter(|&c| self.nodes[c].parent == Some(i)).collect() };
        let f = |v: Option<&Value>, d: f32| v.and_then(Value::as_f64).map(|x| x as f32).unwrap_or(d);
        if let Some(sb) = json.pointer("/extensions/VRMC_springBone") {
            for c in sb.get("colliders").and_then(Value::as_array).into_iter().flatten() {
                let node = c.get("node").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
                let shape = if let Some(s) = c.pointer("/shape/sphere") {
                    Shape::Sphere { offset: v3(s.get("offset")).unwrap_or(Vec3::ZERO), radius: f(s.get("radius"), 0.0) }
                } else if let Some(s) = c.pointer("/shape/capsule") {
                    Shape::Capsule {
                        offset: v3(s.get("offset")).unwrap_or(Vec3::ZERO),
                        tail: v3(s.get("tail")).unwrap_or(Vec3::ZERO),
                        radius: f(s.get("radius"), 0.0),
                    }
                } else {
                    continue;
                };
                self.colliders.push(Collider { node, shape });
            }
            let groups: Vec<Vec<usize>> = sb
                .get("colliderGroups")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|g| {
                    g.get("colliders").and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_u64()).map(|x| x as usize).collect()
                })
                .collect();
            for s in sb.get("springs").and_then(Value::as_array).into_iter().flatten() {
                let joints: Vec<&Value> = s.get("joints").and_then(Value::as_array).into_iter().flatten().collect();
                let colliders: Vec<usize> = s
                    .get("colliderGroups")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|g| groups.get(g.as_u64()? as usize))
                    .flatten()
                    .copied()
                    .collect();
                let mut chain = Vec::new();
                for w in joints.windows(2) {
                    let (Some(a), Some(b)) = (w[0].get("node").and_then(Value::as_u64), w[1].get("node").and_then(Value::as_u64)) else {
                        continue;
                    };
                    let (a, b) = (a as usize, b as usize);
                    if a >= n || b >= n || self.nodes[b].parent != Some(a) {
                        continue;
                    }
                    let j = w[0];
                    chain.push(SpringJoint {
                        node: a,
                        tail_local: self.nodes[b].t,
                        stiffness: f(j.get("stiffness"), 1.0),
                        drag: f(j.get("dragForce"), 0.5).clamp(0.0, 1.0),
                        gravity_dir: v3(j.get("gravityDir")).unwrap_or(-Vec3::Y).normalize_or(-Vec3::Y),
                        gravity_power: f(j.get("gravityPower"), 0.0),
                        hit_radius: f(j.get("hitRadius"), 0.0),
                        colliders: colliders.clone(),
                    });
                }
                if !chain.is_empty() {
                    self.springs.push(chain);
                }
            }
        } else if let Some(sa) = json.pointer("/extensions/VRM/secondaryAnimation") {
            let mut group_ranges = Vec::new();
            for g in sa.get("colliderGroups").and_then(Value::as_array).into_iter().flatten() {
                let node = g.get("node").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
                let start = self.colliders.len();
                for c in g.get("colliders").and_then(Value::as_array).into_iter().flatten() {
                    // 0.x offsets are in Unity's left-handed space: x is mirrored.
                    let o = xyz(c.get("offset")).unwrap_or(Vec3::ZERO) * Vec3::new(-1.0, 1.0, 1.0);
                    self.colliders.push(Collider { node, shape: Shape::Sphere { offset: o, radius: f(c.get("radius"), 0.0) } });
                }
                group_ranges.push(start..self.colliders.len());
            }
            for g in sa.get("boneGroups").and_then(Value::as_array).into_iter().flatten() {
                let colliders: Vec<usize> = g
                    .get("colliderGroups")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|x| group_ranges.get(x.as_u64()? as usize).cloned())
                    .flatten()
                    .collect();
                let gd = xyz(g.get("gravityDir")).unwrap_or(-Vec3::Y) * Vec3::new(-1.0, 1.0, 1.0);
                let proto = |node: usize, tail_local: Vec3| SpringJoint {
                    node,
                    tail_local,
                    stiffness: f(g.get("stiffiness"), 1.0),
                    drag: f(g.get("dragForce"), 0.4).clamp(0.0, 1.0),
                    gravity_dir: gd.normalize_or(-Vec3::Y),
                    gravity_power: f(g.get("gravityPower"), 0.0),
                    hit_radius: f(g.get("hitRadius"), 0.02),
                    colliders: colliders.clone(),
                };
                for root in g.get("bones").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) {
                    // Every node under the root swings towards its first child; a leaf gets a 7 cm tail
                    // continuing its parent's direction.
                    let mut chain = Vec::new();
                    let mut stack = vec![root as usize];
                    while let Some(i) = stack.pop() {
                        if i >= n {
                            continue;
                        }
                        let kids = children(i);
                        let tail = match kids.first() {
                            Some(&c) => self.nodes[c].t,
                            None => self.nodes[i].t.normalize_or(Vec3::NEG_Y) * 0.07,
                        };
                        chain.push(proto(i, tail));
                        stack.extend(kids.into_iter().rev());
                    }
                    if !chain.is_empty() {
                        self.springs.push(chain);
                    }
                }
            }
        }
        self.springs.retain(|c| c.iter().all(|j| j.tail_local.length() > 1e-5));
    }

    /// Whether the file carries toon materials (VRM MToon or the character creator's), so it draws as a
    /// character, one part per material, rather than as a plain model.
    pub fn has_toon(&self) -> bool {
        self.prims.iter().any(|p| p.toon.is_some())
    }

    /// How many spring chains the character has.
    pub fn spring_count(&self) -> usize {
        self.springs.len()
    }

    fn node_index(&self, name: &str) -> Option<usize> {
        self.vrm.bones.get(name).copied().or_else(|| self.nodes.iter().position(|n| n.name.as_deref() == Some(name)))
    }

    fn compute_world(&self, local_rot: &[Quat]) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; self.nodes.len()];
        for &i in &self.order {
            let n = &self.nodes[i];
            let m = Mat4::from_scale_rotation_translation(n.s, local_rot[i], n.t);
            world[i] = match n.parent {
                Some(p) => world[p] * m,
                None => Mat4::from_quat(self.flip) * m,
            };
        }
        world
    }

    /// Pose the skeleton: `pose` maps joints (VRM humanoid bone names, or node names) to a rotation in Euler
    /// degrees (y, x, z order) about the model's own axes at that joint. With `springs`, spring bones are
    /// stepped forward from their last state.
    pub fn pose(&self, pose: &BTreeMap<String, Vec3>, springs: Option<(&mut SpringState, SpringStep)>) -> Posed {
        let nodes = &self.nodes;
        let mut local_rot: Vec<Quat> = nodes.iter().map(|n| n.r).collect();
        for (name, e) in pose {
            if let Some(i) = self.node_index(name) {
                let q = Quat::from_euler(EulerRot::YXZ, e.y.to_radians(), e.x.to_radians(), e.z.to_radians());
                let q = self.flip.inverse() * q * self.flip;
                let pw = nodes[i].parent.map(|p| self.rest_rot[p]).unwrap_or(Quat::IDENTITY);
                local_rot[i] = (pw.inverse() * q * pw) * nodes[i].r;
            }
        }
        let mut world = self.compute_world(&local_rot);
        // Node constraints (VRMC_node_constraint): twist and helper bones that follow the posed skeleton.
        if !self.vrm.constraints.is_empty() {
            let before = local_rot.clone();
            for c in &self.vrm.constraints {
                if c.dst >= nodes.len() || c.src >= nodes.len() {
                    continue;
                }
                let dst_rest = nodes[c.dst].r;
                let src_rest = nodes[c.src].r;
                let q = match c.kind {
                    ConstraintKind::Rotation => src_rest.inverse() * before[c.src],
                    ConstraintKind::Roll => {
                        let in_parent = before[c.src] * src_rest.inverse();
                        let in_dst = dst_rest.inverse() * in_parent * dst_rest;
                        let to = in_dst * c.axis;
                        Quat::from_rotation_arc(c.axis, to.normalize_or(c.axis)).inverse() * in_dst
                    }
                    ConstraintKind::Aim => {
                        let pw = nodes[c.dst].parent.map(|p| world[p]).unwrap_or(Mat4::from_quat(self.flip));
                        let dst_pos = world[c.dst].w_axis.truncate();
                        let src_pos = world[c.src].w_axis.truncate();
                        let to = pw.inverse().transform_vector3(src_pos - dst_pos).normalize_or_zero();
                        let from = (dst_rest * c.axis).normalize_or_zero();
                        if to == Vec3::ZERO || from == Vec3::ZERO {
                            continue;
                        }
                        dst_rest.inverse() * Quat::from_rotation_arc(from, to) * dst_rest
                    }
                };
                local_rot[c.dst] = dst_rest * Quat::IDENTITY.slerp(q.normalize(), c.weight.clamp(0.0, 1.0));
            }
            world = self.compute_world(&local_rot);
        }
        if let Some((state, step)) = springs {
            if !self.springs.is_empty() {
                self.run_springs(&mut local_rot, &mut world, state, step);
                world = self.compute_world(&local_rot);
            }
        }
        Posed { world }
    }

    fn run_springs(&self, local_rot: &mut [Quat], world: &mut [Mat4], state: &mut SpringState, step: SpringStep) {
        let fresh = state.tails.len() != self.springs.len();
        let prev_model = if fresh { step.model } else { state.model.unwrap_or(step.model) };
        if fresh {
            state.tails = self
                .springs
                .iter()
                .map(|chain| {
                    chain
                        .iter()
                        .map(|j| {
                            let t = (step.model * world[j.node]).transform_point3(j.tail_local);
                            (t, t)
                        })
                        .collect()
                })
                .collect();
        }
        // Steps of about 1/60 s, the rate VRM spring settings are tuned for. A fresh state first settles
        // under gravity and wind for a second, so the first frame does not start mid-swing.
        let (substeps, dt) = if fresh {
            (60, 1.0 / 60.0)
        } else {
            let n = (step.dt * 60.0).ceil().clamp(1.0, 8.0) as usize;
            (n, step.dt / n as f32)
        };
        let (s0, r0, t0) = prev_model.to_scale_rotation_translation();
        let (s1, r1, t1) = step.model.to_scale_rotation_translation();
        let base_local: Vec<Quat> = local_rot.to_vec();
        for k in 0..substeps {
            let u = if fresh { 1.0 } else { (k + 1) as f32 / substeps as f32 };
            let model = Mat4::from_scale_rotation_translation(s0.lerp(s1, u), r0.slerp(r1, u), t0.lerp(t1, u));
            let time = step.time - step.dt * (1.0 - u);
            for (ci, chain) in self.springs.iter().enumerate() {
                for (ji, j) in chain.iter().enumerate() {
                    let node = &self.nodes[j.node];
                    let parent_world = node.parent.map(|p| model * world[p]).unwrap_or(model * Mat4::from_quat(self.flip));
                    // The bone as the animation poses it: where the spring pulls back to.
                    let posed = parent_world * Mat4::from_scale_rotation_translation(node.s, base_local[j.node], node.t);
                    let head = posed.w_axis.truncate();
                    let rest_tail_dir = posed.transform_vector3(j.tail_local);
                    let len = rest_tail_dir.length();
                    if len < 1e-6 {
                        continue;
                    }
                    let rest_dir = rest_tail_dir / len;
                    let (prev, cur) = state.tails[ci][ji];
                    let gust = 0.65 + 0.35 * (time * 1.7 + ci as f32 * 0.9).sin() * (time * 0.63 + ji as f32).cos();
                    let external = j.gravity_dir * j.gravity_power + step.wind * gust * 0.02;
                    let mut next = cur + (cur - prev) * (1.0 - j.drag) + rest_dir * j.stiffness * dt + external * dt;
                    next = head + (next - head).normalize_or(rest_dir) * len;
                    for &c in &j.colliders {
                        let Some(col) = self.colliders.get(c) else { continue };
                        if col.node >= world.len() {
                            continue;
                        }
                        let cm = model * world[col.node];
                        let (centre, radius) = match col.shape {
                            Shape::Sphere { offset, radius } => (cm.transform_point3(offset), radius),
                            Shape::Capsule { offset, tail, radius } => {
                                let a = cm.transform_point3(offset);
                                let b = cm.transform_point3(tail);
                                let ab = b - a;
                                let t = ((next - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                                (a + ab * t, radius)
                            }
                        };
                        let r = radius * cm.x_axis.truncate().length() + j.hit_radius;
                        let d = next - centre;
                        if d.length() < r {
                            next = centre + d.normalize_or(Vec3::Y) * r;
                            next = head + (next - head).normalize_or(rest_dir) * len;
                        }
                    }
                    state.tails[ci][ji] = if fresh { (next, next) } else { (cur, next) };
                    // Turn the bone so its tail points at the simulated tail.
                    let to = (next - head).normalize_or(rest_dir);
                    let q = Quat::from_rotation_arc(rest_dir, to);
                    let (_, pr, _) = parent_world.to_scale_rotation_translation();
                    local_rot[j.node] = ((pr.inverse() * q * pr) * base_local[j.node]).normalize();
                    let m = Mat4::from_scale_rotation_translation(node.s, local_rot[j.node], node.t);
                    world[j.node] = match node.parent {
                        Some(p) => world[p] * m,
                        None => Mat4::from_quat(self.flip) * m,
                    };
                }
            }
            if fresh && k + 1 < substeps {
                // Settling: keep the gravity sag but drop the motion.
                for chain in &mut state.tails {
                    for t in chain.iter_mut() {
                        t.0 = t.1;
                    }
                }
            }
        }
        state.model = Some(step.model);
    }

    /// A joint's frame in the character's own space, for attaching props (a sword in a hand): at the joint,
    /// with the model's axes as they are in the rest pose, turned by the pose. So a prop placed for a
    /// T-posed character stays in the hand whatever the file's own bone axes are.
    pub fn joint_world(&self, posed: &Posed, name: &str) -> Option<Mat4> {
        let i = self.node_index(name)?;
        let w = posed.world.get(i)?;
        let (_, r, t) = w.to_scale_rotation_translation();
        let rest = self.flip * self.rest_rot[i];
        Some(Mat4::from_rotation_translation((r * rest.inverse()).normalize(), t))
    }

    /// How far the pose lifts the lowest foot above where it is in the rest pose (negative: below), metres,
    /// in the character's own space. Subtract it to keep the feet on the ground.
    pub fn foot_lift(&self, posed: &Posed) -> f32 {
        let rest = self.pose(&BTreeMap::new(), None);
        let feet = ["leftFoot", "rightFoot", "leftToes", "rightToes"];
        let low = |p: &Posed| {
            feet.iter()
                .filter_map(|f| self.node_index(f))
                .map(|i| p.world[i].w_axis.y)
                .fold(f32::MAX, f32::min)
        };
        let (a, b) = (low(posed), low(&rest));
        if a == f32::MAX || b == f32::MAX {
            0.0
        } else {
            a - b
        }
    }

    /// Skin the meshes for a pose, with morph weights by name (VRM expression names, or glTF target names),
    /// split into one part per material.
    pub fn parts(&self, posed: &Posed, morphs: &BTreeMap<String, f32>) -> Vec<CharacterPart> {
        let world = &posed.world;
        let mut weights: HashMap<(usize, usize), f32> = HashMap::new();
        for (name, &w) in morphs {
            if let Some(binds) = self.vrm.expressions.get(name) {
                for &(m, t, bw) in binds {
                    *weights.entry((m, t)).or_insert(0.0) += w * bw;
                }
            }
        }
        let skin_mats: Vec<Vec<Mat4>> = self
            .skins
            .iter()
            .map(|s| s.joints.iter().zip(&s.inverse_bind).map(|(&j, b)| world.get(j).copied().unwrap_or(Mat4::IDENTITY) * *b).collect())
            .collect();
        let mut parts: Vec<(Option<usize>, CharacterPart)> = Vec::new();
        for p in &self.prims {
            let mut pos = p.pos.clone();
            let mut nrm = p.nrm.clone();
            for (ti, (tp, tn)) in p.targets.iter().enumerate() {
                let by_name = p.target_names.get(ti).and_then(|n| morphs.get(n)).copied().unwrap_or(0.0);
                let w = by_name + weights.get(&(p.mesh, ti)).copied().unwrap_or(0.0);
                if w == 0.0 {
                    continue;
                }
                if let Some(tp) = tp {
                    for (a, d) in pos.iter_mut().zip(tp) {
                        *a += *d * w;
                    }
                }
                if let Some(tn) = tn {
                    for (a, d) in nrm.iter_mut().zip(tn) {
                        *a += *d * w;
                    }
                }
            }
            match p.skin.and_then(|s| skin_mats.get(s)) {
                Some(mats) if p.joints.len() == pos.len() && p.weights.len() == pos.len() => {
                    for (((a, n), j), w) in pos.iter_mut().zip(nrm.iter_mut()).zip(&p.joints).zip(&p.weights) {
                        let mut m = Mat4::ZERO;
                        for k in 0..4 {
                            if let Some(sm) = mats.get(j[k] as usize) {
                                m += *sm * w[k];
                            }
                        }
                        *a = m.transform_point3(*a);
                        *n = m.transform_vector3(*n).normalize_or(Vec3::Y);
                    }
                }
                _ => {
                    let nw = world[p.node];
                    let nm = nw.inverse().transpose();
                    for (a, n) in pos.iter_mut().zip(nrm.iter_mut()) {
                        *a = nw.transform_point3(*a);
                        *n = nm.transform_vector3(*n).normalize_or(Vec3::Y);
                    }
                }
            }
            let part = MeshData {
                vertices: pos
                    .iter()
                    .zip(&nrm)
                    .enumerate()
                    .map(|(k, (a, n))| Vertex {
                        pos: a.to_array(),
                        normal: n.to_array(),
                        color: [1.0; 3],
                        line_normal: n.to_array(),
                        uv: p.uvs.get(k).copied().unwrap_or([0.0; 2]),
                    })
                    .collect(),
                indices: p.indices.clone(),
                texture: p.texture.clone(),
            };
            match parts.iter_mut().find(|(i, q)| *i == p.mat_index && q.material == p.mat_name) {
                Some((_, q)) => q.mesh.append(&part, Mat4::IDENTITY),
                None => {
                    // VRM: one line group per material, except a face, whose layers (eyes, brows, lashes)
                    // are painted onto it and should not be outlined against it.
                    let line_group = self.groups.get(&p.mat_name).copied().or_else(|| {
                        (!self.vrm.bones.is_empty()).then(|| if p.is_face { 1 } else { 2 + p.mat_index.unwrap_or(0) as u32 })
                    });
                    parts.push((p.mat_index, CharacterPart { line_group, material: p.mat_name.clone(), toon: p.toon.clone(), mesh: part }));
                }
            }
        }
        let mut parts: Vec<CharacterPart> = parts.into_iter().map(|(_, p)| p).collect();
        for p in &mut parts {
            p.mesh.bake_line_normals();
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Option<Character> {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/vroid-sample.vrm");
        Character::load(&p).ok()
    }

    #[test]
    fn springs_trail_behind_a_moving_character() {
        let Some(c) = sample() else { return };
        assert!(c.spring_count() > 0);
        let pose = BTreeMap::new();
        let mut state = SpringState::default();
        let still = |x: f32| SpringStep { model: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)), dt: 1.0 / 24.0, wind: Vec3::ZERO, time: 0.0 };
        let rest = c.pose(&pose, Some((&mut state, still(0.0))));
        // Dash along +x: the hair tips lag behind (towards -x) relative to the head.
        let moved = c.pose(&pose, Some((&mut state, still(0.6))));
        let head = c.joint_world(&rest, "head").unwrap().w_axis.truncate();
        let tip = c.springs.iter().flatten().map(|j| j.node).filter(|&n| c.nodes[n].name.as_deref().is_some_and(|s| s.contains("Hair"))).last().unwrap();
        let before = rest.world[tip].w_axis.truncate() - head;
        let after = moved.world[tip].w_axis.truncate() - head;
        assert!(after.x < before.x - 0.001, "hair should trail: {before} -> {after}");
    }
}
