//! Mesh data on the CPU: vertices with position, normal, colour and a line normal, plus a few primitives for
//! blocking out shots before real models come in from Blender (see [`crate::gltf_load`]).

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::collections::HashMap;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    /// Shading normal.
    pub normal: [f32; 3],
    /// Vertex colour (linear), multiplied by the material's colours.
    pub color: [f32; 3],
    /// The direction the hull outline pushes this vertex out: the average of every normal at this position,
    /// so a hard-edged mesh (a cube, a sharp hairline) keeps a closed outline instead of splitting at its
    /// corners. See [`MeshData::bake_line_normals`].
    pub line_normal: [f32; 3],
    /// Texture coordinates (glTF convention: 0,0 is the image's top left). Ignored without a texture.
    pub uv: [f32; 2],
}

/// An RGBA8 image in sRGB, as a mesh's colour texture. It multiplies both the lit and the shade colour
/// (like VRoid's MToon `shadeMultiplyTexture` when that is the same image), and its alpha can cut holes
/// (see `Material::alpha_cutoff`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextureData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Colour texture, sampled with each vertex's `uv`. None draws plain white.
    pub texture: Option<std::sync::Arc<TextureData>>,
}

fn v(pos: Vec3, normal: Vec3, color: [f32; 3]) -> Vertex {
    Vertex {
        pos: pos.to_array(),
        normal: normal.to_array(),
        color,
        line_normal: normal.to_array(),
        uv: [0.0; 2],
    }
}

impl MeshData {
    /// Add a flat-shaded quad (corners counter-clockwise seen from the front).
    pub fn quad(&mut self, c: [Vec3; 4], color: [f32; 3]) {
        let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
        let base = self.vertices.len() as u32;
        for p in c {
            self.vertices.push(v(p, n, color));
        }
        self.indices
            .extend([0, 1, 2, 0, 2, 3].iter().map(|i| base + i));
    }

    /// Append another mesh, transformed.
    pub fn append(&mut self, other: &MeshData, transform: Mat4) {
        if self.texture.is_none() {
            self.texture = other.texture.clone();
        }
        let base = self.vertices.len() as u32;
        let normal_m = transform.inverse().transpose();
        let flip = transform.determinant() < 0.0;
        for vert in &other.vertices {
            let tn = |n: [f32; 3]| {
                normal_m
                    .transform_vector3(Vec3::from(n))
                    .normalize_or_zero()
                    .to_array()
            };
            self.vertices.push(Vertex {
                pos: transform.transform_point3(Vec3::from(vert.pos)).to_array(),
                normal: tn(vert.normal),
                color: vert.color,
                line_normal: tn(vert.line_normal),
                uv: vert.uv,
            });
        }
        for tri in other.indices.chunks_exact(3) {
            // A mirroring transform turns the winding inside out: swap it back.
            if flip {
                self.indices
                    .extend([base + tri[0], base + tri[2], base + tri[1]]);
            } else {
                self.indices
                    .extend([base + tri[0], base + tri[1], base + tri[2]]);
            }
        }
    }

    /// Set every vertex's line normal to the average normal of all vertices at the same position (within
    /// `1e-5` m), so outlines stay closed across hard edges. Call after building or loading a mesh.
    pub fn bake_line_normals(&mut self) {
        let key = |p: [f32; 3]| {
            let q = |x: f32| (x * 1e5).round() as i64;
            (q(p[0]), q(p[1]), q(p[2]))
        };
        let mut sums: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
        for vert in &self.vertices {
            *sums.entry(key(vert.pos)).or_insert(Vec3::ZERO) += Vec3::from(vert.normal);
        }
        for vert in &mut self.vertices {
            let n = sums[&key(vert.pos)].normalize_or(Vec3::from(vert.normal));
            vert.line_normal = n.to_array();
        }
    }

    /// Flip any triangle whose winding disagrees with its vertices' normals, so every triangle is
    /// counter-clockwise from the side its normals face (the hull outline relies on this).
    pub fn fix_winding(&mut self) {
        for tri in self.indices.chunks_exact_mut(3) {
            let p = |i: u32| Vec3::from(self.vertices[i as usize].pos);
            let n = |i: u32| Vec3::from(self.vertices[i as usize].normal);
            let geo = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            if geo.dot(n(tri[0]) + n(tri[1]) + n(tri[2])) < 0.0 {
                tri.swap(1, 2);
            }
        }
    }

    /// Multiply every vertex colour by `tint`.
    pub fn tint(mut self, tint: [f32; 3]) -> Self {
        for vert in &mut self.vertices {
            for (c, t) in vert.color.iter_mut().zip(tint) {
                *c *= t;
            }
        }
        self
    }

