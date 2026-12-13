//! Sets made in code: mountain terrain (a summit to stand on, ranges for the distance), rocks and blades.
//! Everything is built from a seed, so the same JSON always gives the same set.

use glam::{Vec2, Vec3};
use serde::Deserialize;

use crate::mesh::{MeshData, Vertex};
use crate::style::hex_linear;

/// A heightfield of snowy mountains, centred on the origin, as an object's `"mesh": { "terrain": { ... } }`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Terrain {
    /// Side of the square, metres.
    pub size: f32,
    /// Cells along each side (at most 512).
    pub resolution: u32,
    /// Height of the noise, metres.
    pub height: f32,
    /// Size of the largest landforms, metres.
    pub feature: f32,
    /// 0 rounded hills to 1 sharp ridged peaks.
    pub ridged: f32,
    pub seed: u32,
    /// A flat place to stand at the origin: its radius in metres (0 for none). The noise fades out over it.
    pub plateau: f32,
    /// How far the land falls away beyond the plateau, metres (a summit), spread over `edge` metres.
    pub drop: f32,
    pub edge: f32,
    /// Height of the lumps and drifts on the plateau, metres.
    pub bumps: f32,
    /// Lifts the middle into one central peak, metres (for a lone mountain in the distance).
    pub peak: f32,
    /// Faces flatter than this (the y of their normal, 0 to 1) hold snow; steeper ones show rock.
    pub snow_slope: f32,
    pub snow: String,
    pub snow_shade: String,
    pub rock: String,
}

impl Default for Terrain {
    fn default() -> Self {
        Self {
            size: 100.0,
            resolution: 160,
            height: 10.0,
            feature: 40.0,
            ridged: 0.7,
            seed: 1,
            plateau: 0.0,
            drop: 0.0,
            edge: 10.0,
            bumps: 0.15,
            peak: 0.0,
            snow_slope: 0.72,
            snow: "#f4f7ff".into(),
            snow_shade: "#dfe6f6".into(),
            rock: "#5d6478".into(),
        }
    }
}

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth value noise in 0..1.
fn noise(p: Vec2, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (x, y) = (i.x as i32, i.y as i32);
    let a = hash(x, y, seed);
    let b = hash(x + 1, y, seed);
    let c = hash(x, y + 1, seed);
    let d = hash(x + 1, y + 1, seed);
    a + (b - a) * u.x + (c - a) * u.y + (a - b - c + d) * u.x * u.y
}

/// Fractal noise in about 0..1, mixing smooth and ridged octaves.
pub fn fbm(p: Vec2, octaves: u32, ridged: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 0.5, 1.0, 0.0);
    let mut weight = 1.0f32;
    for o in 0..octaves {
        let n = noise(p * freq + Vec2::splat(o as f32 * 17.3), seed.wrapping_add(o));
        let r = 1.0 - (n * 2.0 - 1.0).abs();
        let r = r * r * weight;
        weight = r.clamp(0.0, 1.0);
        let v = n + (r - n) * ridged;
        sum += v * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    sum / norm
}

