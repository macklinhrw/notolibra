//! The rasterizer. `scene3d-raster.js` (the browser's) is this algorithm line
//! for line, in the same order of arithmetic, so the two hosts draw the same
//! picture: change them together (scripts/learn/scene3d_parity.mjs compares).
//!
//! A frame goes through three stages, each split over threads:
//!
//! 1. per object: its vertices to world and clip space (`Vert`);
//! 2. per chunk of an object's primitives: clipping, culling, and the tiles
//!    each primitive touches;
//! 3. per tile of 64 × 64 samples: every primitive binned to it, in order,
//!    into a small colour and depth buffer, resolved to the picture's bytes.
//!
//! A sample's value depends only on the ordered primitives over it and on
//! arithmetic that never reads a tile's or a thread's position, so the bytes
//! are the same on any number of threads.
//!
//! Screen positions are snapped to 1/16 of a sample and edge functions are
//! computed from those in f64, where they are exact: two triangles that share
//! an edge cover each sample on it exactly once (the top-left rule), with no
//! cracks and no doubled blending.

use crate::color::{DECODE_STEPS, ENCODE_STEPS, decode_table, encode_table, srgb_to_linear};
use crate::geometry::Prepared;
use crate::scene::{Kind, Object, Scene, Side};
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// A tile's side, in samples.
const TILE: usize = 64;
/// Sub-sample steps a screen position is snapped to.
const SUB: f64 = 16.0;
const HALF: f64 = 8.0;
/// Triangles and lines are clipped to this many viewports around the picture, so snapped coordinates stay exact.
const GUARD: f64 = 32.0;
/// Primitives per chunk of stage 2.
const CHUNK: usize = 1024;
/// Vertices per task of stage 1.
const VERTS: usize = 8192;
/// The fixed highlight of lit materials: its strength, with an exponent of 32.
const SPECULAR: f64 = 0.1;
/// How far lines and points are drawn towards the camera: this many times
/// (half their width + half a sample), in samples' sizes at their depth. A
/// stroke's depth is its centre line's, so on a surface tilted from the
/// camera one side of its width would fall behind the surface; this clears a
/// tilt of up to atan(1.5) (56°). Past that a line thins towards half its
/// width but never breaks. The cost: a line less than that far behind a
/// surface shows through it.
const BIAS: f64 = 1.5;
const W_MIN: f64 = 1e-9;
/// Depths this close (NDC z, a few steps of an `f32` near 1), plus what a triangle's depth changes over
/// [`TIE_SNAP`] of the steps its corners are snapped to, are one surface: where two objects' surfaces
/// coincide, the object later in the scene is drawn there, in every sample and from every angle, instead
/// of whichever the rounding of each sample favours (z-fighting).
const TIE: f64 = 4.0e-7;
/// Two triangles in one plane have their corners snapped apart by up to half a step each, along x and y.
const TIE_SNAP: f64 = 1.5;
/// No object's surface is at a sample.
const NOBODY: u32 = u32::MAX;
/// How far towards the camera a probe is tested, in pixels' sizes at its depth: a point on a surface
/// tilted from the camera is still in front of it a pixel or two away.
const PROBE_BIAS: f64 = 2.25;
/// Where a probe is tested, in pixels from its point: its own place and four round it.
const TAPS: [(f64, f64); 5] = [(0.0, 0.0), (-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)];

const O_NEAR: u8 = 1;
const O_W: u8 = 2;
const O_L: u8 = 4;
const O_R: u8 = 8;
const O_B: u8 = 16;
const O_T: u8 = 32;
const O_BAD: u8 = 64;
const PLANES: [u8; 6] = [O_NEAR, O_W, O_L, O_R, O_B, O_T];

type M4 = [f64; 16];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut o = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
        }
    }
    o
}

/// The camera's place in the world: where the view matrix sends to the origin.
fn eye(v: &M4) -> [f64; 3] {
    // The view matrix is a rotation and a translation (Three.js's cameras): eye = −Rᵀ t.
    let t = [v[12], v[13], v[14]];
    let e = [
        -(v[0] * t[0] + v[1] * t[1] + v[2] * t[2]),
        -(v[4] * t[0] + v[5] * t[1] + v[6] * t[2]),
        -(v[8] * t[0] + v[9] * t[1] + v[10] * t[2]),
    ];
    if e.iter().all(|x| x.is_finite()) { e } else { [0.0; 3] }
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 && l.is_finite() { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0; 3] }
}

