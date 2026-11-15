//! Geometry and camera matrices for tests, examples and hosts' checks. Pages
//! get theirs from the figure engine (`scene3d.js`), not from here.

use crate::scene::Geometry;

/// A view matrix (Three.js's `matrixWorldInverse`) for a camera at `eye` looking at `target`.
pub fn look_at(eye: [f64; 3], target: [f64; 3], up: [f64; 3]) -> [f64; 16] {
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { v }
    };
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let z = norm([eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]]);
    let x = norm(cross(up, z));
    let y = cross(z, x);
    [x[0], y[0], z[0], 0.0, x[1], y[1], z[1], 0.0, x[2], y[2], z[2], 0.0, -dot(x, eye), -dot(y, eye), -dot(z, eye), 1.0]
}

/// Three.js's PerspectiveCamera projection: `fov` is the vertical angle in degrees.
pub fn perspective(fov: f64, aspect: f64, near: f64, far: f64) -> [f64; 16] {
    let f = 1.0 / (fov.to_radians() / 2.0).tan();
    [
        f / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        -(far + near) / (far - near),
        -1.0,
        0.0,
        0.0,
        -2.0 * far * near / (far - near),
        0.0,
    ]
}

/// Three.js's OrthographicCamera projection.
pub fn orthographic(left: f64, right: f64, top: f64, bottom: f64, near: f64, far: f64) -> [f64; 16] {
    let (w, h, p) = (right - left, top - bottom, far - near);
    [
        2.0 / w,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / h,
        0.0,
        0.0,
        0.0,
        0.0,
        -2.0 / p,
        0.0,
        -(right + left) / w,
        -(top + bottom) / h,
        -(far + near) / p,
        1.0,
    ]
}

/// A translation, column-major.
pub fn translation(x: f64, y: f64, z: f64) -> [f64; 16] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
}

/// A box centred on the origin: 24 vertices (a normal per face) and 12 triangles.
pub fn cube(size: f32) -> Geometry {
    let h = size / 2.0;
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ];
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for (n, u, v) in faces {
        let base = (positions.len() / 3) as u32;
        for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            for k in 0..3 {
                positions.push(h * (n[k] + su * u[k] + sv * v[k]));
            }
            normals.extend(n);
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Geometry { positions, indices: Some(indices), normals: Some(normals), colors: None }
}

/// A sphere of latitude and longitude bands, with normals.
pub fn sphere(radius: f32, around: u32, down: u32) -> Geometry {
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for iy in 0..=down {
        let v = iy as f32 / down as f32;
        for ix in 0..=around {
            let u = ix as f32 / around as f32;
            let (st, ct) = (v * std::f32::consts::PI).sin_cos();
            let (sp, cp) = (u * std::f32::consts::TAU).sin_cos();
            let n = [-cp * st, ct, sp * st];
            positions.extend(n.map(|c| c * radius));
            normals.extend(n);
        }
    }
    let row = around + 1;
    for iy in 0..down {
        for ix in 0..around {
            let (a, b, c, d) = (iy * row + ix + 1, iy * row + ix, (iy + 1) * row + ix, (iy + 1) * row + ix + 1);
            if iy != 0 {
                indices.extend([a, b, d]);
            }
            if iy != down - 1 {
                indices.extend([b, c, d]);
            }
        }
    }
    Geometry { positions, indices: Some(indices), normals: Some(normals), colors: None }
}

/// A square in the plane y = 0, facing up, of `n` × `n` cells; `height(x, z)` lifts it,
/// and `color(x, z, y)` (sRGB) colours its vertices. No normals: the rasterizer computes them.
pub fn surface(size: f32, n: u32, height: impl Fn(f32, f32) -> f32, color: Option<&dyn Fn(f32, f32, f32) -> [f32; 3]>) -> Geometry {
    let (mut positions, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for iz in 0..=n {
        for ix in 0..=n {
            let (x, z) = ((ix as f32 / n as f32 - 0.5) * size, (iz as f32 / n as f32 - 0.5) * size);
            let y = height(x, z);
            positions.extend([x, y, z]);
            if let Some(c) = color {
                colors.extend(c(x, z, y));
            }
        }
    }
    let row = n + 1;
    for iz in 0..n {
        for ix in 0..n {
            let (a, b, c, d) = (iz * row + ix, iz * row + ix + 1, (iz + 1) * row + ix, (iz + 1) * row + ix + 1);
            indices.extend([a, c, b, b, c, d]);
        }
    }
    Geometry { positions, indices: Some(indices), normals: None, colors: color.map(|_| colors) }
}

/// A grid of lines in the plane y = 0 (segments), as Three.js's GridHelper.
pub fn grid(size: f32, divisions: u32) -> Geometry {
    let h = size / 2.0;
    let mut positions = Vec::new();
    for i in 0..=divisions {
        let k = -h + size * i as f32 / divisions as f32;
        positions.extend([-h, 0.0, k, h, 0.0, k, k, 0.0, -h, k, 0.0, h]);
    }
    Geometry { positions, indices: None, normals: None, colors: None }
}

/// Three segments from the origin along x, y and z, coloured red, green and blue (Three.js's AxesHelper).
pub fn axes(length: f32) -> Geometry {
    let l = length;
    Geometry {
        positions: vec![0.0, 0.0, 0.0, l, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, l, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, l],
        indices: None,
        normals: None,
        colors: Some(vec![1.0, 0.3, 0.3, 1.0, 0.3, 0.3, 0.3, 0.9, 0.4, 0.3, 0.9, 0.4, 0.35, 0.55, 1.0, 0.35, 0.55, 1.0]),
    }
}
