//! The `scene3d` frame shape and geometry buffers, as the figure engine writes
//! them (docs/learn-visuals.md → 3D → The frame). Every field is optional when
//! read: a missing or malformed one takes the default written beside it.

use serde::{Deserialize, Deserializer};

pub const IDENTITY: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// One `{ k: 'scene3d', … }` shape of a frame.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Scene {
    /// The viewport in the drawing's coordinates. `w` sets the scale of widths
    /// and sizes written in drawing units (pixels per unit = pixel width / `w`;
    /// 0 or missing: one unit is one pixel).
    #[serde(deserialize_with = "number")]
    pub x: f64,
    #[serde(deserialize_with = "number")]
    pub y: f64,
    #[serde(deserialize_with = "number")]
    pub w: f64,
    #[serde(deserialize_with = "number")]
    pub h: f64,
    /// Column-major, as Three.js's `matrixWorldInverse` (default: identity).
    #[serde(deserialize_with = "matrix")]
    pub view: [f64; 16],
    /// Column-major, as Three.js's `projectionMatrix` (default: identity).
    #[serde(deserialize_with = "matrix")]
    pub projection: [f64; 16],
    /// `#rrggbb[aa]` (or `#rgb[a]`) read to sRGB with straight alpha, 0–1; `None`: transparent.
    #[serde(deserialize_with = "background")]
    pub background: Option<[f64; 4]>,
    /// Linear light, 0–1 (default 0.5 grey). With `ground`, this is the sky's term.
    #[serde(deserialize_with = "ambient")]
    pub ambient: [f64; 3],
    /// A hemisphere's ground term: ambient light is then `ground` under a
    /// normal pointing down (−y) and `ambient` under one pointing up.
    #[serde(deserialize_with = "triple_or_none")]
    pub ground: Option<[f64; 3]>,
    pub lights: Vec<Light>,
    pub objects: Vec<Object>,
}

impl Default for Scene {
    fn default() -> Self {
        Scene {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            view: IDENTITY,
            projection: IDENTITY,
            background: None,
            ambient: [0.5; 3],
            ground: None,
            lights: Vec::new(),
            objects: Vec::new(),
        }
    }
}

/// A directional light.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Light {
    /// World space, towards the light (any length).
    #[serde(deserialize_with = "direction")]
    pub direction: [f64; 3],
    /// Linear light (default white).
    #[serde(deserialize_with = "white")]
    pub color: [f64; 3],
}

impl Default for Light {
    fn default() -> Self {
        Light { direction: [0.0, 1.0, 0.0], color: [1.0; 3] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Triangles: the index's triples, or the positions in threes.
    #[default]
    Mesh,
    /// One polyline through the index (or the positions in order).
    Lines,
    /// Separate segments: the index's pairs, or the positions in twos.
    Segments,
    Points,
    /// A kind this rasterizer doesn't know: the object is skipped.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Counter-clockwise triangles (Three.js's `FrontSide`).
    #[default]
    Front,
    Back,
    Double,
    #[serde(other)]
    Unknown,
}

/// One object of a scene: a geometry buffer and how it is drawn.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Object {
    /// A buffer id (`kit.buffer`); an object whose buffer isn't known is skipped.
    pub geometry: String,
    pub kind: Kind,
    /// The world matrix, column-major (default: identity).
    #[serde(deserialize_with = "matrix")]
    pub matrix: [f64; 16],
    /// sRGB, 0–1 (default white). Multiplied by the vertex colours under `vertexColors`.
    #[serde(deserialize_with = "white")]
    pub color: [f64; 3],
    /// Under 1, the object is blended after the opaque ones, back to front, without writing depth (default 1).
    #[serde(deserialize_with = "one")]
    pub opacity: f64,
    /// Meshes: lit by the scene's lights (default), or `color` as it is.
    pub lit: bool,
    /// Meshes: one normal per triangle, not per vertex.
    pub flat: bool,
    /// Meshes: Three.js's MeshNormalMaterial (the view-space normal as a colour).
    #[serde(rename = "normalColors")]
    pub normal_colors: bool,
    /// The buffer's `colors` (sRGB, 0–1, three per vertex) multiply `color`.
    #[serde(rename = "vertexColors")]
    pub vertex_colors: bool,
    pub side: Side,
    /// Meshes: their triangles' edges as lines of `width`.
    pub wireframe: bool,
    /// Lines and wireframe: the width in drawing units (default 1).
    #[serde(deserialize_with = "one")]
    pub width: f64,
    /// Points: the diameter (default 1), in drawing units; or under
    /// `sizeAttenuation` with a perspective camera, as Three.js's PointsMaterial:
    /// `size * (h / 2) / distance` drawing units.
    #[serde(deserialize_with = "one")]
    pub size: f64,
    #[serde(rename = "sizeAttenuation")]
    pub size_attenuation: bool,
    /// Lines: `[on, off]` lengths in world units along the line (Three.js's
    /// `dashSize` and `gapSize`); `None`: solid.
    #[serde(deserialize_with = "pair_or_none")]
    pub dash: Option<[f64; 2]>,
    #[serde(rename = "depthTest")]
    pub depth_test: bool,
    #[serde(rename = "depthWrite")]
    pub depth_write: bool,
    /// Three.js's `renderOrder`: lower first, within the opaque and within the transparent objects.
    #[serde(deserialize_with = "number")]
    pub order: f64,
}

impl Default for Object {
    fn default() -> Self {
        Object {
            geometry: String::new(),
            kind: Kind::Mesh,
            matrix: IDENTITY,
            color: [1.0; 3],
            opacity: 1.0,
            lit: true,
            flat: false,
            normal_colors: false,
            vertex_colors: false,
            side: Side::Front,
            wireframe: false,
            width: 1.0,
            size: 1.0,
            size_attenuation: true,
            dash: None,
            depth_test: true,
            depth_write: true,
            order: 0.0,
        }
    }
}

/// A geometry buffer, as `engine.buffer(index, id)` gives it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Geometry {
    /// `x, y, z` per vertex.
    #[serde(deserialize_with = "floats")]
    pub positions: Vec<f32>,
    #[serde(deserialize_with = "indices")]
    pub indices: Option<Vec<u32>>,
    /// `x, y, z` per vertex; `None` (or the wrong length): computed, as
    /// Three.js's `computeVertexNormals` does.
    #[serde(deserialize_with = "floats_or_none")]
    pub normals: Option<Vec<f32>>,
    /// `r, g, b` per vertex: sRGB, 0–1.
    #[serde(deserialize_with = "floats_or_none")]
    pub colors: Option<Vec<f32>>,
}

