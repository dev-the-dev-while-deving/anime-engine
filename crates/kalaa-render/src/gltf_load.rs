//! Loading models exported from Blender (or anything else) as glTF 2.0 (`.gltf` or `.glb`).
//!
//! This first pass loads static geometry: every triangle mesh in the file's default scene, with node transforms
//! applied, merged into one [`MeshData`]. Vertex colours are the glTF base colour factor times `COLOR_0`.
//! Textures, skins and morph targets (blendshapes) are not read yet; see `docs/APPROACH.md`.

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
                    })
                    .collect(),
                indices,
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
    /// The Kalaa toon material stored with the glTF material (`extras.kalaa_toon`), if any.
    pub toon: Option<serde_json::Value>,
    /// Line-pass group from the character's scene extras (`kalaa_line_groups`), if any.
    pub line_group: Option<u32>,
    pub mesh: MeshData,
}

/// Load a rigged character (as the Kalaa character creator writes it, or any skinned glTF), apply morph
/// weights by target name and a pose (joint name to extra local rotation, Euler degrees in y, x, z order),
/// skin it on the CPU and split it by material.
pub fn load_character(
    path: &Path,
    pose: &std::collections::BTreeMap<String, Vec3>,
    morphs: &std::collections::BTreeMap<String, f32>,
) -> Result<Vec<CharacterPart>, LoadError> {
    use glam::{EulerRot, Quat};
    use std::collections::BTreeMap;
    let (doc, buffers, _images) = gltf::import(path).map_err(LoadError::Gltf)?;
    let nodes: Vec<gltf::Node> = doc.nodes().collect();
    let mut parent = vec![None; nodes.len()];
    for n in &nodes {
        for c in n.children() {
            parent[c.index()] = Some(n.index());
        }
    }
    // Posed world transform of every node.
    let mut world: Vec<Option<Mat4>> = vec![None; nodes.len()];
    fn world_of(
        i: usize,
        nodes: &[gltf::Node],
        parent: &[Option<usize>],
        pose: &BTreeMap<String, Vec3>,
        world: &mut Vec<Option<Mat4>>,
    ) -> Mat4 {
        if let Some(m) = world[i] {
            return m;
        }
        let (t, r, s) = nodes[i].transform().decomposed();
        let mut rot = Quat::from_array(r);
        if let Some(e) = nodes[i].name().and_then(|n| pose.get(n)) {
            rot *= Quat::from_euler(EulerRot::YXZ, e.y.to_radians(), e.x.to_radians(), e.z.to_radians());
        }
        let local = Mat4::from_scale_rotation_translation(Vec3::from(s), rot, Vec3::from(t));
        let m = match parent[i] {
            Some(p) => world_of(p, nodes, parent, pose, world) * local,
            None => local,
        };
        world[i] = Some(m);
        m
    }
    let extras = |e: &gltf::json::Extras| -> Option<serde_json::Value> {
        e.as_ref().and_then(|r| serde_json::from_str(r.get()).ok())
    };
    let groups: BTreeMap<String, u32> = doc
        .default_scene()
        .and_then(|s| extras(s.extras()))
        .and_then(|v| v.get("kalaa_line_groups").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let mut parts: Vec<CharacterPart> = Vec::new();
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
                .map(|(j, b)| world_of(j.index(), &nodes, &parent, pose, &mut world) * b)
                .collect()
        });
        let node_world = world_of(node.index(), &nodes, &parent, pose, &mut world);
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(positions) = reader.read_positions() else { continue };
            let mut pos: Vec<Vec3> = positions.map(Vec3::from).collect();
            for (ti, (tp, _, _)) in reader.read_morph_targets().enumerate() {
                let w = names.get(ti).and_then(|n| morphs.get(n)).copied().unwrap_or(0.0);
                if w == 0.0 {
                    continue;
                }
                if let Some(tp) = tp {
                    for (p, d) in pos.iter_mut().zip(tp) {
                        *p += Vec3::from(d) * w;
                    }
                }
            }
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..pos.len() as u32).collect(),
            };
            match (&skin_mats, reader.read_joints(0), reader.read_weights(0)) {
                (Some(mats), Some(js), Some(ws)) => {
                    for ((p, j), w) in pos.iter_mut().zip(js.into_u16()).zip(ws.into_f32()) {
                        let mut m = Mat4::ZERO;
                        for k in 0..4 {
                            if let Some(sm) = mats.get(j[k] as usize) {
                                m += *sm * w[k];
                            }
                        }
                        *p = m.transform_point3(*p);
                    }
                }
                _ => {
                    for p in &mut pos {
                        *p = node_world.transform_point3(*p);
                    }
                }
            }
            let flat: Vec<[f32; 3]> = pos.iter().map(|p| p.to_array()).collect();
            let normals = face_normals(&flat, &indices);
            let mat = prim.material();
            let name = mat.name().unwrap_or("default").to_string();
            let toon = extras(mat.extras()).and_then(|v| v.get("kalaa_toon").cloned());
            let mut part = MeshData {
                vertices: flat
                    .iter()
                    .zip(&normals)
                    .map(|(p, n)| Vertex { pos: *p, normal: *n, color: [1.0; 3], line_normal: *n })
                    .collect(),
                indices,
            };
            part.indices.retain(|&i| (i as usize) < part.vertices.len());
            match parts.iter_mut().find(|q| q.material == name) {
                Some(q) => q.mesh.append(&part, Mat4::IDENTITY),
                None => parts.push(CharacterPart {
                    line_group: groups.get(&name).copied(),
                    material: name,
                    toon,
                    mesh: part,
                }),
            }
        }
    }
    for p in &mut parts {
        p.mesh.bake_line_normals();
    }
    if parts.is_empty() {
        return Err(LoadError::NoTriangles);
    }
    Ok(parts)
}
