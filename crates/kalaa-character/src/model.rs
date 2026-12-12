//! A rigged character in memory: a joint hierarchy, skinned meshes with morph targets, and named toon
//! materials. [`Model::to_glb`] writes it as glTF 2.0 binary; [`Model::load`] reads any skinned glTF back,
//! which is how a base body made in Blender comes in.

use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// One bone. Its rest transform is relative to its parent; parents always come before their children.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub translation: Vec3,
    pub rotation: Quat,
}

/// A morph target (blendshape): offsets added to a mesh's positions at full weight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    pub name: String,
    pub positions: Vec<Vec3>,
}

/// Triangles of one mesh that share a material.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Primitive {
    pub material: String,
    pub indices: Vec<u32>,
}

/// A skinned mesh: every vertex is bound to up to four joints.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub name: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub targets: Vec<Target>,
    pub primitives: Vec<Primitive>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub joints: Vec<Joint>,
    pub meshes: Vec<Mesh>,
    /// Kalaa toon materials by name, in the renderer's `Material` JSON form (stored in the glTF material's
    /// `extras.kalaa_toon`, with the lit colour also written as the glTF base colour for other tools).
    pub materials: BTreeMap<String, Value>,
    /// Written to the glTF scene's extras (the spec a character was built from goes here).
    pub extras: Map<String, Value>,
}

impl Mesh {
    /// Add vertices bound rigidly to one joint; returns the index of the first.
    pub fn push_rigid(&mut self, positions: &[Vec3], joint: u16) -> u32 {
        let base = self.positions.len() as u32;
        for &p in positions {
            self.positions.push(p);
            self.normals.push(Vec3::Y);
            self.joints.push([joint, 0, 0, 0]);
            self.weights.push([1.0, 0.0, 0.0, 0.0]);
        }
        base
    }

    /// Triangles for `material`, created if this mesh has none for it yet.
    pub fn primitive(&mut self, material: &str) -> &mut Vec<u32> {
        let i = match self.primitives.iter().position(|p| p.material == material) {
            Some(i) => i,
            None => {
                self.primitives.push(Primitive {
                    material: material.into(),
                    indices: Vec::new(),
                });
                self.primitives.len() - 1
            }
        };
        &mut self.primitives[i].indices
    }

    /// Smooth, area-weighted normals from the triangles.
    pub fn recompute_normals(&mut self) {
        let mut n = vec![Vec3::ZERO; self.positions.len()];
        for prim in &self.primitives {
            for t in prim.indices.chunks_exact(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
                let p = &self.positions;
                let f = (p[b] - p[a]).cross(p[c] - p[a]);
                n[a] += f;
                n[b] += f;
                n[c] += f;
            }
        }
        self.normals = n.into_iter().map(|v| v.normalize_or(Vec3::Y)).collect();
    }

    pub fn target(&self, name: &str) -> Option<&Target> {
        self.targets.iter().find(|t| t.name == name)
    }

    pub fn triangle_count(&self) -> usize {
        self.primitives.iter().map(|p| p.indices.len() / 3).sum()
    }
}

#[derive(Debug)]
pub struct ModelError(pub String);

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ModelError {}

impl Model {
    pub fn joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// Rest-pose world transform of every joint.
    pub fn world(&self) -> Vec<Mat4> {
        let mut out: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for j in &self.joints {
            let local = Mat4::from_rotation_translation(j.rotation, j.translation);
            out.push(match j.parent {
                Some(p) => out[p] * local,
                None => local,
            });
        }
        out
    }

    /// Rest-pose world position of a joint by name.
    pub fn joint_pos(&self, name: &str) -> Option<Vec3> {
        let w = self.world();
        self.joint(name).map(|i| w[i].w_axis.truncate())
    }

    pub fn mesh(&self, name: &str) -> Option<&Mesh> {
        self.meshes.iter().find(|m| m.name == name)
    }

    pub fn mesh_mut(&mut self, name: &str) -> Option<&mut Mesh> {
        self.meshes.iter_mut().find(|m| m.name == name)
    }

    /// Write glTF 2.0 binary (.glb): one node per joint under an `Armature` root, one skinned node per mesh,
    /// morph target names in each mesh's `extras.targetNames` (the convention Blender reads and writes).
    pub fn to_glb(&self) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let mut views: Vec<Value> = Vec::new();
        let mut accessors: Vec<Value> = Vec::new();