fn clamp01(v: f64) -> f64 {
    if !(v > 0.0) {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// A scene's view and projection as one matrix (world to clip space).
pub(crate) fn view_projection(scene: &Scene) -> M4 {
    mul(&scene.projection, &scene.view)
}

/// What a frame's every stage reads.
struct Frame {
    sw: usize,
    sh: usize,
    ss: usize,
    tiles_x: usize,
    tiles_y: usize,
    vp: M4,
    view: M4,
    proj: M4,
    persp: bool,
    cam: [f64; 3],
    /// Towards the viewer, for an orthographic camera.
    toward: [f64; 3],
    ambient: [f64; 3],
    ground: Option<[f64; 3]>,
    lights: Vec<([f64; 3], [f64; 3])>,
    /// Premultiplied linear light.
    bg: [f32; 4],
    /// Samples per drawing unit.
    spu: f64,
    /// The viewport's height in drawing units.
    units_h: f64,
    bias: f64,
    encode: &'static [u8],
    decode: &'static [f64],
}

/// A vertex in the world, in clip space and on the screen.
#[derive(Clone, Copy, Default)]
struct Vert {
    c: [f64; 4],
    w: [f64; 3],
    n: [f64; 3],
    col: [f64; 3],
    /// Screen position in 1/16 samples (whole numbers), depth (NDC z) and 1/w; set unless behind the near plane.
    x: f64,
    y: f64,
    z: f64,
    iw: f64,
    out: u8,
}

fn plane(c: &[f64; 4], bit: u8) -> f64 {
    match bit {
        O_NEAR => c[2] + c[3],
        O_W => c[3] - W_MIN,
        O_L => c[0] + GUARD * c[3],
        O_R => GUARD * c[3] - c[0],
        O_B => c[1] + GUARD * c[3],
        _ => GUARD * c[3] - c[1],
    }
}

impl Vert {
    fn project(&mut self, fr: &Frame) {
        let c = self.c;
        let iw = 1.0 / c[3];
        self.iw = iw;
        self.x = ((c[0] * iw * 0.5 + 0.5) * fr.sw as f64 * SUB + 0.5).floor();
        self.y = ((0.5 - c[1] * iw * 0.5) * fr.sh as f64 * SUB + 0.5).floor();
        self.z = c[2] * iw;
    }

    fn classify(&mut self, fr: &Frame) {
        let c = self.c;
        if !(c[0].is_finite() && c[1].is_finite() && c[2].is_finite() && c[3].is_finite()) {
            self.out = O_BAD;
            return;
        }
        let mut out = 0;
        for bit in PLANES {
            if plane(&c, bit) < 0.0 {
                out |= bit;
            }
        }
        self.out = out;
        if out & (O_NEAR | O_W) == 0 {
            self.project(fr);
        }
    }
}

/// The point where the edge from `a` (inside a plane, at distance `da`) to `b` (outside, `db`) crosses it.
/// Always computed from the inside end, so two triangles that share the edge get the same point.
fn cut(a: &Vert, b: &Vert, da: f64, db: f64) -> Vert {
    let t = da / (da - db);
    let mut v = Vert::default();
    for k in 0..4 {
        v.c[k] = a.c[k] + (b.c[k] - a.c[k]) * t;
    }
    for k in 0..3 {
        v.w[k] = a.w[k] + (b.w[k] - a.w[k]) * t;
        v.n[k] = a.n[k] + (b.n[k] - a.n[k]) * t;
        v.col[k] = a.col[k] + (b.col[k] - a.col[k]) * t;
    }
    v
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Unlit,
    Lit,
    Normal,
}

enum Source<'a> {
    Tris(&'a [[u32; 3]], Option<Vec<u32>>),
    /// Segments; with a dash on a polyline, the length along it at each of its points.
    Segs(&'a [[u32; 2]], Option<Vec<f64>>),
    Points(&'a [u32]),
}

impl Source<'_> {
    fn len(&self) -> usize {
        match self {
            Source::Tris(t, _) => t.len(),
            Source::Segs(s, _) => s.len(),
            Source::Points(p) => p.len(),
        }
    }
}

/// One object of the frame, with its vertices transformed.
struct Drawn<'a> {
    verts: Vec<Vert>,
    src: Source<'a>,
    /// Linear light.
    base: [f64; 3],
    opacity: f64,
    mode: Mode,
    flat: bool,
    vcol: bool,
    side: Side,
    /// The world matrix mirrors: front faces are the clockwise ones.
    flip: bool,
    depth_test: bool,
    depth_write: bool,
    /// Lines: half the width, in samples.
    hw: f64,
    dash: Option<(f64, f64)>,
    /// Points: the diameter in drawing units, and whether distance shrinks it.
    size: f64,
    attenuate: bool,
    /// Its place among the scene's objects: which of two coincident surfaces is drawn.
    index: u32,
}

struct Tri {
    v: [u32; 3],
    back: bool,
}

struct Line {
    x0: f64,
    y0: f64,
    z0: f64,
    iw0: f64,
    x1: f64,
    y1: f64,
    z1: f64,
    iw1: f64,
    d0: f64,
    d1: f64,
    c0: [f64; 3],
    c1: [f64; 3],
}

struct Point {
    x: f64,
    y: f64,
    z: f64,
    r: f64,
    c: [f64; 3],
}

enum Prims {
    Tris(Vec<Tri>),
    Lines(Vec<Line>),
    Points(Vec<Point>),
}

/// A chunk of one object's primitives, ready for the tiles.
struct Chunk {
    obj: usize,
    prims: Prims,
    /// Vertices made by clipping; a triangle's index past the object's vertices names one.
    extras: Vec<Vert>,
    /// Per tile, the range of `items` (primitive indices, in order) that touch it.
    offsets: Vec<u32>,
    items: Vec<u32>,
}

/// Stable counting sort of (tile, primitive) pairs by tile.
fn bins(pairs: &[(u32, u32)], tiles: usize) -> (Vec<u32>, Vec<u32>) {
    let mut offsets = vec![0u32; tiles + 1];
    for &(t, _) in pairs {
        offsets[t as usize + 1] += 1;
    }
    for i in 0..tiles {
        offsets[i + 1] += offsets[i];
    }
    let mut next = offsets.clone();
    let mut items = vec![0u32; pairs.len()];
    for &(t, p) in pairs {
        items[next[t as usize] as usize] = p;
        next[t as usize] += 1;
    }
    (offsets, items)
}

struct TileBuf {
    /// Premultiplied linear light and alpha, four per sample.
    color: Vec<f32>,
    depth: Vec<f32>,
    /// The object whose surface wrote each sample's depth ([`NOBODY`]: none, or a line or point).
    owner: Vec<u32>,
}

thread_local! {
    static BUF: RefCell<TileBuf> = RefCell::new(TileBuf { color: vec![0.0; TILE * TILE * 4], depth: vec![1.0; TILE * TILE], owner: vec![NOBODY; TILE * TILE] });
}

/// A tile's samples: `x0..x1`, `y0..y1`.
struct Tile {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

/// The picture, and for each of `probes` (points of the world) how much of it can be seen: the share of
/// its taps with no surface in front of them, 0 to 1 (1 for a point off the picture or behind the camera,
/// where nothing is drawn over it).
pub(crate) fn render(
    scene: &Scene,
    cache: &HashMap<String, Arc<Prepared>>,
    width: usize,
    height: usize,
    ss: usize,
    probes: &[crate::Probe],
) -> (Vec<u8>, Vec<f32>) {
    let mut data = vec![0u8; width * height * 4];
    if width == 0 || height == 0 {
        return (data, vec![1.0; probes.len()]);
    }
    let (sw, sh) = (width * ss, height * ss);
    let proj = scene.projection;
    let bg = match scene.background {
        Some(c) if c.iter().all(|v| v.is_finite()) => {
            let a = clamp01(c[3]);
            [(srgb_to_linear(c[0]) * a) as f32, (srgb_to_linear(c[1]) * a) as f32, (srgb_to_linear(c[2]) * a) as f32, a as f32]
        }
        _ => [0.0; 4],
    };
    let spu = if scene.w > 0.0 && scene.w.is_finite() { sw as f64 / scene.w } else { ss as f64 };
    let bias = BIAS * 2.0 / (proj[5].abs() * sh as f64);
    let fr = Frame {
        sw,
        sh,
        ss,
        tiles_x: sw.div_ceil(TILE),
        tiles_y: sh.div_ceil(TILE),
        vp: mul(&proj, &scene.view),
        view: scene.view,
        proj,
        persp: proj[11] != 0.0,
        cam: eye(&scene.view),
        toward: normalize([scene.view[2], scene.view[6], scene.view[10]]),
        ambient: scene.ambient,
        ground: scene.ground,
        lights: scene
            .lights
            .iter()
            .map(|l| (normalize(l.direction), l.color))
            .filter(|(d, c)| d.iter().any(|&x| x != 0.0) && c.iter().all(|x| x.is_finite()))
            .collect(),
        bg,
        spu,
        units_h: if scene.h > 0.0 && scene.h.is_finite() { scene.h } else { sh as f64 / spu },
        bias: if bias.is_finite() { bias } else { 0.0 },
        encode: encode_table(),
        decode: decode_table(),
    };

    // The order objects are drawn in: opaque ones by `order`, meshes before
    // lines and points (whose soft edges blend over what's behind), near to
    // far; then transparent ones by `order`, far to near.
    struct Slot<'a> {
        o: &'a Object,
        prep: &'a Prepared,
        blend: bool,
        class: u8,
        depth: f64,
        order: f64,
        index: usize,
    }
    let mut slots: Vec<Slot> = Vec::new();
    for (index, o) in scene.objects.iter().enumerate() {
        let Some(prep) = cache.get(&o.geometry) else { continue };
        if o.kind == Kind::Unknown || !(o.opacity > 0.0) || !o.matrix.iter().all(|v| v.is_finite()) {
            continue;
        }
        let m = &o.matrix;
        let c = prep.center;
        let w = [
            m[0] * c[0] + m[4] * c[1] + m[8] * c[2] + m[12],
            m[1] * c[0] + m[5] * c[1] + m[9] * c[2] + m[13],
            m[2] * c[0] + m[6] * c[1] + m[10] * c[2] + m[14],
        ];
        let row = if fr.persp { 3 } else { 2 };
        let depth = fr.vp[row] * w[0] + fr.vp[4 + row] * w[1] + fr.vp[8 + row] * w[2] + fr.vp[12 + row];
        let lines = o.kind != Kind::Mesh || o.wireframe;
        slots.push(Slot {
            o,
            prep,
            blend: o.opacity < 1.0,
            class: lines as u8,
            depth: if depth.is_finite() { depth } else { 0.0 },
            order: if o.order.is_finite() { o.order } else { 0.0 },
            index,
        });
    }
    // (Both are finite: `partial_cmp` orders them, with −0 equal to 0 as the browser's comparison has it.)
    let cmp = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal);
    slots.sort_by(|a, b| {
        a.blend
            .cmp(&b.blend)
            .then(cmp(a.order, b.order))
            .then(if a.blend { std::cmp::Ordering::Equal } else { a.class.cmp(&b.class) })
            .then(if a.blend { cmp(b.depth, a.depth) } else { cmp(a.depth, b.depth) })
            .then(a.index.cmp(&b.index))
    });

    let drawn: Vec<Drawn> = slots.par_iter().map(|s| draw_object(&fr, s.o, s.prep, s.index as u32)).collect();
    let mut jobs: Vec<(usize, Range<usize>)> = Vec::new();
    for (i, d) in drawn.iter().enumerate() {
        let n = d.src.len();
        let mut at = 0;
        while at < n {
            let end = (at + CHUNK).min(n);
            jobs.push((i, at..end));
            at = end;
        }
    }
    let chunks: Vec<Chunk> = jobs.par_iter().map(|(i, range)| chunk(&fr, &drawn[*i], *i, range.clone())).collect();

    // Each probe's taps, by the tile they fall in: (tile, sample in the tile, probe, the depth tested).
    let mut taps: Vec<(u32, u32, u32, f32)> = Vec::new();
    for (n, probe) in probes.iter().enumerate() {
        let p = probe.point;
        let c: Vec<f64> = (0..4).map(|r| fr.vp[r] * p[0] + fr.vp[4 + r] * p[1] + fr.vp[8 + r] * p[2] + fr.vp[12 + r]).collect();
        if !c.iter().all(|v| v.is_finite()) || !(c[3] > W_MIN) {
            continue;
        }
        let iw = 1.0 / c[3];
        let lift = fr.bias / BIAS * PROBE_BIAS * ss as f64;
        let z = c[2] * iw + lift * if fr.persp { fr.proj[14] * iw } else { fr.proj[10] };
        let (x, y) = ((c[0] * iw * 0.5 + 0.5) * sw as f64, (0.5 - c[1] * iw * 0.5) * sh as f64);
        for (dx, dy) in TAPS {
            let (sx, sy) = ((x + dx * ss as f64).floor(), (y + dy * ss as f64).floor());
            if sx >= 0.0 && sy >= 0.0 && sx < sw as f64 && sy < sh as f64 && z.is_finite() {
                let (sx, sy) = (sx as usize, sy as usize);
                taps.push(((sy / TILE * fr.tiles_x + sx / TILE) as u32, (sy % TILE * TILE + sx % TILE) as u32, n as u32, z as f32));
            }
        }
    }
    taps.sort_unstable_by_key(|t| t.0);
    let taps_of = |t: usize| -> &[(u32, u32, u32, f32)] {
        let from = taps.partition_point(|tap| (tap.0 as usize) < t);
        &taps[from..from + taps[from..].partition_point(|tap| tap.0 as usize == t)]
    };

    let tile_px = TILE / ss;
    let clear = bg[3] > 0.0;
    // (Per band of tiles: the probes whose taps were covered there.)
    let covered: Vec<Vec<u32>> = data
        .par_chunks_mut(width * 4 * tile_px)
        .enumerate()
        .map(|(ty, band)| {
            let tiles: Vec<(Option<Vec<u8>>, Vec<u32>)> = (0..fr.tiles_x)
                .into_par_iter()
                .map(|tx| {
                    let t = ty * fr.tiles_x + tx;
                    if !clear && chunks.iter().all(|c| c.offsets[t] == c.offsets[t + 1]) {
                        return (None, Vec::new());
                    }
                    let tile = Tile {
                        x0: (tx * TILE) as i64,
                        y0: (ty * TILE) as i64,
                        x1: ((tx + 1) * TILE).min(sw) as i64,
                        y1: ((ty + 1) * TILE).min(sh) as i64,
                    };
                    BUF.with(|b| {
                        let buf = &mut *b.borrow_mut();
                        for px in buf.color.chunks_exact_mut(4) {
                            px.copy_from_slice(&fr.bg);
                        }
                        buf.depth.fill(1.0);
                        buf.owner.fill(NOBODY);
                        for c in &chunks {
                            let d = &drawn[c.obj];
                            for &p in &c.items[c.offsets[t] as usize..c.offsets[t + 1] as usize] {
                                match &c.prims {
                                    Prims::Tris(v) => raster_tri(&fr, d, c, &v[p as usize], &tile, buf),
                                    Prims::Lines(v) => raster_line(d, &v[p as usize], &tile, buf),
                                    Prims::Points(v) => raster_point(d, &v[p as usize], &tile, buf),
                                }
                            }
                        }
                        // A tap is covered where a surface is nearer than the probe, unless it is of an object the probe is inside.
                        let hidden: Vec<u32> = taps_of(t)
                            .iter()
                            .filter(|tap| {
                                !(tap.3 <= buf.depth[tap.1 as usize]) && !probes[tap.2 as usize].inside.contains(&buf.owner[tap.1 as usize])
                            })
                            .map(|tap| tap.2)
                            .collect();
                        (Some(resolve(&fr, &tile, buf)), hidden)
                    })
                })
                .collect();
            let mut hidden = Vec::new();
            for (tx, (px, covered)) in tiles.iter().enumerate() {
                hidden.extend_from_slice(covered);
                let Some(px) = px else { continue };
                let w = px.len() / 4 / (band.len() / (width * 4));
                for (row, line) in band.chunks_exact_mut(width * 4).enumerate() {
                    line[tx * tile_px * 4..tx * tile_px * 4 + w * 4].copy_from_slice(&px[row * w * 4..(row + 1) * w * 4]);
                }
            }
            hidden
        })
        .collect();
    let mut seen = vec![TAPS.len() as f32; probes.len()];
    for n in covered.iter().flatten() {
        seen[*n as usize] -= 1.0;
    }
    for v in &mut seen {
        *v /= TAPS.len() as f32;
    }
    (data, seen)
}

// ---------- stage 1: an object's vertices ----------

fn draw_object<'a>(fr: &Frame, o: &'a Object, prep: &'a Prepared, index: u32) -> Drawn<'a> {
    let m = o.matrix;
    let wire = o.kind == Kind::Mesh && o.wireframe;
    let mesh = o.kind == Kind::Mesh && !o.wireframe;
    let mode = if !mesh {
        Mode::Unlit
    } else if o.normal_colors {
        Mode::Normal
    } else if o.lit {
        Mode::Lit
    } else {
        Mode::Unlit
    };
    let flat = mesh && o.flat;
    let colors = if o.vertex_colors { prep.colors.as_deref() } else { None };
    let normals = if mode != Mode::Unlit && !flat { Some(prep.normals()) } else { None };
    // Normals turn by the inverse transpose: the cofactors, signed by the determinant.
    let (a, b, c, d, e, f, g, h, i) = (m[0], m[4], m[8], m[1], m[5], m[9], m[2], m[6], m[10]);
    let mut nm = [
        e * i - f * h,
        f * g - d * i,
        d * h - e * g,
        c * h - b * i,
        a * i - c * g,
        b * g - a * h,
        b * f - c * e,
        c * d - a * f,
        a * e - b * d,
    ];
    let det = a * nm[0] + b * nm[1] + c * nm[2];
    if det < 0.0 {
        for v in &mut nm {
            *v = -*v;
        }
    }
    let vp = &fr.vp;
    let one = |k: usize| -> Vert {
        let p = prep.pos[k];
        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
        let w = [m[0] * x + m[4] * y + m[8] * z + m[12], m[1] * x + m[5] * y + m[9] * z + m[13], m[2] * x + m[6] * y + m[10] * z + m[14]];
        let mut v = Vert { w, ..Vert::default() };
        for r in 0..4 {
            v.c[r] = vp[r] * w[0] + vp[4 + r] * w[1] + vp[8 + r] * w[2] + vp[12 + r];
        }
        if let Some(n) = normals {
            let n = n[k];
            let (x, y, z) = (n[0] as f64, n[1] as f64, n[2] as f64);
            v.n = normalize([nm[0] * x + nm[1] * y + nm[2] * z, nm[3] * x + nm[4] * y + nm[5] * z, nm[6] * x + nm[7] * y + nm[8] * z]);
        }
        if let Some(c) = colors {
            let c = c[k];
            v.col = [c[0] as f64, c[1] as f64, c[2] as f64];
        }
        v.classify(fr);
        v
    };
    let n = prep.pos.len();
    let verts: Vec<Vert> =
        if n > VERTS * 2 { (0..n).into_par_iter().with_min_len(VERTS).map(one).collect() } else { (0..n).map(one).collect() };

    let blend = o.opacity < 1.0;
    let dash = o
        .dash
        .filter(|d| !mesh && d[0] > 0.0 && d[1] >= 0.0 && d[0].is_finite() && d[1].is_finite() && d[0] + d[1] > 0.0)
        .map(|d| (d[0], d[1]));
    let src = match o.kind {
        Kind::Mesh if wire => Source::Segs(prep.edges(), None),
        Kind::Mesh => {
            let tris = prep.tris();
            // Blended triangles go far to near, by the depth of their middles.
            let order = blend.then(|| {
                let key: Vec<f64> = tris
                    .iter()
                    .map(|t| {
                        let k = if fr.persp { 3 } else { 2 };
                        let s = verts[t[0] as usize].c[k] + verts[t[1] as usize].c[k] + verts[t[2] as usize].c[k];
                        if s.is_finite() { s } else { 0.0 }
                    })
                    .collect();
                let mut order: Vec<u32> = (0..tris.len() as u32).collect();
                order.par_sort_unstable_by(|&i, &j| {
                    key[j as usize].partial_cmp(&key[i as usize]).unwrap_or(std::cmp::Ordering::Equal).then(i.cmp(&j))
                });
                order
            });
            Source::Tris(tris, order)
        }
        Kind::Lines => {
            let segs = prep.strip();
            let dist = dash.map(|_| {
                let mut at = 0.0;
                let mut out = Vec::with_capacity(segs.len() + 1);
                out.push(0.0);
                for s in segs {
                    if let (Some(a), Some(b)) = (verts.get(s[0] as usize), verts.get(s[1] as usize)) {
                        let l = ((b.w[0] - a.w[0]) * (b.w[0] - a.w[0])
                            + (b.w[1] - a.w[1]) * (b.w[1] - a.w[1])
                            + (b.w[2] - a.w[2]) * (b.w[2] - a.w[2]))
                            .sqrt();
                        if l.is_finite() {
                            at += l;
                        }
                    }
                    out.push(at);
                }
                out
            });
            Source::Segs(segs, dist)
        }
        Kind::Segments => Source::Segs(prep.pairs(), None),
        _ => Source::Points(prep.points()),
    };
    let width = if o.width.is_finite() { o.width.max(0.0) } else { 1.0 };
    Drawn {
        verts,
        src,
        base: [srgb_to_linear(o.color[0]), srgb_to_linear(o.color[1]), srgb_to_linear(o.color[2])],
        opacity: clamp01(o.opacity),
        mode,
        flat,
        vcol: colors.is_some(),
        side: o.side,
        flip: det < 0.0,
        depth_test: o.depth_test,
        depth_write: o.depth_write && !blend,
        hw: width * fr.spu / 2.0,
        dash,
        size: if o.size.is_finite() { o.size.max(0.0) } else { 1.0 },
        attenuate: o.size_attenuation && fr.persp,
        index,
    }
}

// ---------- stage 2: a chunk of primitives ----------

fn chunk(fr: &Frame, d: &Drawn, obj: usize, range: Range<usize>) -> Chunk {
    let tiles = fr.tiles_x * fr.tiles_y;
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut extras: Vec<Vert> = Vec::new();
    let prims = match &d.src {
        Source::Tris(tris, order) => {
            let mut out: Vec<Tri> = Vec::with_capacity(range.len());
            let (mut poly, mut tmp): (Vec<Vert>, Vec<Vert>) = (Vec::new(), Vec::new());
            let n = d.verts.len() as u32;
            for k in range {
                let t = match order {
                    Some(o) => tris[o[k] as usize],
                    None => tris[k],
                };
                let (a, b, c) = (&d.verts[t[0] as usize], &d.verts[t[1] as usize], &d.verts[t[2] as usize]);
                let any = a.out | b.out | c.out;
                if any & O_BAD != 0 || a.out & b.out & c.out != 0 {
                    continue;
                }
                if any == 0 {
                    emit_tri(fr, d, t, a, b, c, &mut out, &mut pairs);
                    continue;
                }
                poly.clear();
                poly.extend([*a, *b, *c]);
                for bit in PLANES {
                    if any & bit == 0 {
                        continue;
                    }
                    tmp.clear();
                    for i in 0..poly.len() {
                        let (p, q) = (&poly[i], &poly[(i + 1) % poly.len()]);
                        let (dp, dq) = (plane(&p.c, bit), plane(&q.c, bit));
                        if dp >= 0.0 {
                            tmp.push(*p);
                        }
                        if (dp >= 0.0) != (dq >= 0.0) {
                            tmp.push(if dp >= 0.0 { cut(p, q, dp, dq) } else { cut(q, p, dq, dp) });
                        }
                    }
                    std::mem::swap(&mut poly, &mut tmp);
                    if poly.len() < 3 {
                        break;
                    }
                }
                if poly.len() < 3 || poly.iter().any(|v| !(v.c[3] > 0.0) || !v.c.iter().all(|x| x.is_finite())) {
                    continue;
                }
                for v in &mut poly {
                    v.project(fr);
                }
                let base = n + extras.len() as u32;
                for i in 1..poly.len() - 1 {
                    emit_tri(fr, d, [base, base + i as u32, base + i as u32 + 1], &poly[0], &poly[i], &poly[i + 1], &mut out, &mut pairs);
                }
                extras.extend_from_slice(&poly);
            }
            Prims::Tris(out)
        }
        Source::Segs(segs, dist) => {
            let mut out: Vec<Line> = Vec::with_capacity(range.len());
            let r = d.hw + 0.5;
            let lift = fr.bias * (0.5 + d.hw.min(4.0 * fr.ss as f64));
            for k in range {
                let s = segs[k];
                let (Some(a), Some(b)) = (d.verts.get(s[0] as usize), d.verts.get(s[1] as usize)) else { continue };
                let any = a.out | b.out;
                if any & O_BAD != 0 || a.out & b.out != 0 {
                    continue;
                }
                let (mut t0, mut t1) = (0.0f64, 1.0f64);
                if any != 0 {
                    for bit in PLANES {
                        if any & bit == 0 {
                            continue;
                        }
                        let (da, db) = (plane(&a.c, bit), plane(&b.c, bit));
                        if da < 0.0 {
                            t0 = t0.max(da / (da - db));
                        } else if db < 0.0 {
                            t1 = t1.min(da / (da - db));
                        }
                    }
                    if !(t0 < t1) {
                        continue;
                    }
                }
                let (da, db) = match dist {
                    Some(v) => (v[k], v[k + 1]),
                    None if d.dash.is_some() => (
                        0.0,
                        ((b.w[0] - a.w[0]) * (b.w[0] - a.w[0])
                            + (b.w[1] - a.w[1]) * (b.w[1] - a.w[1])
                            + (b.w[2] - a.w[2]) * (b.w[2] - a.w[2]))
                            .sqrt(),
                    ),
                    None => (0.0, 0.0),
                };
                let end = |t: f64| -> Option<(f64, f64, f64, f64, f64, [f64; 3])> {
                    let c = [
                        a.c[0] + (b.c[0] - a.c[0]) * t,
                        a.c[1] + (b.c[1] - a.c[1]) * t,
                        a.c[2] + (b.c[2] - a.c[2]) * t,
                        a.c[3] + (b.c[3] - a.c[3]) * t,
                    ];
                    if !(c[3] > 0.0) {
                        return None;
                    }
                    let iw = 1.0 / c[3];
                    let x = (c[0] * iw * 0.5 + 0.5) * fr.sw as f64;
                    let y = (0.5 - c[1] * iw * 0.5) * fr.sh as f64;
                    let z = (c[2] * iw + lift * if fr.persp { fr.proj[14] * iw } else { fr.proj[10] }).max(-1.0);
                    let col = if d.vcol {
                        [
                            d.base[0] * (a.col[0] + (b.col[0] - a.col[0]) * t),
                            d.base[1] * (a.col[1] + (b.col[1] - a.col[1]) * t),
                            d.base[2] * (a.col[2] + (b.col[2] - a.col[2]) * t),
                        ]
                    } else {
                        d.base
                    };
                    (x.is_finite() && y.is_finite() && z.is_finite()).then_some((x, y, z, iw, da + (db - da) * t, col))
                };
                let (Some(p), Some(q)) = (end(t0), end(t1)) else { continue };
                let line =
                    Line { x0: p.0, y0: p.1, z0: p.2, iw0: p.3, d0: p.4, c0: p.5, x1: q.0, y1: q.1, z1: q.2, iw1: q.3, d1: q.4, c1: q.5 };
                // Its tiles: those of its box whose middle is near enough to the segment.
                let Some((tx0, tx1, ty0, ty1)) =
                    tile_span(fr, line.x0.min(line.x1) - r, line.x0.max(line.x1) + r, line.y0.min(line.y1) - r, line.y0.max(line.y1) + r)
                else {
                    continue;
                };
                let reach = r + TILE as f64 * 0.7072;
                let (dx, dy) = (line.x1 - line.x0, line.y1 - line.y0);
                let len2 = dx * dx + dy * dy;
                for ty in ty0..=ty1 {
                    for tx in tx0..=tx1 {
                        let (cx, cy) = ((tx * TILE + TILE / 2) as f64, (ty * TILE + TILE / 2) as f64);
                        let mut t = if len2 > 0.0 { ((cx - line.x0) * dx + (cy - line.y0) * dy) / len2 } else { 0.0 };
                        t = clamp01(t);
                        let (ex, ey) = (cx - (line.x0 + t * dx), cy - (line.y0 + t * dy));
                        if ex * ex + ey * ey <= reach * reach {
                            pairs.push(((ty * fr.tiles_x + tx) as u32, out.len() as u32));
                        }
                    }
                }
                out.push(line);
            }
            Prims::Lines(out)
        }
        Source::Points(points) => {
            let mut out: Vec<Point> = Vec::with_capacity(range.len());
            for k in range {
                let Some(v) = d.verts.get(points[k] as usize) else { continue };
                if v.out != 0 || v.z > 1.0 {
                    continue;
                }
                let size = if d.attenuate { d.size * (fr.units_h / 2.0) * v.iw } else { d.size };
                let r = size * fr.spu / 2.0;
                if !(r > 0.0) || !r.is_finite() {
                    continue;
                }
                let lift = fr.bias * (0.5 + r.min(4.0 * fr.ss as f64));
                let z = (v.z + lift * if fr.persp { fr.proj[14] * v.iw } else { fr.proj[10] }).max(-1.0);
                let (x, y) = (v.x / SUB, v.y / SUB);
                let reach = r.max(0.5) + 0.5;
                let Some((tx0, tx1, ty0, ty1)) = tile_span(fr, x - reach, x + reach, y - reach, y + reach) else { continue };
                for ty in ty0..=ty1 {
                    for tx in tx0..=tx1 {
                        pairs.push(((ty * fr.tiles_x + tx) as u32, out.len() as u32));
                    }
                }
                out.push(Point {
                    x,
                    y,
                    z,
                    r,
                    c: if d.vcol { [d.base[0] * v.col[0], d.base[1] * v.col[1], d.base[2] * v.col[2]] } else { d.base },
                });
            }
            Prims::Points(out)
        }
    };
    let (offsets, items) = bins(&pairs, tiles);
    Chunk { obj, prims, extras, offsets, items }
}

/// The tiles a box of samples touches, if it touches the picture.
fn tile_span(fr: &Frame, x0: f64, x1: f64, y0: f64, y1: f64) -> Option<(usize, usize, usize, usize)> {
    let xa = x0.floor().max(0.0);
    let xb = x1.ceil().min(fr.sw as f64 - 1.0);
    let ya = y0.floor().max(0.0);
    let yb = y1.ceil().min(fr.sh as f64 - 1.0);
    if !(xa <= xb && ya <= yb) {
        return None;
    }
    Some((xa as usize / TILE, xb as usize / TILE, ya as usize / TILE, yb as usize / TILE))
}

/// A triangle on the screen: culled by its facing, or kept with the tiles of its box.
#[allow(clippy::too_many_arguments)]
fn emit_tri(fr: &Frame, d: &Drawn, v: [u32; 3], a: &Vert, b: &Vert, c: &Vert, out: &mut Vec<Tri>, pairs: &mut Vec<(u32, u32)>) {
    let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    // The screen's y runs down: a counter-clockwise (front) triangle has a negative area here.
    let front = (area < 0.0) != d.flip;
    match d.side {
        Side::Front | Side::Unknown if !front => return,
        Side::Back if front => return,
        _ => {}
    }
    let xa = ((a.x.min(b.x).min(c.x) - HALF) / SUB).ceil().max(0.0);
    let xb = ((a.x.max(b.x).max(c.x) - HALF) / SUB).floor().min(fr.sw as f64 - 1.0);
    let ya = ((a.y.min(b.y).min(c.y) - HALF) / SUB).ceil().max(0.0);
    let yb = ((a.y.max(b.y).max(c.y) - HALF) / SUB).floor().min(fr.sh as f64 - 1.0);
    if !(xa <= xb && ya <= yb) {
        return;
    }
    for ty in ya as usize / TILE..=yb as usize / TILE {
        for tx in xa as usize / TILE..=xb as usize / TILE {
            pairs.push(((ty * fr.tiles_x + tx) as u32, out.len() as u32));
        }
    }
    out.push(Tri { v, back: !front });
}

// ---------- stage 3: a tile ----------

/// A sample's colour from its normal, the direction to the viewer and its albedo, all in linear light.
#[inline(always)]
fn light(fr: &Frame, n: [f64; 3], v: [f64; 3], alb: [f64; 3]) -> [f64; 3] {
    let amb = match fr.ground {
        Some(g) => {
            let k = 0.5 + 0.5 * n[1];
            [g[0] + (fr.ambient[0] - g[0]) * k, g[1] + (fr.ambient[1] - g[1]) * k, g[2] + (fr.ambient[2] - g[2]) * k]
        }
        None => fr.ambient,
    };
    let mut c = [alb[0] * amb[0], alb[1] * amb[1], alb[2] * amb[2]];
    for (l, lc) in &fr.lights {
        let ndl = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
        if ndl > 0.0 {
            let h = [l[0] + v[0], l[1] + v[1], l[2] + v[2]];
            let hl = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
            let mut s = 0.0;
            if hl > 0.0 {
                let ndh = (n[0] * h[0] + n[1] * h[1] + n[2] * h[2]) / hl;
                if ndh > 0.0 {
                    let s2 = ndh * ndh;
                    let s4 = s2 * s2;
                    let s8 = s4 * s4;
                    let s16 = s8 * s8;
                    s = SPECULAR * (s16 * s16);
                }
            }
            c[0] += lc[0] * (alb[0] * ndl + s);
            c[1] += lc[1] * (alb[1] * ndl + s);
            c[2] += lc[2] * (alb[2] * ndl + s);
        }
    }
    [clamp01(c[0]), clamp01(c[1]), clamp01(c[2])]
}

#[inline(always)]
fn put(buf: &mut TileBuf, i: usize, c: [f64; 3], a: f64) {
    let px = &mut buf.color[i * 4..i * 4 + 4];
    if a >= 1.0 {
        px[0] = c[0] as f32;
        px[1] = c[1] as f32;
        px[2] = c[2] as f32;
        px[3] = 1.0;
    } else {
        let k = 1.0 - a;
        px[0] = (c[0] * a + px[0] as f64 * k) as f32;
        px[1] = (c[1] * a + px[1] as f64 * k) as f32;
        px[2] = (c[2] * a + px[2] as f64 * k) as f32;
        px[3] = (a + px[3] as f64 * k) as f32;
    }
}

fn raster_tri(fr: &Frame, d: &Drawn, ch: &Chunk, t: &Tri, tile: &Tile, buf: &mut TileBuf) {
    let n = d.verts.len();
    let get = |i: u32| if (i as usize) < n { &d.verts[i as usize] } else { &ch.extras[i as usize - n] };
    let v0 = get(t.v[0]);
    let (mut v1, mut v2) = (get(t.v[1]), get(t.v[2]));
    // One normal for the triangle, turned to the viewer.
    let mut face = [0.0; 3];
    if d.flat && d.mode != Mode::Unlit {
        let (u, v) = ([v1.w[0] - v0.w[0], v1.w[1] - v0.w[1], v1.w[2] - v0.w[2]], [v2.w[0] - v0.w[0], v2.w[1] - v0.w[1], v2.w[2] - v0.w[2]]);
        face = normalize([u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]);
        if d.flip != t.back {
            face = [-face[0], -face[1], -face[2]];
        }
    }
    let mut area = (v1.x - v0.x) * (v2.y - v0.y) - (v2.x - v0.x) * (v1.y - v0.y);
    if area < 0.0 {
        std::mem::swap(&mut v1, &mut v2);
        area = -area;
    }
    let xmin = (((v0.x.min(v1.x).min(v2.x) - HALF) / SUB).ceil() as i64).max(tile.x0);
    let xmax = (((v0.x.max(v1.x).max(v2.x) - HALF) / SUB).floor() as i64).min(tile.x1 - 1);
    let ymin = (((v0.y.min(v1.y).min(v2.y) - HALF) / SUB).ceil() as i64).max(tile.y0);
    let ymax = (((v0.y.max(v1.y).max(v2.y) - HALF) / SUB).floor() as i64).min(tile.y1 - 1);
    if xmin > xmax || ymin > ymax {
        return;
    }
    // Edge functions E = a·X + b·Y + c over sample centres (X = 16x + 8), positive inside; e0 is v0's weight.
    let (a0, b0) = (v1.y - v2.y, v2.x - v1.x);
    let (a1, b1) = (v2.y - v0.y, v0.x - v2.x);
    let (a2, b2) = (v0.y - v1.y, v1.x - v0.x);
    let c0 = -(a0 * v1.x + b0 * v1.y);
    let c1 = -(a1 * v2.x + b1 * v2.y);
    let c2 = -(a2 * v0.x + b2 * v0.y);
    // A sample exactly on an edge belongs to the triangle whose left or top edge it is.
    let t0 = if a0 > 0.0 || (a0 == 0.0 && b0 > 0.0) { 0.0 } else { 1.0 };
    let t1 = if a1 > 0.0 || (a1 == 0.0 && b1 > 0.0) { 0.0 } else { 1.0 };
    let t2 = if a2 > 0.0 || (a2 == 0.0 && b2 > 0.0) { 0.0 } else { 1.0 };
    let (xl, xr, yt, yb) = (xmin as f64 * SUB + HALF, xmax as f64 * SUB + HALF, ymin as f64 * SUB + HALF, ymax as f64 * SUB + HALF);
    // No sample of this tile is inside an edge whose best corner is outside it.
    if a0 * (if a0 > 0.0 { xr } else { xl }) + b0 * (if b0 > 0.0 { yb } else { yt }) + c0 < t0
        || a1 * (if a1 > 0.0 { xr } else { xl }) + b1 * (if b1 > 0.0 { yb } else { yt }) + c1 < t1
        || a2 * (if a2 > 0.0 { xr } else { xl }) + b2 * (if b2 > 0.0 { yb } else { yt }) + c2 < t2
    {
        return;
    }
    let inv = 1.0 / area;
    // How close another object's depth must be to count as this surface (`TIE`).
    let tie =
        (TIE + TIE_SNAP * (((a0 * v0.z + a1 * v1.z + a2 * v2.z) * inv).abs() + ((b0 * v0.z + b1 * v1.z + b2 * v2.z) * inv).abs())) as f32;
    let tie = if tie.is_finite() { tie } else { TIE as f32 };
    let (s0, s1, s2) = (a0 * SUB, a1 * SUB, a2 * SUB);
    let sign = if t.back { -1.0 } else { 1.0 };
    let view = &fr.view;
    for y in ymin..=ymax {
        let py = y as f64 * SUB + HALF;
        let mut e0 = a0 * xl + b0 * py + c0;
        let mut e1 = a1 * xl + b1 * py + c1;
        let mut e2 = a2 * xl + b2 * py + c2;
        let row = (y - tile.y0) as usize * TILE;
        for x in xmin..=xmax {
            let (f0, f1, f2) = (e0, e1, e2);
            e0 += s0;
            e1 += s1;
            e2 += s2;
            if !(f0 >= t0 && f1 >= t1 && f2 >= t2) {
                continue;
            }
            let (l0, l1, l2) = (f0 * inv, f1 * inv, f2 * inv);
            let z = l0 * v0.z + l1 * v1.z + l2 * v2.z;
            let i = row + (x - tile.x0) as usize;
            if !(z <= 1.0) {
                continue;
            }
            if d.depth_test {
                let (zf, at, owner) = (z as f32, buf.depth[i], buf.owner[i]);
                // Another object's surface lying in this one: the later of the two in the scene is drawn.
                let tied = d.depth_write && owner != NOBODY && owner != d.index && (zf - at).abs() <= tie;
                if if tied { owner > d.index } else { !(zf <= at) } {
                    continue;
                }
            }
            // Perspective-correct weights.
            let (p0, p1, p2) = (l0 * v0.iw, l1 * v1.iw, l2 * v2.iw);
            let r = 1.0 / (p0 + p1 + p2);
            let (w0, w1, w2) = (p0 * r, p1 * r, p2 * r);
            let mut alb = d.base;
            if d.vcol {
                alb[0] *= w0 * v0.col[0] + w1 * v1.col[0] + w2 * v2.col[0];
                alb[1] *= w0 * v0.col[1] + w1 * v1.col[1] + w2 * v2.col[1];
                alb[2] *= w0 * v0.col[2] + w1 * v1.col[2] + w2 * v2.col[2];
            }
            let rgb = if d.mode == Mode::Unlit {
                [clamp01(alb[0]), clamp01(alb[1]), clamp01(alb[2])]
            } else {
                let nrm = if d.flat {
                    face
                } else {
                    let n = normalize([
                        w0 * v0.n[0] + w1 * v1.n[0] + w2 * v2.n[0],
                        w0 * v0.n[1] + w1 * v1.n[1] + w2 * v2.n[1],
                        w0 * v0.n[2] + w1 * v1.n[2] + w2 * v2.n[2],
                    ]);
                    [n[0] * sign, n[1] * sign, n[2] * sign]
                };
                if d.mode == Mode::Normal {
                    // Three.js's MeshNormalMaterial: the view-space normal, packed to 0–1, as the display's colour.
                    let nv = [
                        view[0] * nrm[0] + view[4] * nrm[1] + view[8] * nrm[2],
                        view[1] * nrm[0] + view[5] * nrm[1] + view[9] * nrm[2],
                        view[2] * nrm[0] + view[6] * nrm[1] + view[10] * nrm[2],
                    ];
                    let lin = |v: f64| fr.decode[(clamp01(v * 0.5 + 0.5) * DECODE_STEPS as f64 + 0.5) as usize];
                    [lin(nv[0]), lin(nv[1]), lin(nv[2])]
                } else {
                    let to = if fr.persp {
                        normalize([
                            fr.cam[0] - (w0 * v0.w[0] + w1 * v1.w[0] + w2 * v2.w[0]),
                            fr.cam[1] - (w0 * v0.w[1] + w1 * v1.w[1] + w2 * v2.w[1]),
                            fr.cam[2] - (w0 * v0.w[2] + w1 * v1.w[2] + w2 * v2.w[2]),
                        ])
                    } else {
                        fr.toward
                    };
                    light(fr, nrm, to, alb)
                }
            };
            put(buf, i, rgb, d.opacity);
            if d.depth_write {
                buf.depth[i] = z as f32;
                buf.owner[i] = d.index;
            }
        }
    }
}

fn raster_line(d: &Drawn, l: &Line, tile: &Tile, buf: &mut TileBuf) {
    let hw = d.hw;
    let r = hw + 0.5;
    let (dx, dy) = (l.x1 - l.x0, l.y1 - l.y0);
    let len2 = dx * dx + dy * dy;
    let len = len2.sqrt();
    let ymin = ((l.y0.min(l.y1) - r).floor() as i64).max(tile.y0);
    let ymax = ((l.y0.max(l.y1) + r).ceil() as i64).min(tile.y1 - 1);
    let xlo = ((l.x0.min(l.x1) - r).floor() as i64).max(tile.x0);
    let xhi = ((l.x0.max(l.x1) + r).ceil() as i64).min(tile.x1 - 1);
    for y in ymin..=ymax {
        let py = y as f64 + 0.5;
        let (mut xmin, mut xmax) = (xlo, xhi);
        if dy.abs() > 1e-9 {
            // The row's samples within r of the line through the segment.
            let m = (py - l.y0) * dx;
            let (xa, xb) = (l.x0 + (m - r * len) / dy, l.x0 + (m + r * len) / dy);
            xmin = xmin.max((xa.min(xb) - 0.5).floor() as i64);
            xmax = xmax.min((xa.max(xb) - 0.5).ceil() as i64);
        }
        let row = (y - tile.y0) as usize * TILE;
        for x in xmin..=xmax {
            let px = x as f64 + 0.5;
            let t = if len2 > 0.0 { clamp01(((px - l.x0) * dx + (py - l.y0) * dy) / len2) } else { 0.0 };
            let (ex, ey) = (px - (l.x0 + t * dx), py - (l.y0 + t * dy));
            let dist = (ex * ex + ey * ey).sqrt();
            // The part of the sample's width the stroke covers.
            let cov = hw.min(dist + 0.5) - (-hw).max(dist - 0.5);
            if !(cov > 0.0) {
                continue;
            }
            let z = l.z0 + t * (l.z1 - l.z0);
            let i = row + (x - tile.x0) as usize;
            if !(z <= 1.0) || (d.depth_test && !(z as f32 <= buf.depth[i])) {
                continue;
            }
            // Along the segment in space, not on the screen.
            let (q0, q1) = ((1.0 - t) * l.iw0, t * l.iw1);
            let tp = q1 / (q0 + q1);
            if let Some((on, off)) = d.dash {
                let at = l.d0 + tp * (l.d1 - l.d0);
                let period = on + off;
                if at - (at / period).floor() * period >= on {
                    continue;
                }
            }
            let c = if d.vcol {
                [
                    clamp01(l.c0[0] + tp * (l.c1[0] - l.c0[0])),
                    clamp01(l.c0[1] + tp * (l.c1[1] - l.c0[1])),
                    clamp01(l.c0[2] + tp * (l.c1[2] - l.c0[2])),
                ]
            } else {
                l.c0
            };
            put(buf, i, c, if cov < 1.0 { cov * d.opacity } else { d.opacity });
            if d.depth_write && cov >= 0.5 {
                buf.depth[i] = z as f32;
                buf.owner[i] = NOBODY;
            }
        }
    }
}

fn raster_point(d: &Drawn, p: &Point, tile: &Tile, buf: &mut TileBuf) {
    // A disc under a sample across is a sample-wide disc, fainter.
    let r = p.r.max(0.5);
    let faint = if p.r < 0.5 { (p.r / 0.5) * (p.r / 0.5) } else { 1.0 };
    let reach = r + 0.5;
    let ymin = ((p.y - reach).floor() as i64).max(tile.y0);
    let ymax = ((p.y + reach).ceil() as i64).min(tile.y1 - 1);
    let xmin = ((p.x - reach).floor() as i64).max(tile.x0);
    let xmax = ((p.x + reach).ceil() as i64).min(tile.x1 - 1);
    for y in ymin..=ymax {
        let ey = y as f64 + 0.5 - p.y;
        let row = (y - tile.y0) as usize * TILE;
        for x in xmin..=xmax {
            let ex = x as f64 + 0.5 - p.x;
            let cov = clamp01(reach - (ex * ex + ey * ey).sqrt());
            if !(cov > 0.0) {
                continue;
            }
            let i = row + (x - tile.x0) as usize;
            if d.depth_test && !(p.z as f32 <= buf.depth[i]) {
                continue;
            }
            put(buf, i, [clamp01(p.c[0]), clamp01(p.c[1]), clamp01(p.c[2])], cov * faint * d.opacity);
            if d.depth_write && cov >= 0.5 {
                buf.depth[i] = p.z as f32;
                buf.owner[i] = NOBODY;
            }
        }
    }
}

/// A tile's samples averaged to pixels: sRGB bytes with straight alpha.
fn resolve(fr: &Frame, tile: &Tile, buf: &TileBuf) -> Vec<u8> {
    let ss = fr.ss;
    let (w, h) = ((tile.x1 - tile.x0) as usize / ss, (tile.y1 - tile.y0) as usize / ss);
    let mut out = vec![0u8; w * h * 4];
    let inv = 1.0 / (ss * ss) as f64;
    for py in 0..h {
        for px in 0..w {
            let (mut r, mut g, mut b, mut a) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
            for sy in 0..ss {
                for sx in 0..ss {
                    let i = ((py * ss + sy) * TILE + px * ss + sx) * 4;
                    r += buf.color[i] as f64;
                    g += buf.color[i + 1] as f64;
                    b += buf.color[i + 2] as f64;
                    a += buf.color[i + 3] as f64;
                }
            }
            if !(a > 0.0) {
                continue;
            }
            let o = &mut out[(py * w + px) * 4..(py * w + px) * 4 + 4];
            o[0] = fr.encode[(clamp01(r / a) * ENCODE_STEPS as f64 + 0.5) as usize];
            o[1] = fr.encode[(clamp01(g / a) * ENCODE_STEPS as f64 + 0.5) as usize];
            o[2] = fr.encode[(clamp01(b / a) * ENCODE_STEPS as f64 + 0.5) as usize];
            o[3] = (clamp01(a * inv) * 255.0 + 0.5) as u8;
        }
    }
    out
}
