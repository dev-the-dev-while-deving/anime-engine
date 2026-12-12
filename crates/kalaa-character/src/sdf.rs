//! Signed distance fields for the code-made base body, and a surface-nets mesher that turns one into a single
//! closed, smooth mesh (no seams where limbs meet, like a sculpt rather than a pile of primitives).

use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Ellipsoid { c: Vec3, r: Vec3 },
    /// A capsule whose radius goes from `ra` at `a` to `rb` at `b`, optionally squashed front to back.
    Cone { a: Vec3, b: Vec3, ra: f32, rb: f32, depth: f32 },
}

/// One shape of the body, the joint it moves with, and how softly it blends into the shapes before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prim {
    pub shape: Shape,
    pub joint: usize,
    pub blend: f32,
}

impl Shape {
    pub fn dist(&self, p: Vec3) -> f32 {
        match *self {
            Shape::Ellipsoid { c, r } => {
                let q = p - c;
                let k0 = (q / r).length();
                let k1 = (q / (r * r)).length();
                if k1 < 1e-9 {
                    -r.min_element()
                } else {
                    k0 * (k0 - 1.0) / k1
                }
            }
            Shape::Cone { a, b, ra, rb, depth } => {
                // Squash in z around the segment (scale space, then correct the distance roughly).
                let s = Vec3::new(1.0, 1.0, 1.0 / depth.max(0.2));
                let mid = (a + b) * 0.5;
                let q = (p - mid) * s + mid;
                round_cone(q, a, b, ra, rb) * depth.min(1.0)
            }
        }
    }

    /// A sphere that contains the shape, for skipping far shapes quickly.
    pub fn bound(&self) -> (Vec3, f32) {
        match *self {
            Shape::Ellipsoid { c, r } => (c, r.max_element()),
            Shape::Cone { a, b, ra, rb, .. } => ((a + b) * 0.5, (b - a).length() * 0.5 + ra.max(rb)),
        }
    }
}

/// Inigo Quilez's exact round cone distance.
fn round_cone(p: Vec3, a: Vec3, b: Vec3, r1: f32, r2: f32) -> f32 {
    let ba = b - a;
    let l2 = ba.dot(ba);
    if l2 < 1e-12 {
        return (p - a).length() - r1.max(r2);
    }
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = pa.dot(ba);
    let z = y - l2;
    let x2 = (pa * l2 - ba * y).length_squared();
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let sign = |v: f32| if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 };
    let k = sign(rr) * rr * rr * x2;
    if sign(z) * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - r2;
    }
    if sign(y) * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - r1;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// A body: shapes blended together, cut flat at the floor (y = 0) so feet stand.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub prims: Vec<Prim>,
    bounds: Vec<(Vec3, f32)>,
}

impl Field {
    pub fn new(prims: Vec<Prim>) -> Self {
        let bounds = prims.iter().map(|p| p.shape.bound()).collect();
        Self { prims, bounds }
    }

    pub fn dist(&self, p: Vec3) -> f32 {
        let mut d = f32::MAX;
        for (prim, (c, r)) in self.prims.iter().zip(&self.bounds) {
            // A lower bound on this shape's distance; skip it if it can't change the result.
            let lower = (p - *c).length() - r;
            if lower > d + prim.blend {
                continue;
            }
            let di = prim.shape.dist(p);
            d = if d == f32::MAX { di } else { smin(d, di, prim.blend) };
        }
        d.max(-p.y)
    }

    pub fn grad(&self, p: Vec3) -> Vec3 {
        let e = 0.0005;
        Vec3::new(
            self.dist(p + Vec3::X * e) - self.dist(p - Vec3::X * e),
            self.dist(p + Vec3::Y * e) - self.dist(p - Vec3::Y * e),
            self.dist(p + Vec3::Z * e) - self.dist(p - Vec3::Z * e),
        )
        .normalize_or(Vec3::Y)
    }

    /// Move a point onto the surface along the field's gradient.
    pub fn project(&self, mut p: Vec3, steps: usize) -> Vec3 {
        for _ in 0..steps {
            let d = self.dist(p);
            if d.abs() < 1e-5 {
                break;
            }
            p -= self.grad(p) * d;
        }
        p
    }