impl Terrain {
    /// Height at a point (x, z) in the terrain's own space.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let feature = self.feature.max(0.1);
        let p = Vec2::new(x, z) / feature;
        let mut h = fbm(p, 6, self.ridged.clamp(0.0, 1.0), self.seed) * self.height;
        let r = (x * x + z * z).sqrt();
        if self.peak != 0.0 {
            let half = self.size * 0.5;
            let t = (1.0 - (r / half).min(1.0)).powf(1.6);
            h += self.peak * t;
        }
        if self.plateau > 0.0 {
            // Flat ground to stand on, a little uneven, then the fall of the mountainside.
            let k = smoothstep(self.plateau * 0.7, self.plateau + self.edge.max(0.1) * 0.5, r);
            let ground = (fbm(p * 3.0, 4, 0.2, self.seed + 7) - 0.5) * self.bumps
                * smoothstep(self.plateau * 0.6, self.plateau, r);
            let fall = smoothstep(self.plateau, self.plateau + self.edge.max(0.1), r) * self.drop;
            h = ground + (h - fbm(Vec2::ZERO, 6, self.ridged, self.seed) * self.height) * k - fall;
        }
        h
    }

    pub fn mesh(&self) -> MeshData {
        let n = self.resolution.clamp(2, 512) as usize;
        let size = self.size.max(0.01);
        let step = size / n as f32;
        let snow = hex_linear(&self.snow, [0.9; 3]);
        let snow_shade = hex_linear(&self.snow_shade, [0.8; 3]);
        let rock = hex_linear(&self.rock, [0.1; 3]);
        let mut m = MeshData::default();
        let h = |i: usize, j: usize| -> Vec3 {
            let x = -size * 0.5 + i as f32 * step;
            let z = -size * 0.5 + j as f32 * step;
            Vec3::new(x, self.height_at(x, z), z)
        };
        let grid: Vec<Vec3> = (0..=n).flat_map(|j| (0..=n).map(move |i| (i, j))).map(|(i, j)| h(i, j)).collect();
        let at = |i: usize, j: usize| grid[j.min(n) * (n + 1) + i.min(n)];
        for j in 0..=n {
            for i in 0..=n {
                let p = at(i, j);
                let dx = at(i + 1, j) - at(i.saturating_sub(1), j);
                let dz = at(i, j + 1) - at(i, j.saturating_sub(1));
                let nrm = dz.cross(dx).normalize_or(Vec3::Y);
                // Snow on the flatter faces, with a ragged edge; rock on the steep ones.
                let ragged = (fbm(Vec2::new(p.x, p.z) * 0.35, 3, 0.0, self.seed + 3) - 0.5) * 0.18;
                let s = smoothstep(self.snow_slope - 0.05, self.snow_slope + 0.05, nrm.y + ragged);
                let drift = fbm(Vec2::new(p.x, p.z) * 0.08, 2, 0.0, self.seed + 5);
                let white: [f32; 3] = std::array::from_fn(|k| snow[k] + (snow_shade[k] - snow[k]) * drift);
                let color: [f32; 3] = std::array::from_fn(|k| rock[k] + (white[k] - rock[k]) * s);
                m.vertices.push(Vertex { pos: p.to_array(), normal: nrm.to_array(), color, line_normal: nrm.to_array(), uv: [0.0; 2] });
            }
        }
        let w = (n + 1) as u32;
        for j in 0..n as u32 {
            for i in 0..n as u32 {
                let a = j * w + i;
                let (b, c, d) = (a + 1, a + w, a + w + 1);
                m.indices.extend([a, c, b, b, c, d]);
            }
        }
        m.fix_winding();
        m
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A boulder of radius about 1: a lumpy, flat-faceted ball.
pub fn rock(seed: u32) -> MeshData {
    let s = MeshData::sphere(14);
    let mut m = MeshData::default();
    for tri in s.indices.chunks_exact(3) {
        let p: Vec<Vec3> = tri
            .iter()
            .map(|&i| {
                let v = Vec3::from(s.vertices[i as usize].pos);
                let d = fbm(Vec2::new(v.x * 1.7 + v.y, v.z * 1.7 - v.y) + Vec2::splat(seed as f32), 3, 0.3, seed);
                v * (0.75 + d * 0.5) * Vec3::new(1.0, 0.7, 1.0)
            })
            .collect();
        let nrm = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Y);
        let base = m.vertices.len() as u32;
        for q in p {
            m.vertices.push(Vertex { pos: q.to_array(), normal: nrm.to_array(), color: [1.0; 3], line_normal: nrm.to_array(), uv: [0.0; 2] });
        }
        m.indices.extend([base, base + 1, base + 2]);
    }
    m.fix_winding();
    m.bake_line_normals();
    m
}

