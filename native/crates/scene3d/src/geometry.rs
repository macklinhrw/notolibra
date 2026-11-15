//! A geometry buffer prepared for drawing: built once per buffer id and kept
//! between frames, since a frame while orbiting only changes matrices.

use crate::color::srgb_to_linear;
use crate::scene::Geometry;
use std::sync::OnceLock;

pub(crate) struct Prepared {
    pub pos: Vec<[f32; 3]>,
    index: Option<Vec<u32>>,
    given_normals: Option<Vec<[f32; 3]>>,
    /// Linear light.
    pub colors: Option<Vec<[f32; 3]>>,
    /// The middle of the bounding box (objects are ordered by its depth).
    pub center: [f64; 3],
    /// The bounding box's corners, least and greatest; `None` for a buffer with no finite position.
    pub bounds: Option<([f64; 3], [f64; 3])>,
    tris: OnceLock<Vec<[u32; 3]>>,
    normals: OnceLock<Vec<[f32; 3]>>,
    edges: OnceLock<Vec<[u32; 2]>>,
    strip: OnceLock<Vec<[u32; 2]>>,
    pairs: OnceLock<Vec<[u32; 2]>>,
    points: OnceLock<Vec<u32>>,
}

fn triples(v: &[f32]) -> Vec<[f32; 3]> {
    v.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
}

impl Prepared {
    pub fn new(g: &Geometry) -> Self {
        let pos = triples(&g.positions);
        let n = pos.len();
        let given_normals = g.normals.as_ref().filter(|v| v.len() == n * 3).map(|v| triples(v));
        let colors = g.colors.as_ref().filter(|v| v.len() == n * 3).map(|v| {
            v.chunks_exact(3)
                .map(|c| [srgb_to_linear(c[0] as f64) as f32, srgb_to_linear(c[1] as f64) as f32, srgb_to_linear(c[2] as f64) as f32])
                .collect()
        });
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in &pos {
            if p.iter().all(|c| c.is_finite()) {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k] as f64);
                    hi[k] = hi[k].max(p[k] as f64);
                }
            }
        }
        let center = if lo[0] <= hi[0] { [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0] } else { [0.0; 3] };
        let bounds = (lo[0] <= hi[0]).then_some((lo, hi));
        Prepared {
            pos,
            index: g.indices.clone(),
            given_normals,
            colors,
            center,
            bounds,
            tris: OnceLock::new(),
            normals: OnceLock::new(),
            edges: OnceLock::new(),
            strip: OnceLock::new(),
            pairs: OnceLock::new(),
            points: OnceLock::new(),
        }
    }

    /// The vertices drawn, in order: the index, or every position.
    fn order(&self) -> Vec<u32> {
        match &self.index {
            Some(ix) => ix.clone(),
            None => (0..self.pos.len() as u32).collect(),
        }
    }

    fn valid(&self, i: u32) -> bool {
        (i as usize) < self.pos.len()
    }

    /// Triangles; one that names a vertex that isn't there is dropped.
    pub fn tris(&self) -> &[[u32; 3]] {
        self.tris
            .get_or_init(|| self.order().chunks_exact(3).filter(|t| t.iter().all(|&i| self.valid(i))).map(|t| [t[0], t[1], t[2]]).collect())
    }

    /// A normal per vertex: the buffer's, or each vertex's triangles' normals
    /// summed by area (Three.js's `computeVertexNormals`).
    pub fn normals(&self) -> &[[f32; 3]] {
        if let Some(n) = &self.given_normals {
            return n;
        }
        self.normals.get_or_init(|| {
            let mut sum = vec![[0.0f64; 3]; self.pos.len()];
            for t in self.tris() {
                let p = |i: u32| {
                    let p = self.pos[i as usize];
                    [p[0] as f64, p[1] as f64, p[2] as f64]
                };
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                if n.iter().all(|x| x.is_finite()) {
                    for &i in t {
                        for k in 0..3 {
                            sum[i as usize][k] += n[k];
                        }
                    }
                }
            }
            sum.iter()
                .map(|n| {
                    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    if l > 0.0 { [(n[0] / l) as f32, (n[1] / l) as f32, (n[2] / l) as f32] } else { [0.0, 0.0, 0.0] }
                })
                .collect()
        })
    }

    /// The triangles' edges, each once (a wireframe).
    pub fn edges(&self) -> &[[u32; 2]] {
        self.edges.get_or_init(|| {
            let mut e: Vec<[u32; 2]> = Vec::with_capacity(self.tris().len() * 3);
            for t in self.tris() {
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    e.push(if a < b { [a, b] } else { [b, a] });
                }
            }
            e.sort_unstable();
            e.dedup();
            e
        })
    }

    /// A polyline's segments, in order.
    pub fn strip(&self) -> &[[u32; 2]] {
        self.strip.get_or_init(|| self.order().windows(2).map(|w| [w[0], w[1]]).collect())
    }

    /// Separate segments.
    pub fn pairs(&self) -> &[[u32; 2]] {
        self.pairs.get_or_init(|| self.order().chunks_exact(2).map(|w| [w[0], w[1]]).collect())
    }

    /// The vertices drawn as points.
    pub fn points(&self) -> &[u32] {
        self.points.get_or_init(|| self.order())
    }
}
