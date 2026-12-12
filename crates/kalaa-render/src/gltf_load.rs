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
