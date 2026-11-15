//! Draws scenes written as JSON, for comparing this rasterizer with the
//! browser's (scripts/learn/scene3d_parity.mjs):
//! `cargo run -p scene3d --release --example render_json -- <in.json> <out directory>`.
//!
//! The input is `{ "buffers": { id: Geometry }, "scenes": [{ "name", "scene", "width", "height", "quality": "rest" | "interactive" }] }`.
//! Each scene is written as `<name>.rgba` (the picture's bytes: RGBA, straight
//! alpha, rows top to bottom) and, with `--png`, as `<name>.png` too.

use scene3d::{Geometry, Quality, Renderer, Scene};
use serde_json::Value;
use std::collections::HashMap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let png = args.iter().any(|a| a == "--png");
    let paths: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let [input, out] = paths[..] else { panic!("usage: render_json <in.json> <out directory> [--png]") };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("make the directory");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(input).expect("read the input")).expect("JSON");
    let buffers: HashMap<String, Geometry> = serde_json::from_value(doc["buffers"].clone()).expect("buffers");
    let mut renderer = Renderer::new();
    for s in doc["scenes"].as_array().expect("scenes") {
        let name = s["name"].as_str().expect("a name");
        let scene: Scene = serde_json::from_value(s["scene"].clone()).expect("a scene");
        let (w, h) = (s["width"].as_u64().expect("width") as u32, s["height"].as_u64().expect("height") as u32);
        let quality = if s["quality"] == "interactive" { Quality::Interactive } else { Quality::Rest };
        let image = renderer.render_with(&scene, |id| buffers.get(id).cloned(), w, h, quality);
        std::fs::write(out.join(format!("{name}.rgba")), &image.data).expect("write the picture");
        if png {
            let file = std::io::BufWriter::new(std::fs::File::create(out.join(format!("{name}.png"))).expect("create the picture"));
            let mut encoder = png::Encoder::new(file, w, h);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().and_then(|mut w| w.write_image_data(&image.data)).expect("write the picture");
        }
    }
}