    /// Bounding box of all shapes, padded.
    pub fn bounds(&self, pad: f32) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for (c, r) in &self.bounds {
            lo = lo.min(*c - Vec3::splat(*r));
            hi = hi.max(*c + Vec3::splat(*r));
        }
        lo.y = lo.y.max(0.0);
        (lo - Vec3::splat(pad), hi + Vec3::splat(pad))
    }
}

/// Mesh the zero level of `field` with surface nets at `cell` metres. Returns positions and triangles
/// (counter-clockwise seen from outside).
pub fn surface_nets(field: &Field, cell: f32) -> (Vec<Vec3>, Vec<u32>) {
    let (lo, hi) = field.bounds(cell * 2.0);
    let dims = ((hi - lo) / cell).ceil().as_uvec3() + 1;
    let (nx, ny, nz) = (dims.x as usize, dims.y as usize, dims.z as usize);
    let at = |i: usize, j: usize, k: usize| lo + Vec3::new(i as f32, j as f32, k as f32) * cell;
    let idx = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
    let mut values = vec![0f32; nx * ny * nz];
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                values[idx(i, j, k)] = field.dist(at(i, j, k));
            }
        }
    }
    // One vertex per cell that the surface crosses.
    let mut cell_vertex = vec![u32::MAX; nx * ny * nz];
    let mut positions = Vec::new();
    const CORNERS: [(usize, usize, usize); 8] = [
        (0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1),
    ];
    const EDGES: [(usize, usize); 12] = [
        (0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    for k in 0..nz - 1 {
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let v: [f32; 8] = CORNERS.map(|(a, b, c)| values[idx(i + a, j + b, k + c)]);
                let inside = v.iter().filter(|&&x| x < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                let mut n = 0.0;
                for (a, b) in EDGES {
                    if (v[a] < 0.0) != (v[b] < 0.0) {
                        let t = v[a] / (v[a] - v[b]);
                        let pa = CORNERS[a];
                        let pb = CORNERS[b];
                        let ca = Vec3::new(pa.0 as f32, pa.1 as f32, pa.2 as f32);
                        let cb = Vec3::new(pb.0 as f32, pb.1 as f32, pb.2 as f32);
                        sum += ca + (cb - ca) * t;
                        n += 1.0;
                    }
                }
                let p = at(i, j, k) + sum / n * cell;
                cell_vertex[idx(i, j, k)] = positions.len() as u32;
                positions.push(field.project(p, 3));
            }
        }
    }
    // One quad per grid edge the surface crosses, joining the four cells around it.
    let mut indices = Vec::new();
    let mut quad = |q: [u32; 4], flip: bool, positions: &[Vec3]| {
        if q.contains(&u32::MAX) {
            return;
        }
        let q = if flip { [q[0], q[3], q[2], q[1]] } else { q };
        let p = |i: u32| positions[i as usize];
        // Split along the shorter diagonal.
        if (p(q[0]) - p(q[2])).length_squared() < (p(q[1]) - p(q[3])).length_squared() {
            indices.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        } else {
            indices.extend([q[0], q[1], q[3], q[1], q[2], q[3]]);
        }
    };
    for k in 1..nz - 1 {
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                let v0 = values[idx(i, j, k)] < 0.0;
                let c = |a: usize, b: usize, c: usize| cell_vertex[idx(a, b, c)];
                if (values[idx(i + 1, j, k)] < 0.0) != v0 {
                    quad([c(i, j - 1, k - 1), c(i, j, k - 1), c(i, j, k), c(i, j - 1, k)], !v0, &positions);
                }
                if (values[idx(i, j + 1, k)] < 0.0) != v0 {
                    quad([c(i - 1, j, k - 1), c(i - 1, j, k), c(i, j, k), c(i, j, k - 1)], !v0, &positions);
                }
                if (values[idx(i, j, k + 1)] < 0.0) != v0 {
                    quad([c(i - 1, j - 1, k), c(i, j - 1, k), c(i, j, k), c(i - 1, j, k)], !v0, &positions);
                }
            }
        }
    }
    // Make the winding agree with the field's outward normal.
    for t in indices.chunks_exact_mut(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        let n = (b - a).cross(c - a);
        if n.dot(field.grad((a + b + c) / 3.0)) < 0.0 {
            t.swap(1, 2);
        }
    }
    (positions, indices)
}
