//! Writes a few pictures to look at:
//! `cargo run -p scene3d --release --example pictures -- <directory>`.

use scene3d::{Geometry, Quality, Renderer, Scene, shapes};
use serde_json::json;
use std::collections::HashMap;

fn png(path: &std::path::Path, image: &scene3d::Image) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create the picture"));
    let mut encoder = png::Encoder::new(file, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut w| w.write_image_data(&image.data)).expect("write the picture");
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a directory to write to"));
    std::fs::create_dir_all(&dir).expect("make the directory");
    let (w, h) = (960u32, 600u32);
    let aspect = w as f64 / h as f64;
    let lights = json!([{ "direction": [-0.5, 0.8, 0.6], "color": [0.85, 0.85, 0.85] }]);
    let bg = "#14161cff";
    let mut buffers: HashMap<&str, Geometry> = HashMap::new();
    buffers.insert("sphere", shapes::sphere(1.0, 48, 24));
    buffers.insert("cube", shapes::cube(1.0));
    buffers.insert("grid", shapes::grid(6.0, 12));
    buffers.insert("axes", shapes::axes(2.5));
    buffers.insert("floor", shapes::surface(6.0, 1, |_, _| 0.0, None));
    let scale = |x: f32, z: f32, y: f32| {
        let _ = (x, z);
        let t = (y + 0.9) / 1.8;
        [0.15 + 0.85 * t, 0.25 + 0.5 * (1.0 - (2.0 * t - 1.0).abs()), 0.95 - 0.8 * t]
    };
    buffers.insert(
        "wave",
        shapes::surface(5.0, 80, |x, z| 0.9 * (1.6 * (x * x + z * z).sqrt()).cos() * (-0.12 * (x * x + z * z)).exp(), Some(&scale)),
    );
    buffers.insert("quad", shapes::surface(3.0, 1, |_, _| 0.0, None));
    let mut pts = Vec::new();
    for i in 0..400 {
        let t = i as f32 * 0.07;
        pts.extend([t.cos() * (0.4 + t * 0.05), 0.05 * t - 0.6, t.sin() * (0.4 + t * 0.05)]);
    }
    buffers.insert("helix", Geometry { positions: pts, indices: None, normals: None, colors: None });
    let mut renderer = Renderer::new();
    let mut draw = |name: &str, scene: serde_json::Value| {
        let scene: Scene = serde_json::from_value(scene).expect("a scene");
        let started = std::time::Instant::now();
        let image = renderer.render_with(&scene, |id| buffers.get(id).cloned(), w, h, Quality::Rest);
        println!("{name}: {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
        png(&dir.join(format!("{name}.png")), &image);
    };

    let camera = |eye: [f64; 3]| {
        (shapes::look_at(eye, [0.0, 0.3, 0.0], [0.0, 1.0, 0.0]).to_vec(), shapes::perspective(45.0, aspect, 0.1, 100.0).to_vec())
    };
    let (view, projection) = camera([4.0, 3.0, 5.0]);
    draw(
        "sphere",
        json!({ "w": 960, "h": 600, "view": view, "projection": projection, "background": bg, "ambient": [0.3, 0.3, 0.33], "lights": lights, "objects": [
            { "geometry": "floor", "color": [0.2, 0.22, 0.27], "side": "double" },
            { "geometry": "grid", "kind": "segments", "color": [0.45, 0.48, 0.55], "width": 1 },
            { "geometry": "axes", "kind": "segments", "vertexColors": true, "width": 2.5 },
            { "geometry": "sphere", "color": [0.38, 0.65, 0.98], "matrix": shapes::translation(0.0, 1.0, 0.0) },
            { "geometry": "cube", "color": [0.98, 0.57, 0.24], "matrix": shapes::translation(1.9, 0.5, 0.6) },
            { "geometry": "cube", "color": [0.65, 0.55, 0.98], "matrix": shapes::translation(-1.9, 0.5, 1.0), "wireframe": true, "width": 1.5 },
            { "geometry": "helix", "kind": "lines", "color": [0.98, 0.45, 0.7], "width": 2, "matrix": shapes::translation(-0.3, 1.0, 2.0), "dash": [0.25, 0.12] },
            { "geometry": "helix", "kind": "points", "color": [0.4, 0.9, 0.6], "size": 5, "sizeAttenuation": false, "matrix": shapes::translation(1.5, 1.2, -1.8) },
        ]}),
    );

    let (view, projection) = camera([4.5, 3.6, 4.5]);
    draw(
        "surface",
        json!({ "w": 960, "h": 600, "view": view, "projection": projection, "ambient": [0.35, 0.35, 0.35], "ground": [0.12, 0.12, 0.16], "lights": lights, "objects": [
            { "geometry": "wave", "vertexColors": true, "side": "double" },
            { "geometry": "grid", "kind": "segments", "color": [0.45, 0.48, 0.55], "width": 1, "matrix": shapes::translation(0.0, -1.0, 0.0) },
        ]}),
    );

    // Two squares through each other, one of them see-through, and a third behind both.
    let tilt = |deg: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        vec![1.0, 0.0, 0.0, 0.0, 0.0, c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.4, 0.0, 1.0]
    };
    let (view, projection) = camera([3.5, 2.4, 4.2]);
    draw(
        "planes",
        json!({ "w": 960, "h": 600, "view": view, "projection": projection, "background": bg, "ambient": [0.35, 0.35, 0.38], "lights": lights, "objects": [
            { "geometry": "quad", "color": [0.38, 0.65, 0.98], "side": "double", "matrix": tilt(25.0) },
            { "geometry": "quad", "color": [0.98, 0.45, 0.45], "side": "double", "matrix": tilt(-40.0) },
            { "geometry": "quad", "color": [0.4, 0.9, 0.6], "side": "double", "opacity": 0.55, "matrix": tilt(90.0) },
            { "geometry": "grid", "kind": "segments", "color": [0.45, 0.48, 0.55], "width": 1, "matrix": shapes::translation(0.0, -1.2, 0.0) },
        ]}),
    );

    // From inside the scene: the camera sits within the grid, between the shapes.
    let view = shapes::look_at([0.3, 0.6, 0.9], [1.9, 0.5, 0.6], [0.0, 1.0, 0.0]).to_vec();
    draw(
        "inside",
        json!({ "w": 960, "h": 600, "view": view, "projection": shapes::perspective(70.0, aspect, 0.05, 100.0).to_vec(), "background": bg, "ambient": [0.3, 0.3, 0.33], "lights": lights, "objects": [
            { "geometry": "floor", "color": [0.2, 0.22, 0.27], "side": "double" },
            { "geometry": "grid", "kind": "segments", "color": [0.45, 0.48, 0.55], "width": 1 },
            { "geometry": "sphere", "color": [0.38, 0.65, 0.98], "matrix": shapes::translation(0.0, 1.0, 0.0), "side": "double" },
            { "geometry": "cube", "color": [0.98, 0.57, 0.24], "matrix": shapes::translation(1.9, 0.5, 0.6) },
        ]}),
    );

    let s = 3.2;
    draw(
        "orthographic",
        json!({ "w": 960, "h": 600, "view": shapes::look_at([4.0, 3.0, 5.0], [0.0, 0.3, 0.0], [0.0, 1.0, 0.0]).to_vec(), "projection": shapes::orthographic(-s * aspect, s * aspect, s, -s, 0.1, 100.0).to_vec(), "background": bg, "ambient": [0.3, 0.3, 0.33], "lights": lights, "objects": [
            { "geometry": "grid", "kind": "segments", "color": [0.45, 0.48, 0.55], "width": 1 },
            { "geometry": "axes", "kind": "segments", "vertexColors": true, "width": 2.5 },
            { "geometry": "sphere", "normalColors": true, "matrix": shapes::translation(0.0, 1.0, 0.0) },
            { "geometry": "cube", "color": [0.98, 0.57, 0.24], "flat": true, "matrix": shapes::translation(1.9, 0.5, 0.6) },
            { "geometry": "helix", "kind": "points", "color": [0.4, 0.9, 0.6], "size": 0.12, "matrix": shapes::translation(-1.6, 1.2, 1.2) },
        ]}),
    );
}
