//! Small geometry helpers for parts: rays against a mesh, swept tubes, filled outlines.

use glam::{Vec2, Vec3};

/// Triangles to cast rays at, with a coarse grid over x/y for rays along -z (faces, front-on).
pub struct RayMesh {
    tris: Vec<[Vec3; 3]>,
    normals: Vec<[Vec3; 3]>,
    grid_lo: Vec2,
    cell: f32,
    dims: (usize, usize),
    grid: Vec<Vec<u32>>,
}

pub struct Hit {
    pub point: Vec3,
    pub normal: Vec3,
    pub t: f32,
}

impl RayMesh {
    pub fn new(tris: Vec<[Vec3; 3]>, normals: Vec<[Vec3; 3]>) -> Self {
        let cell = 0.01;
        let mut lo = Vec2::splat(f32::MAX);
        let mut hi = Vec2::splat(f32::MIN);
        for t in &tris {
            for p in t {
                lo = lo.min(p.truncate());
                hi = hi.max(p.truncate());
            }
        }
        if tris.is_empty() {
            lo = Vec2::ZERO;
            hi = Vec2::ZERO;
        }
        let dims = (
            ((hi.x - lo.x) / cell) as usize + 1,
            ((hi.y - lo.y) / cell) as usize + 1,
        );
        let mut grid = vec![Vec::new(); dims.0 * dims.1];
        for (i, t) in tris.iter().enumerate() {
            let mut a = Vec2::splat(f32::MAX);
            let mut b = Vec2::splat(f32::MIN);
            for p in t {
                a = a.min(p.truncate());
                b = b.max(p.truncate());
            }
            let (x0, y0) = (((a.x - lo.x) / cell) as usize, ((a.y - lo.y) / cell) as usize);
            let (x1, y1) = (((b.x - lo.x) / cell) as usize, ((b.y - lo.y) / cell) as usize);
            for y in y0..=y1.min(dims.1 - 1) {
                for x in x0..=x1.min(dims.0 - 1) {
                    grid[y * dims.0 + x].push(i as u32);
                }
            }
        }
        Self { tris, normals, grid_lo: lo, cell, dims, grid }
    }

    fn hit_tri(&self, i: usize, o: Vec3, d: Vec3) -> Option<Hit> {
        let [a, b, c] = self.tris[i];
        let e1 = b - a;
        let e2 = c - a;
        let h = d.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-12 {
            return None;
        }
        let f = 1.0 / det;
        let s = o - a;
        let u = f * s.dot(h);
        if !(-1e-6..=1.0 + 1e-6).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = f * d.dot(q);
        if v < -1e-6 || u + v > 1.0 + 1e-6 {
            return None;
        }
        let t = f * e2.dot(q);
        if t <= 0.0 {
            return None;
        }
        let [na, nb, nc] = self.normals[i];
        Some(Hit {
            point: o + d * t,
            normal: (na * (1.0 - u - v) + nb * u + nc * v).normalize_or(Vec3::Z),
            t,
        })
    }

    /// The nearest hit along any ray.
    pub fn cast(&self, o: Vec3, d: Vec3) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        for i in 0..self.tris.len() {
            if let Some(h) = self.hit_tri(i, o, d) {
                if best.as_ref().is_none_or(|b| h.t < b.t) {
                    best = Some(h);
                }
            }
        }
        best
    }

    /// The front-most surface at (x, y), casting along -z.
    pub fn front(&self, x: f32, y: f32) -> Option<Hit> {
        let gx = ((x - self.grid_lo.x) / self.cell).floor();
        let gy = ((y - self.grid_lo.y) / self.cell).floor();
        if gx < 0.0 || gy < 0.0 || gx as usize >= self.dims.0 || gy as usize >= self.dims.1 {
            return None;
        }
        let o = Vec3::new(x, y, 10.0);
        let mut best: Option<Hit> = None;
        for &i in &self.grid[gy as usize * self.dims.0 + gx as usize] {
            if let Some(h) = self.hit_tri(i as usize, o, -Vec3::Z) {
                if best.as_ref().is_none_or(|b| h.t < b.t) {
                    best = Some(h);
                }
            }
        }
        best
    }
}

/// Geometry being built for one part: positions and triangles.
#[derive(Default)]
pub struct Geo {
    pub positions: Vec<Vec3>,
    pub indices: Vec<u32>,
}

impl Geo {
    /// Sweep a closed cross-section along a path. `section(i, k)` gives ring `i`'s `k`th point (of `n`);
    /// `tip` adds a single closing point after the last ring.
    pub fn sweep(&mut self, rings: usize, n: usize, mut section: impl FnMut(usize, usize) -> Vec3, tip: Option<Vec3>, cap_start: bool) {
        let base = self.positions.len() as u32;
        for i in 0..rings {
            for k in 0..n {
                self.positions.push(section(i, k));
            }
        }
        let at = |i: usize, k: usize| base + (i * n + k % n) as u32;
        for i in 0..rings - 1 {
            for k in 0..n {
                self.indices.extend([at(i, k), at(i + 1, k), at(i + 1, k + 1), at(i, k), at(i + 1, k + 1), at(i, k + 1)]);
            }
        }
        if let Some(t) = tip {
            let ti = self.positions.len() as u32;
            self.positions.push(t);
            for k in 0..n {
                self.indices.extend([at(rings - 1, k), ti, at(rings - 1, k + 1)]);
            }
        }
        if cap_start {
            let c: Vec3 = (0..n).map(|k| self.positions[at(0, k) as usize]).sum::<Vec3>() / n as f32;
            let ci = self.positions.len() as u32;
            self.positions.push(c);
            for k in 0..n {
                self.indices.extend([at(0, k + 1), ci, at(0, k)]);
            }
        }
    }

    /// A filled outline (fan from its centre), counter-clockwise seen from `+facing`.
    pub fn fan(&mut self, outline: &[Vec3], center: Vec3) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(outline);
        let ci = self.positions.len() as u32;
        self.positions.push(center);
        let n = outline.len() as u32;
        for k in 0..n {
            self.indices.extend([base + k, base + (k + 1) % n, ci]);
        }
    }

    /// A strip between two rows of points.
    pub fn strip(&mut self, a: &[Vec3], b: &[Vec3]) {
        let base = self.positions.len() as u32;
        let n = a.len() as u32;
        self.positions.extend_from_slice(a);
        self.positions.extend_from_slice(b);
        for k in 0..n - 1 {
            self.indices.extend([base + k, base + k + 1, base + n + k + 1, base + k, base + n + k + 1, base + n + k]);
        }
    }

    /// Orient every triangle so it faces away from `inside(p)` (a point it should face away from).
    pub fn orient_away(&mut self, inside: impl Fn(Vec3) -> Vec3) {
        for t in self.indices.chunks_exact_mut(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| self.positions[i as usize]);
            let centre = (a + b + c) / 3.0;
            if (b - a).cross(c - a).dot(centre - inside(centre)) < 0.0 {
                t.swap(1, 2);
            }
        }
    }
}
