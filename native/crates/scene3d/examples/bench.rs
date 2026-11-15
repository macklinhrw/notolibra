//! Times the rasterizer: `cargo run -p scene3d --release --example bench [-- <width> <height>]`.
//! Each line is one scene at one quality: the median and the best of 40
//! frames, turning the camera a little each frame as an orbit does (the
//! geometry is prepared once, before timing).
#![allow(clippy::chunks_exact_to_as_chunks)]

use scene3d::{Geometry, Probe, Quality, Renderer, Scene, shapes};
use serde_json::json;
use std::collections::HashMap;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let w: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(1280);
    let h: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(800);
    let aspect = w as f64 / h as f64;
    let mut buffers: HashMap<&str, Geometry> = HashMap::new();
    buffers.insert("sphere", shapes::sphere(1.0, 224, 112));
    let scale = |_: f32, _: f32, y: f32| [0.5 + 0.5 * y, 0.6, 0.9 - 0.5 * y];
    buffers.insert("surface", shapes::surface(4.0, 158, |x, z| 0.6 * (2.0 * x).sin() * (2.0 * z).cos(), Some(&scale)));
    buffers.insert("grid", shapes::grid(6.0, 24));
    buffers.insert("quad", shapes::surface(40.0, 1, |_, _| 0.0, None));
    let lights = json!([{ "direction": [-0.5, 0.8, 0.6], "color": [0.85, 0.85, 0.85] }, { "direction": [0.6, 0.3, -0.4], "color": [0.2, 0.2, 0.25] }]);
    let scenes: Vec<(&str, f64, serde_json::Value)> = vec![
        (
            "sphere, 49,728 triangles, front faces",
            2.05,
            json!([{ "geometry": "sphere", "color": [0.38, 0.65, 0.98] }, { "geometry": "grid", "kind": "segments", "color": [0.5, 0.5, 0.55], "matrix": shapes::translation(0.0, -1.0, 0.0) }]),
        ),
        (
            "surface, 49,928 triangles, double-sided, vertex colours",
            3.3,
            json!([{ "geometry": "surface", "vertexColors": true, "side": "double" }, { "geometry": "grid", "kind": "segments", "color": [0.5, 0.5, 0.55], "matrix": shapes::translation(0.0, -1.0, 0.0) }]),
        ),
        (
            "surface, 49,928 triangles, transparent (sorted)",
            3.3,
            json!([{ "geometry": "surface", "vertexColors": true, "side": "double", "opacity": 0.6 }]),
        ),
        (
            "surface, 49,928 triangles, wireframe (75,208 lines)",
            3.3,
            json!([{ "geometry": "surface", "wireframe": true, "color": [0.6, 0.7, 0.9] }]),
        ),
        ("two triangles filling the picture", 3.0, json!([{ "geometry": "quad", "color": [0.4, 0.6, 0.9], "side": "double" }])),
    ];
    let mut renderer = Renderer::new();
    println!("{w} x {h}, {} threads", rayon::current_num_threads());
    for (name, distance, objects) in &scenes {
        for quality in [Quality::Interactive, Quality::Rest] {
            let mut times = Vec::new();
            for frame in 0..44 {
                let a = 0.6 + frame as f64 * 0.01;
                let eye = [distance * a.sin(), distance * 0.55, distance * a.cos()];
                let scene: Scene = serde_json::from_value(json!({ "w": w, "h": h, "view": shapes::look_at(eye, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]).to_vec(), "projection": shapes::perspective(45.0, aspect, 0.1, 100.0).to_vec(), "ambient": [0.3, 0.3, 0.33], "lights": lights, "objects": objects })).unwrap();
                let started = Instant::now();
                let image = renderer.render_with(&scene, |id| buffers.get(id).cloned(), w, h, quality);
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                std::hint::black_box(&image);
                if frame >= 4 {
                    times.push(ms);
                }
                if frame == 0 && std::env::var_os("SCENE3D_BENCH_COVER").is_some() {
                    let covered = image.data.chunks_exact(4).filter(|p| p[3] > 0).count();
                    println!("    covers {:.0}% of the picture", 100.0 * covered as f64 / (w * h) as f64);
                }
            }
            times.sort_by(|a, b| a.total_cmp(b));
            println!("{:>12}  median {:6.2} ms  best {:6.2} ms  {name}", format!("{quality:?}"), times[times.len() / 2], times[0]);
        }
    }
    // What the depth query costs: the first scene with 64 probes (a block of labelled cubes has about that many)
    // against the same frames without, in turn, so the two see the same machine.
    let (_, distance, objects) = &scenes[0];
    let probes: Vec<Probe> = (0..64).map(|i| Probe::from([(i % 8) as f64 * 0.25 - 0.9, (i / 8) as f64 * 0.25 - 0.9, 1.05])).collect();
    for quality in [Quality::Interactive, Quality::Rest] {
        let (mut plain, mut probed) = (Vec::new(), Vec::new());
        for frame in 0..84 {
            let a = 0.6 + frame as f64 * 0.01;
            let eye = [distance * a.sin(), distance * 0.55, distance * a.cos()];
            let scene: Scene = serde_json::from_value(json!({ "w": w, "h": h, "view": shapes::look_at(eye, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]).to_vec(), "projection": shapes::perspective(45.0, aspect, 0.1, 100.0).to_vec(), "ambient": [0.3, 0.3, 0.33], "lights": lights, "objects": objects })).unwrap();
            let started = Instant::now();
            let out = if frame % 2 == 0 {
                renderer.render_probed(&scene, w, h, quality, &[])
            } else {
                renderer.render_probed(&scene, w, h, quality, &probes)
            };
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            std::hint::black_box(&out);
            if frame >= 4 {
                if frame % 2 == 0 { plain.push(ms) } else { probed.push(ms) }
            }
        }
        plain.sort_by(|a, b| a.total_cmp(b));
        probed.sort_by(|a, b| a.total_cmp(b));
        println!(
            "{:>12}  median {:6.2} ms without, {:6.2} ms with 64 probes (the depth query)",
            format!("{quality:?}"),
            plain[plain.len() / 2],
            probed[probed.len() / 2]
        );
    }
}