    /// The box around every vertex (min, max), or zeros for an empty mesh.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        if self.vertices.is_empty() {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        self.vertices.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(lo, hi), vert| (lo.min(vert.pos.into()), hi.max(vert.pos.into())),
        )
    }

    fn finish(mut self) -> Self {
        self.fix_winding();
        self.bake_line_normals();
        self
    }

    /// A smooth sphere of radius 1 around the origin (`segments` around, `segments / 2` from pole to pole).
    pub fn sphere(segments: u32) -> Self {
        let seg = segments.max(6);
        let rings = (seg / 2).max(3);
        let mut m = MeshData::default();
        for r in 0..=rings {
            let theta = std::f32::consts::PI * r as f32 / rings as f32;
            for s in 0..=seg {
                let phi = std::f32::consts::TAU * s as f32 / seg as f32;
                let p = Vec3::new(
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                );
                m.vertices.push(v(p, p, [1.0; 3]));
            }
        }
        let row = seg + 1;
        for r in 0..rings {
            for s in 0..seg {
                let (a, b) = (r * row + s, (r + 1) * row + s);
                if r > 0 {
                    m.indices.extend([a, a + 1, b]);
                }
                if r + 1 < rings {
                    m.indices.extend([a + 1, b + 1, b]);
                }
            }
        }
        m.finish()
    }

    /// A box from -0.5 to 0.5 on every axis, flat-shaded.
    pub fn cube() -> Self {
        let mut m = MeshData::default();
        let h = 0.5;
        for axis in 0..3 {
            for sign in [-1.0f32, 1.0] {
                let mut n = Vec3::ZERO;
                n[axis] = sign;
                let u = Vec3::from_array({
                    let mut a = [0.0; 3];
                    a[(axis + 1) % 3] = 1.0;
                    a
                });
                let w = n.cross(u);
                let c = n * h;
                m.quad(
                    [
                        c - u * h - w * h,
                        c + u * h - w * h,
                        c + u * h + w * h,
                        c - u * h + w * h,
                    ],
                    [1.0; 3],
                );
            }
        }
        m.finish()
    }

    /// A cylinder of radius 1 from y = -0.5 to 0.5, smooth sides and flat caps.
    pub fn cylinder(segments: u32) -> Self {
        let seg = segments.max(6);
        let mut m = MeshData::default();
        for s in 0..=seg {
            let phi = std::f32::consts::TAU * s as f32 / seg as f32;
            let n = Vec3::new(phi.cos(), 0.0, phi.sin());
            m.vertices.push(v(n - Vec3::Y * 0.5, n, [1.0; 3]));
            m.vertices.push(v(n + Vec3::Y * 0.5, n, [1.0; 3]));
        }
        for s in 0..seg {
            let i = s * 2;
            m.indices.extend([i, i + 1, i + 2, i + 1, i + 3, i + 2]);
        }
        for (y, n) in [(-0.5f32, -Vec3::Y), (0.5, Vec3::Y)] {
            let centre = m.vertices.len() as u32;
            m.vertices.push(v(Vec3::Y * y, n, [1.0; 3]));
            for s in 0..=seg {
                let phi = std::f32::consts::TAU * s as f32 / seg as f32;
                m.vertices
                    .push(v(Vec3::new(phi.cos(), y, phi.sin()), n, [1.0; 3]));
            }
            for s in 0..seg {
                m.indices.extend([centre, centre + 1 + s, centre + 2 + s]);
            }
        }
        m.finish()
    }

    /// A flat square from -0.5 to 0.5 in x and z, facing up.
    pub fn plane() -> Self {
        let mut m = MeshData::default();
        m.quad(
            [
                Vec3::new(-0.5, 0.0, 0.5),
                Vec3::new(0.5, 0.0, 0.5),
                Vec3::new(0.5, 0.0, -0.5),
                Vec3::new(-0.5, 0.0, -0.5),
            ],
            [1.0; 3],
        );
        m.finish()
    }

    /// A torus around the y axis: ring radius 1, tube radius `tube`.
    pub fn torus(tube: f32, segments: u32) -> Self {
        let seg = segments.max(6);
        let sides = (seg / 2).max(4);
        let mut m = MeshData::default();
        for s in 0..=seg {
            let phi = std::f32::consts::TAU * s as f32 / seg as f32;
            let ring = Vec3::new(phi.cos(), 0.0, phi.sin());
            for t in 0..=sides {
                let th = std::f32::consts::TAU * t as f32 / sides as f32;
                let n = ring * th.cos() + Vec3::Y * th.sin();
                m.vertices.push(v(ring + n * tube, n, [1.0; 3]));
            }
        }
        let row = sides + 1;
        for s in 0..seg {
            for t in 0..sides {
                let (a, b) = (s * row + t, (s + 1) * row + t);
                m.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        m.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outward(m: &MeshData) {
        assert!(!m.indices.is_empty() && m.indices.len().is_multiple_of(3));
        for tri in m.indices.chunks_exact(3) {
            let p = |i: u32| Vec3::from(m.vertices[i as usize].pos);
            let n = Vec3::from(m.vertices[tri[0] as usize].normal);
            let geo = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            assert!(geo.dot(n) >= 0.0, "a triangle faces inwards");
        }
    }

    #[test]
    fn primitives_wind_outwards() {
        for m in [
            MeshData::sphere(24),
            MeshData::cube(),
            MeshData::cylinder(16),
            MeshData::plane(),
            MeshData::torus(0.3, 24),
        ] {
            outward(&m);
        }
    }

    #[test]
    fn cube_line_normals_point_out_of_the_corners() {
        let m = MeshData::cube();
        for vert in &m.vertices {
            let ln = Vec3::from(vert.line_normal);
            let corner = Vec3::from(vert.pos).normalize();
            assert!(ln.dot(corner) > 0.99, "{ln:?} vs {corner:?}");
        }
    }

    #[test]
    fn mirrored_append_keeps_outward_winding() {
        let mut m = MeshData::default();
        m.append(
            &MeshData::sphere(12),
            Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)),
        );
        outward(&m);
    }
}