/// A box from `lo` to `hi`, flat shaded.
fn add_box(m: &mut MeshData, lo: Vec3, hi: Vec3, color: [f32; 3]) {
    let c = |x: bool, y: bool, z: bool| Vec3::new(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
    m.quad([c(false, false, true), c(true, false, true), c(true, true, true), c(false, true, true)], color);
    m.quad([c(true, false, false), c(false, false, false), c(false, true, false), c(true, true, false)], color);
    m.quad([c(true, false, true), c(true, false, false), c(true, true, false), c(true, true, true)], color);
    m.quad([c(false, false, false), c(false, false, true), c(false, true, true), c(false, true, false)], color);
    m.quad([c(false, true, true), c(true, true, true), c(true, true, false), c(false, true, false)], color);
    m.quad([c(false, false, false), c(true, false, false), c(true, false, true), c(false, false, true)], color);
}

/// A sword in its own frame: the grip runs along -y from the guard at the origin, the blade along +y to
/// `length` metres, the cutting edge faces +z. `curve` bends the blade back (a katana's sori), metres at the
/// tip. Colours: blade, guard, grip.
pub fn sword(length: f32, curve: f32, blade: [f32; 3], guard: [f32; 3], grip: [f32; 3]) -> MeshData {
    let mut m = MeshData::default();
    let l = length.clamp(0.2, 2.5);
    let n = 20;
    let bend = |t: f32| -curve * t * t;
    // Blade: a flat diamond section tapering to the point.
    let section = |t: f32| {
        let w = 0.017 * (1.0 - 0.35 * t);
        let th = 0.0045 * (1.0 - 0.4 * t);
        [Vec3::new(0.0, 0.0, w), Vec3::new(th, 0.0, -w * 0.1), Vec3::new(0.0, 0.0, -w), Vec3::new(-th, 0.0, -w * 0.1)]
    };
    let ring = |k: usize| {
        let t = k as f32 / n as f32 * 0.93;
        let y = 0.02 + t * l;
        section(t).map(|p| p + Vec3::new(0.0, y, bend(t)))
    };
    for k in 0..n {
        let (a, b) = (ring(k), ring(k + 1));
        for s in 0..4 {
            let s2 = (s + 1) % 4;
            m.quad([a[s], a[s2], b[s2], b[s]], blade);
        }
    }
    // The point.
    let last = ring(n);
    let tip = Vec3::new(0.0, 0.02 + l, bend(1.0) + 0.008);
    for s in 0..4 {
        let s2 = (s + 1) % 4;
        let nrm = (last[s2] - last[s]).cross(tip - last[s]).normalize_or(Vec3::Y);
        let base = m.vertices.len() as u32;
        for p in [last[s], last[s2], tip] {
            m.vertices.push(Vertex { pos: p.to_array(), normal: nrm.to_array(), color: blade, line_normal: nrm.to_array(), uv: [0.0; 2] });
        }
        m.indices.extend([base, base + 1, base + 2]);
    }
    // Guard, collar and grip.
    add_box(&mut m, Vec3::new(-0.035, -0.006, -0.042), Vec3::new(0.035, 0.012, 0.042), guard);
    add_box(&mut m, Vec3::new(-0.009, 0.012, -0.02), Vec3::new(0.009, 0.03, 0.02), guard);
    add_box(&mut m, Vec3::new(-0.014, -0.26, -0.017), Vec3::new(0.014, -0.006, 0.017), grip);
    add_box(&mut m, Vec3::new(-0.016, -0.285, -0.019), Vec3::new(0.016, -0.26, 0.019), guard);
    m.fix_winding();
    m.bake_line_normals();
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plateau_is_flat_and_falls_away() {
        let t = Terrain { plateau: 6.0, drop: 20.0, edge: 10.0, height: 8.0, ..Terrain::default() };
        assert!(t.height_at(0.0, 0.0).abs() < 0.2);
        assert!(t.height_at(2.0, 1.0).abs() < 0.2);
        assert!(t.height_at(30.0, 0.0) < -10.0);
        let m = t.mesh();
        assert_eq!(m.vertices.len(), 161 * 161);
    }

    #[test]
    fn sword_is_closed_enough_to_draw() {
        let s = sword(0.9, 0.03, [0.9; 3], [0.8, 0.6, 0.2], [0.1; 3]);
        let (lo, hi) = s.bounds();
        assert!(hi.y > 0.9 && lo.y < -0.25);
        assert_eq!(s.indices.len() % 3, 0);
    }
}