        // Append raw bytes as a buffer view (4-byte aligned) and return its index.
        let mut view = |bin: &mut Vec<u8>, bytes: &[u8], target: Option<u32>| -> usize {
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let mut v = json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len() });
            if let Some(t) = target {
                v["target"] = json!(t);
            }
            bin.extend_from_slice(bytes);
            views.push(v);
            views.len() - 1
        };
        let f32s = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let vec3_accessor =
            |accessors: &mut Vec<Value>, view: usize, data: &[Vec3], bounds: bool| -> usize {
                let mut a = json!({ "bufferView": view, "componentType": 5126, "count": data.len(), "type": "VEC3" });
                if bounds && !data.is_empty() {
                    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                    for p in data {
                        lo = lo.min(*p);
                        hi = hi.max(*p);
                    }
                    a["min"] = json!(lo.to_array());
                    a["max"] = json!(hi.to_array());
                }
                accessors.push(a);
                accessors.len() - 1
            };

        let mat_names: Vec<&String> = self.materials.keys().collect();
        let materials: Vec<Value> = self
            .materials
            .iter()
            .map(|(name, toon)| {
                let rgb = toon
                    .get("color")
                    .and_then(Value::as_str)
                    .and_then(hex_linear)
                    .unwrap_or([0.8, 0.8, 0.8]);
                json!({
                    "name": name,
                    "pbrMetallicRoughness": { "baseColorFactor": [rgb[0], rgb[1], rgb[2], 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9 },
                    "extras": { "kalaa_toon": toon }
                })
            })
            .collect();

        let mut meshes_json = Vec::new();
        for m in &self.meshes {
            let flat = |v: &[Vec3]| f32s(&v.iter().flat_map(|p| p.to_array()).collect::<Vec<f32>>());
            let pv = view(&mut bin, &flat(&m.positions), Some(34962));
            let pa = vec3_accessor(&mut accessors, pv, &m.positions, true);
            let nv = view(&mut bin, &flat(&m.normals), Some(34962));
            let na = vec3_accessor(&mut accessors, nv, &m.normals, false);
            let jb: Vec<u8> = m.joints.iter().flatten().flat_map(|j| j.to_le_bytes()).collect();
            let jv = view(&mut bin, &jb, Some(34962));
            accessors.push(json!({ "bufferView": jv, "componentType": 5123, "count": m.joints.len(), "type": "VEC4" }));
            let ja = accessors.len() - 1;
            let wb = f32s(&m.weights.iter().flatten().copied().collect::<Vec<f32>>());
            let wv = view(&mut bin, &wb, Some(34962));
            accessors.push(json!({ "bufferView": wv, "componentType": 5126, "count": m.weights.len(), "type": "VEC4" }));
            let wa = accessors.len() - 1;
            let targets: Vec<Value> = m
                .targets
                .iter()
                .map(|t| {
                    let tv = view(&mut bin, &flat(&t.positions), Some(34962));
                    json!({ "POSITION": vec3_accessor(&mut accessors, tv, &t.positions, true) })
                })
                .collect();
            let prims: Vec<Value> = m
                .primitives
                .iter()
                .filter(|p| !p.indices.is_empty())
                .map(|p| {
                    let ib: Vec<u8> = p.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
                    let iv = view(&mut bin, &ib, Some(34963));
                    accessors.push(json!({ "bufferView": iv, "componentType": 5125, "count": p.indices.len(), "type": "SCALAR" }));
                    let mut prim = json!({
                        "attributes": { "POSITION": pa, "NORMAL": na, "JOINTS_0": ja, "WEIGHTS_0": wa },
                        "indices": accessors.len() - 1,
                        "mode": 4
                    });
                    if let Some(mi) = mat_names.iter().position(|n| **n == p.material) {
                        prim["material"] = json!(mi);
                    }
                    if !targets.is_empty() {
                        prim["targets"] = json!(targets);
                    }
                    prim
                })
                .collect();
            let mut mesh = json!({ "name": m.name, "primitives": prims });
            if !m.targets.is_empty() {
                mesh["weights"] = json!(vec![0.0; m.targets.len()]);
                mesh["extras"] = json!({ "targetNames": m.targets.iter().map(|t| t.name.clone()).collect::<Vec<_>>() });
            }
            meshes_json.push(mesh);
        }

        // Nodes: 0 = Armature, 1.. = joints, then one node per mesh.
        let world = self.world();
        let mut nodes = vec![json!({ "name": "Armature", "children": [] })];
        for (i, j) in self.joints.iter().enumerate() {
            let mut n = json!({ "name": j.name, "translation": j.translation.to_array() });
            if j.rotation != Quat::IDENTITY {
                n["rotation"] = json!(j.rotation.to_array());
            }
            let children: Vec<usize> = self
                .joints
                .iter()
                .enumerate()
                .filter(|(_, c)| c.parent == Some(i))
                .map(|(ci, _)| ci + 1)
                .collect();
            if !children.is_empty() {
                n["children"] = json!(children);
            }
            nodes.push(n);
        }
        let roots: Vec<usize> = self
            .joints
            .iter()
            .enumerate()
            .filter(|(_, j)| j.parent.is_none())
            .map(|(i, _)| i + 1)
            .collect();
        nodes[0]["children"] = json!(roots);
        let ibm: Vec<f32> = world.iter().flat_map(|w| w.inverse().to_cols_array()).collect();
        let iv = view(&mut bin, &f32s(&ibm), None);
        accessors.push(json!({ "bufferView": iv, "componentType": 5126, "count": world.len(), "type": "MAT4" }));
        let skin = json!({
            "name": "Armature",
            "skeleton": 1,
            "joints": (1..=self.joints.len()).collect::<Vec<_>>(),
            "inverseBindMatrices": accessors.len() - 1
        });
        let mut scene_nodes = vec![0];
        for (mi, m) in self.meshes.iter().enumerate() {
            nodes.push(json!({ "name": m.name, "mesh": mi, "skin": 0 }));
            scene_nodes.push(nodes.len() - 1);
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let doc = json!({
            "asset": { "version": "2.0", "generator": "Kalaa character creator" },
            "scene": 0,
            "scenes": [{ "name": "Character", "nodes": scene_nodes, "extras": self.extras }],
            "nodes": nodes,
            "meshes": meshes_json,
            "materials": materials,
            "skins": [skin],
            "accessors": accessors,
            "bufferViews": views,
            "buffers": [{ "byteLength": bin.len() }]
        });
        let mut text = serde_json::to_vec(&doc).expect("glTF JSON serializes");
        while text.len() % 4 != 0 {
            text.push(b' ');
        }
        let mut out = Vec::with_capacity(28 + text.len() + bin.len());
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&((12 + 8 + text.len() + 8 + bin.len()) as u32).to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&text);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }

    /// Read a skinned glTF: its first skin's joints, and every mesh bound to that skin (vertex positions in
    /// the skeleton's rest space). Meshes without skin data are bound to the first joint. Morph target names
    /// come from `extras.targetNames`.
    pub fn load(path: &Path) -> Result<Model, ModelError> {
        let (doc, buffers, _) =
            gltf::import(path).map_err(|e| ModelError(format!("{}: {e}", path.display())))?;
        Self::from_gltf(&doc, &buffers)
    }

    pub fn from_glb(bytes: &[u8]) -> Result<Model, ModelError> {
        let (doc, buffers, _) =
            gltf::import_slice(bytes).map_err(|e| ModelError(format!("glTF: {e}")))?;
        Self::from_gltf(&doc, &buffers)
    }

    fn from_gltf(doc: &gltf::Document, buffers: &[gltf::buffer::Data]) -> Result<Model, ModelError> {
        let skin = doc
            .skins()
            .next()
            .ok_or_else(|| ModelError("the base model has no skin (armature)".into()))?;
        let skin_nodes: Vec<usize> = skin.joints().map(|n| n.index()).collect();
        // Parent of every node.
        let mut parent = vec![None; doc.nodes().count()];
        for n in doc.nodes() {
            for c in n.children() {
                parent[c.index()] = Some(n.index());
            }
        }
        // Order joints parents-first.
        let mut order: Vec<usize> = Vec::new();
        let mut remaining = skin_nodes.clone();
        while !remaining.is_empty() {
            let before = remaining.len();
            remaining.retain(|&n| {
                let ready = match parent[n] {
                    Some(p) if skin_nodes.contains(&p) => order.contains(&p),
                    _ => true,
                };
                if ready {
                    order.push(n);
                }
                !ready
            });
            if remaining.len() == before {
                return Err(ModelError("joint hierarchy has a cycle".into()));
            }
        }
        let nodes: Vec<gltf::Node> = doc.nodes().collect();
        // World transform of a node's non-joint ancestors (e.g. an Armature node), to fold into root joints.
        let ancestor_world = |mut n: usize| {
            let mut m = Mat4::IDENTITY;
            while let Some(p) = parent[n] {
                if skin_nodes.contains(&p) {
                    break;
                }
                m = Mat4::from_cols_array_2d(&nodes[p].transform().matrix()) * m;
                n = p;
            }
            m
        };
        let joints: Vec<Joint> = order
            .iter()
            .map(|&n| {
                let node = &nodes[n];
                let (t, r, _s) = node.transform().decomposed();
                let mut local = Mat4::from_rotation_translation(Quat::from_array(r), Vec3::from(t));
                let p = parent[n].filter(|p| skin_nodes.contains(p));
                if p.is_none() {
                    local = ancestor_world(n) * local;
                }
                let (_, rot, tr) = local.to_scale_rotation_translation();
                Joint {
                    name: node.name().map(str::to_string).unwrap_or_else(|| format!("joint{n}")),
                    parent: p.map(|p| order.iter().position(|&o| o == p).unwrap()),
                    translation: tr,
                    rotation: rot,
                }
            })
            .collect();
        // glTF joint index (position in skin.joints) -> our index.
        let remap: Vec<u16> = skin_nodes
            .iter()
            .map(|n| order.iter().position(|o| o == n).unwrap() as u16)
            .collect();

        let mut model = Model {
            joints,
            ..Default::default()
        };
        for node in doc.nodes() {
            let Some(mesh) = node.mesh() else { continue };
            let target_names: Vec<String> = mesh
                .extras()
                .as_ref()
                .and_then(|e| serde_json::from_str::<Value>(e.get()).ok())
                .and_then(|v| v.get("targetNames").cloned())
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            let mut out = Mesh {
                name: mesh
                    .name()
                    .or(node.name())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("mesh{}", mesh.index())),
                ..Default::default()
            };
            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let Some(pos) = reader.read_positions() else { continue };
                let pos: Vec<Vec3> = pos.map(Vec3::from).collect();
                let base = out.positions.len() as u32;
                let n = pos.len();
                let normals: Vec<Vec3> = reader
                    .read_normals()
                    .map(|r| r.map(Vec3::from).collect())
                    .unwrap_or_else(|| vec![Vec3::Y; n]);
                let js: Vec<[u16; 4]> = reader
                    .read_joints(0)
                    .map(|r| {
                        r.into_u16()
                            .map(|j| j.map(|x| remap.get(x as usize).copied().unwrap_or(0)))
                            .collect()
                    })
                    .unwrap_or_else(|| vec![[0; 4]; n]);
                let ws: Vec<[f32; 4]> = reader
                    .read_weights(0)
                    .map(|r| r.into_f32().collect())
                    .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 0.0]; n]);
                out.positions.extend(pos);
                out.normals.extend(normals);
                out.joints.extend(js);
                out.weights.extend(ws);
                for (ti, (tp, _, _)) in reader.read_morph_targets().enumerate() {
                    let name = target_names
                        .get(ti)
                        .cloned()
                        .unwrap_or_else(|| format!("target{ti}"));
                    let deltas: Vec<Vec3> = tp
                        .map(|r| r.map(Vec3::from).collect())
                        .unwrap_or_else(|| vec![Vec3::ZERO; n]);
                    let t = match out.targets.iter_mut().position(|t| t.name == name) {
                        Some(i) => &mut out.targets[i],
                        None => {
                            out.targets.push(Target {
                                name,
                                positions: Vec::new(),
                            });
                            out.targets.last_mut().unwrap()
                        }
                    };
                    t.positions.resize(base as usize, Vec3::ZERO);
                    t.positions.extend(deltas);
                }
                let mat = prim.material();
                let mat_name = mat.name().unwrap_or("default").to_string();
                if !model.materials.contains_key(&mat_name) {
                    let toon = mat
                        .extras()
                        .as_ref()
                        .and_then(|e| serde_json::from_str::<Value>(e.get()).ok())
                        .and_then(|v| v.get("kalaa_toon").cloned());
                    let toon = toon.unwrap_or_else(|| {
                        let c = mat.pbr_metallic_roughness().base_color_factor();
                        json!({ "color": linear_hex([c[0], c[1], c[2]]) })
                    });
                    model.materials.insert(mat_name.clone(), toon);
                }
                let idx: Vec<u32> = match reader.read_indices() {
                    Some(i) => i.into_u32().map(|i| i + base).collect(),
                    None => (base..base + n as u32).collect(),
                };
                out.primitive(&mat_name).extend(idx);
            }
            let len = out.positions.len();
            for t in &mut out.targets {
                t.positions.resize(len, Vec3::ZERO);
            }
            if !out.positions.is_empty() {
                model.meshes.push(out);
            }
        }
        if let Some(e) = doc
            .default_scene()
            .and_then(|s| s.extras().as_ref().map(|e| e.get().to_string()))
            .and_then(|e| serde_json::from_str::<Map<String, Value>>(&e).ok())
        {
            model.extras = e;
        }
        Ok(model)
    }
}

/// `#rrggbb` (sRGB) to linear RGB.
pub fn hex_linear(s: &str) -> Option<[f32; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    let lin = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Some([lin(c(0)?), lin(c(2)?), lin(c(4)?)])
}

/// Linear RGB to `#rrggbb` (sRGB).
pub fn linear_hex(c: [f32; 3]) -> String {
    let s = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let v = if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", s(c[0]), s(c[1]), s(c[2]))
}