// ---------- lenient readers: JSON writes NaN and Infinity as null ----------

fn number<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(0.0))
}

fn one<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(1.0))
}

fn list<'de, D: Deserializer<'de>, const N: usize>(d: D) -> Result<Option<[f64; N]>, D::Error> {
    let v = Option::<Vec<Option<f64>>>::deserialize(d)?;
    Ok(v.and_then(|v| {
        if v.len() != N {
            return None;
        }
        let mut out = [0.0; N];
        for (o, x) in out.iter_mut().zip(v) {
            *o = x.unwrap_or(f64::NAN);
        }
        Some(out)
    }))
}

fn matrix<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; 16], D::Error> {
    Ok(list::<D, 16>(d)?.unwrap_or(IDENTITY))
}

fn white<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; 3], D::Error> {
    Ok(list::<D, 3>(d)?.unwrap_or([1.0; 3]))
}

fn ambient<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; 3], D::Error> {
    Ok(list::<D, 3>(d)?.unwrap_or([0.5; 3]))
}

fn direction<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; 3], D::Error> {
    Ok(list::<D, 3>(d)?.unwrap_or([0.0, 1.0, 0.0]))
}

fn triple_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[f64; 3]>, D::Error> {
    list::<D, 3>(d)
}

fn pair_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[f64; 2]>, D::Error> {
    list::<D, 2>(d)
}

fn background<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[f64; 4]>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.and_then(|s| parse_hex(&s)))
}

fn floats<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f32>, D::Error> {
    Ok(floats_or_none(d)?.unwrap_or_default())
}

fn floats_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<f32>>, D::Error> {
    let v = Option::<Vec<Option<f32>>>::deserialize(d)?;
    Ok(v.map(|v| v.into_iter().map(|x| x.unwrap_or(f32::NAN)).collect()))
}

fn indices<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u32>>, D::Error> {
    let v = Option::<Vec<Option<f64>>>::deserialize(d)?;
    // An index that isn't a whole number in range names no vertex: its primitive is dropped.
    Ok(v.map(|v| {
        v.into_iter()
            .map(|x| match x {
                Some(x) if x >= 0.0 && x < u32::MAX as f64 && x.fract() == 0.0 => x as u32,
                _ => u32::MAX,
            })
            .collect()
    }))
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` as sRGB with straight alpha, 0–1.
pub fn parse_hex(s: &str) -> Option<[f64; 4]> {
    let h = s.trim().strip_prefix('#')?;
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok().map(f64::from);
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| f64::from(v) / 255.0);
    match h.len() {
        3 | 4 => Some([digit(0)? / 15.0, digit(1)? / 15.0, digit(2)? / 15.0, if h.len() == 4 { digit(3)? / 15.0 } else { 1.0 }]),
        6 | 8 => Some([byte(0)?, byte(2)?, byte(4)?, if h.len() == 8 { byte(6)? } else { 1.0 }]),
        _ => None,
    }
}
