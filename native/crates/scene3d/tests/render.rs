//! What the rasterizer draws, pixel by pixel. Scenes are written as the
//! engine's JSON (docs/learn-visuals.md → 3D → The frame).
#![allow(clippy::chunks_exact_to_as_chunks)]

use scene3d::{Geometry, Image, Probe, Quality, Renderer, Scene, shapes};
use serde_json::{Value, json};
use std::collections::HashMap;

const RED: [f64; 3] = [1.0, 0.0, 0.0];
const BLUE: [f64; 3] = [0.0, 0.0, 1.0];

fn scene(v: Value) -> Scene {
    serde_json::from_value(v).expect("a scene")
}

fn px(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * image.width + x) * 4) as usize;
    [image.data[i], image.data[i + 1], image.data[i + 2], image.data[i + 3]]
}

/// A square of side 2 in the plane z = 0, facing +z.
fn quad() -> Geometry {
    Geometry {
        positions: vec![-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, 1.0, 0.0],
        indices: Some(vec![0, 1, 2, 0, 2, 3]),
        normals: None,
        colors: None,
    }
}

fn buffers() -> HashMap<&'static str, Geometry> {
    HashMap::from([
        ("quad", quad()),
        ("cube", shapes::cube(1.0)),
        ("sphere", shapes::sphere(1.0, 32, 16)),
        ("line", Geometry { positions: vec![-1.0, 0.0, 0.0, 1.0, 0.0, 0.0], indices: None, normals: None, colors: None }),
        ("point", Geometry { positions: vec![0.0, 0.0, 0.0], indices: None, normals: None, colors: None }),
    ])
}

fn draw_at(v: Value, w: u32, h: u32, quality: Quality) -> Image {
    let b = buffers();
    scene3d::render(&scene(v), |id| b.get(id).cloned(), w, h, quality)
}

fn draw(v: Value) -> Image {
    draw_at(v, 100, 100, Quality::Interactive)
}

/// A camera on the +z axis looking at the origin, seeing x and y in −2..2.
fn ortho() -> (Vec<f64>, Vec<f64>) {
    (
        shapes::look_at([0.0, 0.0, 10.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]).to_vec(),
        shapes::orthographic(-2.0, 2.0, 2.0, -2.0, 0.1, 100.0).to_vec(),
    )
}

fn persp(eye: [f64; 3]) -> (Vec<f64>, Vec<f64>) {
    (shapes::look_at(eye, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]).to_vec(), shapes::perspective(45.0, 1.0, 0.1, 100.0).to_vec())
}

fn rot_y(deg: f64) -> Vec<f64> {
    let (s, c) = deg.to_radians().sin_cos();
    vec![c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0]
}

fn moved(x: f64, y: f64, z: f64) -> Vec<f64> {
    shapes::translation(x, y, z).to_vec()
}

#[test]
fn a_cube_covers_its_silhouette() {
    let (view, projection) = ortho();
    for quality in [Quality::Interactive, Quality::Rest] {
        // A cube of side 1 seen along z, in a 4 × 4 view of 100 pixels: pixels 38 to 62, and nothing else.
        let image = draw_at(
            json!({ "view": view, "projection": projection, "objects": [{ "geometry": "cube", "color": RED, "lit": false }] }),
            100,
            100,
            quality,
        );
        for y in 0..100 {
            for x in 0..100 {
                let inside = (38..=61).contains(&x) && (38..=61).contains(&y);
                let edge = [37, 62].contains(&x) || [37, 62].contains(&y);
                let p = px(&image, x, y);
                if inside {
                    assert_eq!(p, [255, 0, 0, 255], "inside at {x},{y}");
                } else if !edge {
                    assert_eq!(p, [0, 0, 0, 0], "outside at {x},{y}");
                }
            }
        }
        // The cube's side is 25 pixels: its edge falls half-way through pixels 37 and 62.
        let half = px(&image, 37, 50);
        match quality {
            Quality::Rest => assert_eq!(half, [255, 0, 0, 128]),
            Quality::Interactive => assert!(half == [0, 0, 0, 0] || half == [255, 0, 0, 255]),
        }
    }
}

#[test]
fn the_near_one_hides_the_far_one_in_either_order() {
    let (view, projection) = persp([0.0, 0.0, 6.0]);
    let near = json!({ "geometry": "quad", "color": RED, "lit": false, "matrix": moved(0.0, 0.0, 1.0) });
    let far = json!({ "geometry": "quad", "color": BLUE, "lit": false, "matrix": moved(0.0, 0.0, -1.0) });
    let a = draw(json!({ "view": view, "projection": projection, "objects": [near, far] }));
    let b = draw(json!({ "view": view, "projection": projection, "objects": [far, near] }));
    assert_eq!(a, b);
    assert_eq!(px(&a, 50, 50), [255, 0, 0, 255]);
    // Without the depth test the later one wins.
    let mut over = far.clone();
    over["depthTest"] = json!(false);
    over["order"] = json!(1);
    let c = draw(json!({ "view": view, "projection": projection, "objects": [over, near] }));
    assert_eq!(px(&c, 50, 50), [0, 0, 255, 255]);
}

#[test]
fn two_squares_through_each_other_show_the_right_halves() {
    let (view, projection) = ortho();
    // Turned 30° each way about y: the red one is nearer where x > 0, the blue one where x < 0.
    let objects = json!([
        { "geometry": "quad", "color": RED, "lit": false, "side": "double", "matrix": rot_y(-30.0) },
        { "geometry": "quad", "color": BLUE, "lit": false, "side": "double", "matrix": rot_y(30.0) },
    ]);
    for quality in [Quality::Interactive, Quality::Rest] {
        let image = draw_at(json!({ "view": view, "projection": projection, "objects": objects }), 100, 100, quality);
        for y in [30, 50, 70] {
            for x in 30..70 {
                let want = if x < 49 {
                    [0, 0, 255, 255]
                } else if x > 50 {
                    [255, 0, 0, 255]
                } else {
                    continue;
                };
                assert_eq!(px(&image, x, y), want, "at {x},{y}");
            }
        }
    }
}

#[test]
fn the_near_plane_cuts_cleanly() {
    // A floor through the camera's own position and far behind it.
    let floor = Geometry {
        positions: vec![-50.0, -1.0, -50.0, 50.0, -1.0, -50.0, 50.0, -1.0, 50.0, -50.0, -1.0, 50.0],
        indices: Some(vec![0, 2, 1, 0, 3, 2]),
        normals: None,
        colors: None,
    };
    let view = shapes::look_at([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]).to_vec();
    let projection = shapes::perspective(60.0, 1.0, 0.1, 1000.0).to_vec();
    let s = scene(json!({ "view": view, "projection": projection, "objects": [
        { "geometry": "floor", "color": RED, "lit": false, "side": "double" },
        { "geometry": "edge", "kind": "lines", "color": BLUE, "width": 2 },
        { "geometry": "edge", "kind": "points", "color": BLUE, "size": 3, "sizeAttenuation": false },
        { "geometry": "sphere", "color": BLUE },
    ]}));
    // A line from in front of the camera to behind it, and a sphere the camera is inside.
    let edge = Geometry { positions: vec![0.5, 0.5, -3.0, 0.5, 0.5, 3.0, -4.0, 0.2, 9.0], indices: None, normals: None, colors: None };
    for quality in [Quality::Interactive, Quality::Rest] {
        let image = scene3d::render(
            &s,
            |id| match id {
                "floor" => Some(floor.clone()),
                "edge" => Some(edge.clone()),
                "sphere" => Some(shapes::sphere(1.0, 32, 16)),
                _ => None,
            },
            120,
            120,
            quality,
        );
        // The floor fills everything under the horizon (the picture's middle row) and nothing above it.
        for x in 0..120 {
            assert_eq!(px(&image, x, 119), [255, 0, 0, 255], "floor at {x}");
            assert_eq!(px(&image, x, 80), [255, 0, 0, 255], "floor at {x}");
        }
        let above: Vec<[u8; 4]> = (0..120).map(|x| px(&image, x, 20)).collect();
        assert!(above.iter().all(|p| p[0] == 0), "no floor above the horizon");
        // The line is there, and stops at the picture's edge instead of wrapping round.
        assert!(image.data.chunks_exact(4).any(|p| p[2] > 200 && p[0] < 50), "the line shows");
    }
}

#[test]
fn transparent_objects_blend_far_to_near_whatever_their_order() {
    let (view, projection) = persp([0.0, 0.0, 6.0]);
    let near = json!({ "geometry": "quad", "color": RED, "lit": false, "opacity": 0.5, "matrix": moved(0.0, 0.0, 1.0) });
    let far = json!({ "geometry": "quad", "color": BLUE, "lit": false, "opacity": 0.5, "matrix": moved(0.0, 0.0, -1.0) });
    let a = draw(json!({ "view": view, "projection": projection, "background": "#000000", "objects": [near, far] }));
    let b = draw(json!({ "view": view, "projection": projection, "background": "#000000", "objects": [far, near] }));
    assert_eq!(a, b);
    // Blue at a half over black, then red at a half over that, in linear light: (0.5, 0, 0.25) → sRGB (188, 0, 137).
    assert_eq!(px(&a, 50, 50), [188, 0, 137, 255]);
    // Behind an opaque square a transparent one doesn't show; in front it tints it; and it never hides what's behind it.
    let wall = json!({ "geometry": "quad", "color": [1.0, 1.0, 1.0], "lit": false });
    let c = draw(json!({ "view": view, "projection": projection, "objects": [near, wall, far] }));
    assert_eq!(px(&c, 50, 50), [255, 188, 188, 255]);
    // Over nothing, its own colour at its own alpha.
    let d = draw(json!({ "view": view, "projection": projection, "objects": [near] }));
    assert_eq!(px(&d, 50, 50), [255, 0, 0, 128]);
}

#[test]
fn a_blended_mesh_covers_each_pixel_once() {
    // The two triangles of a square share its diagonal: no pixel on it is blended twice or missed.
    let (view, projection) = persp([1.0, 2.0, 5.0]);
    for quality in [Quality::Interactive, Quality::Rest] {
        let image = draw_at(
            json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "lit": false, "opacity": 0.5, "side": "double", "matrix": rot_y(20.0) }] }),
            160,
            160,
            quality,
        );
        // Every pixel inside the square (all its neighbours covered) has exactly the square's alpha.
        let mut inside = 0;
        for y in 1..159 {
            for x in 1..159 {
                let around = (-1i32..=1).all(|dy| (-1i32..=1).all(|dx| px(&image, (x + dx) as u32, (y + dy) as u32)[3] > 0));
                if around {
                    assert_eq!(px(&image, x as u32, y as u32), [255, 0, 0, 128], "at {x},{y}");
                    inside += 1;
                }
            }
        }
        assert!(inside > 2000, "{inside}");
        assert!(image.data.chunks_exact(4).all(|p| p[3] <= 128), "nowhere doubled");
    }
}

#[test]
fn a_blended_mesh_sorts_its_own_triangles() {
    // Two squares in one buffer, the far one listed last: it is still drawn first.
    let both = |near_first: bool| {
        let (a, b) = (1.0f32, -1.0f32);
        let (z0, z1) = if near_first { (a, b) } else { (b, a) };
        let mut positions = Vec::new();
        let mut colors = Vec::new();
        for z in [z0, z1] {
            positions.extend([-1.0, -1.0, z, 1.0, -1.0, z, 1.0, 1.0, z, -1.0, 1.0, z]);
            let c = if z > 0.0 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
            for _ in 0..4 {
                colors.extend(c);
            }
        }
        Geometry { positions, indices: Some(vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]), normals: None, colors: Some(colors) }
    };
    let (view, projection) = persp([0.0, 0.0, 6.0]);
    let s = scene(
        json!({ "view": view, "projection": projection, "background": "#000", "objects": [{ "geometry": "g", "lit": false, "vertexColors": true, "opacity": 0.5 }] }),
    );
    let a = scene3d::render(&s, |_| Some(both(true)), 100, 100, Quality::Interactive);
    let b = scene3d::render(&s, |_| Some(both(false)), 100, 100, Quality::Interactive);
    assert_eq!(a, b);
    assert_eq!(px(&a, 50, 50), [188, 0, 137, 255]);
}

#[test]
fn perspective_shrinks_with_distance_and_orthographic_does_not() {
    let covered = |image: &Image| image.data.chunks_exact(4).filter(|p| p[3] > 0).count();
    let object = |z: f64| json!([{ "geometry": "cube", "color": RED, "lit": false, "matrix": moved(0.0, 0.0, z) }]);
    let (view, projection) = ortho();
    let (near, far) = (
        draw(json!({ "view": view, "projection": projection, "objects": object(2.0) })),
        draw(json!({ "view": view, "projection": projection, "objects": object(-6.0) })),
    );
    // 25 pixels a side: the samples exactly on its left and top edges are its own (the top-left rule).
    assert_eq!(covered(&near), 25 * 25);
    assert_eq!(near, far);
    let (view, projection) = persp([0.0, 0.0, 10.0]);
    let (near, far) = (
        draw(json!({ "view": view, "projection": projection, "objects": object(2.0) })),
        draw(json!({ "view": view, "projection": projection, "objects": object(-6.0) })),
    );
    assert!(covered(&near) > 3 * covered(&far), "{} against {}", covered(&near), covered(&far));
    // A cube 10 away under a 45° lens: its near face (9.5 away, 1 wide) spans 100 / (2 · 9.5 · tan 22.5°) ≈ 12.7 pixels.
    let (view, projection) = persp([0.0, 0.0, 10.0]);
    let image = draw(json!({ "view": view, "projection": projection, "objects": object(0.0) }));
    let row = (0..100).filter(|&x| px(&image, x, 50)[3] > 0).count();
    assert!((12..=13).contains(&row), "{row}");
}

#[test]
fn the_bytes_do_not_depend_on_the_threads() {
    let b = HashMap::from([
        ("sphere", shapes::sphere(1.0, 64, 32)),
        ("grid", shapes::grid(6.0, 12)),
        ("wave", shapes::surface(4.0, 40, |x, z| 0.5 * (2.0 * x).sin() * (2.0 * z).cos(), None)),
    ]);
    let (view, projection) =
        (shapes::look_at([3.0, 2.0, 4.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]).to_vec(), shapes::perspective(45.0, 1.5, 0.1, 100.0).to_vec());
    let s = scene(
        json!({ "w": 300, "h": 200, "view": view, "projection": projection, "ambient": [0.3, 0.3, 0.3], "lights": [{ "direction": [-0.5, 0.8, 0.6], "color": [0.8, 0.8, 0.8] }], "objects": [
            { "geometry": "sphere", "color": [0.4, 0.6, 1.0] },
            { "geometry": "wave", "color": [1.0, 0.5, 0.3], "side": "double", "opacity": 0.6 },
            { "geometry": "wave", "color": [0.6, 0.9, 0.5], "wireframe": true, "matrix": moved(0.0, 0.6, 0.0) },
            { "geometry": "grid", "kind": "segments", "color": [0.5, 0.5, 0.5], "dash": [0.2, 0.1], "matrix": moved(0.0, -1.0, 0.0) },
            { "geometry": "grid", "kind": "points", "color": [1.0, 1.0, 0.4], "size": 0.1 },
        ]}),
    );
    for quality in [Quality::Interactive, Quality::Rest] {
        let mut renderer = Renderer::new();
        for id in renderer.missing(&s) {
            renderer.insert(&id, &b[id.as_str()]);
        }
        let on = |threads: usize| {
            rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(|| renderer.render(&s, 300, 200, quality))
        };
        let one = on(1);
        assert!(one.data.chunks_exact(4).filter(|p| p[3] > 0).count() > 10_000);
        assert_eq!(one, on(2));
        assert_eq!(one, on(7));
        assert_eq!(one, on(7), "and again");
        assert_eq!(one, scene3d::render(&s, |id| b.get(id).cloned(), 300, 200, quality), "a fresh renderer");
    }
}

#[test]
fn nothing_malformed_panics() {
    let (view, projection) = persp([0.0, 0.0, 6.0]);
    let nan = f32::NAN;
    let odd: HashMap<&str, Geometry> = HashMap::from([
        ("empty", Geometry::default()),
        (
            "flat",
            Geometry {
                positions: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                indices: None,
                normals: None,
                colors: None,
            },
        ),
        (
            "nan",
            Geometry {
                positions: vec![nan, 0.0, 0.0, 1.0, nan, 0.0, 0.0, 1.0, f32::INFINITY, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                indices: None,
                normals: Some(vec![nan; 18]),
                colors: Some(vec![nan; 18]),
            },
        ),
        (
            "bad-index",
            Geometry {
                positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                indices: Some(vec![0, 1, 7, 0, 1, u32::MAX, 0, 1]),
                normals: Some(vec![0.0; 4]),
                colors: Some(vec![1.0; 5]),
            },
        ),
        ("ragged", Geometry { positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], indices: None, normals: None, colors: None }),
        (
            "huge",
            Geometry { positions: vec![-1e30, -1e30, 0.0, 1e30, -1e30, 0.0, 0.0, 1e30, -1e20], indices: None, normals: None, colors: None },
        ),
        ("quad", quad()),
    ]);
    let mut objects = Vec::new();
    for id in ["empty", "flat", "nan", "bad-index", "ragged", "huge", "missing", "quad"] {
        for kind in ["mesh", "lines", "segments", "points", "ribbons"] {
            for (wireframe, opacity) in [(false, 1.0), (true, 1.0), (false, 0.5), (false, 0.0), (false, f64::NAN)] {
                objects.push(json!({ "geometry": id, "kind": kind, "wireframe": wireframe, "opacity": opacity, "vertexColors": true, "dash": [0.1, 0.0], "side": "double", "size": 1e9, "width": 1e6 }));
            }
        }
    }
    objects.push(json!({ "geometry": "quad", "matrix": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] }));
    objects.push(json!({ "geometry": "quad", "matrix": [null, 1, 2] }));
    objects.push(json!({ "geometry": "quad", "matrix": [1e300, 0, 0, 0, 0, 1e300, 0, 0, 0, 0, 1e300, 0, 0, 0, 0, 1] }));
    objects.push(json!({ "geometry": "quad", "dash": [0, 0], "kind": "lines", "width": -3, "size": null, "order": null }));
    objects.push(json!({}));
    let lights = json!([{ "direction": [0, 0, 0] }, { "direction": [null, 1, 0], "color": [1, 1] }, {}]);
    let fetch = |id: &str| odd.get(id).cloned();
    for (w, h) in [(64, 48), (1, 1), (0, 0), (0, 10), (130, 67)] {
        for quality in [Quality::Interactive, Quality::Rest] {
            let image = scene3d::render(
                &scene(json!({ "view": view, "projection": projection, "lights": lights, "ground": [0.1, 0.1, 0.1], "objects": objects })),
                fetch,
                w,
                h,
                quality,
            );
            assert_eq!(image.data.len(), (w * h * 4) as usize);
            // Cameras that make no sense: nothing is drawn, nothing breaks.
            for projection in [
                json!([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
                json!([null]),
                json!(null),
                json!([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0]),
            ] {
                scene3d::render(
                    &scene(
                        json!({ "w": -3, "h": null, "view": [1e308, 1e308, 1e308, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1], "projection": projection, "background": "nonsense", "objects": objects }),
                    ),
                    fetch,
                    w,
                    h,
                    quality,
                );
            }
        }
    }
    // An empty scene is an empty picture.
    let image = scene3d::render(&scene(json!({})), |_| None, 10, 10, Quality::Rest);
    assert!(image.data.iter().all(|&b| b == 0));
}

#[test]
fn missing_fields_take_the_documented_defaults() {
    let s = scene(json!({ "objects": [{ "geometry": "g1" }], "lights": [{}], "drag": "h3", "wheel": "h4", "k": "scene3d" }));
    assert_eq!(s.view, scene3d::IDENTITY);
    assert_eq!(s.background, None);
    let o = &s.objects[0];
    assert_eq!((o.kind, o.side), (scene3d::Kind::Mesh, scene3d::Side::Front));
    assert_eq!((o.opacity, o.width, o.size, o.order), (1.0, 1.0, 1.0, 0.0));
    assert!(o.lit && o.depth_test && o.depth_write && o.size_attenuation);
    assert!(!o.flat && !o.normal_colors && !o.vertex_colors && !o.wireframe && o.dash.is_none());
    assert_eq!(scene(json!({ "background": "#ff000080" })).background, Some([1.0, 0.0, 0.0, 128.0 / 255.0]));
    assert_eq!(scene(json!({ "background": "#0f0" })).background, Some([0.0, 1.0, 0.0, 1.0]));
    let g: Geometry = serde_json::from_value(json!({ "positions": [0, 1, null], "indices": null, "normals": null })).unwrap();
    assert!(g.positions[2].is_nan() && g.indices.is_none() && g.colors.is_none());
}

#[test]
fn sides_are_culled_as_three_js_culls_them() {
    let (view, projection) = ortho();
    let shown = |side: &str, turn: f64| {
        px(
            &draw(
                json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "lit": false, "side": side, "matrix": rot_y(turn) }] }),
            ),
            50,
            50,
        )[3] > 0
    };
    assert!(shown("front", 0.0) && !shown("front", 180.0));
    assert!(!shown("back", 0.0) && shown("back", 180.0));
    assert!(shown("double", 0.0) && shown("double", 180.0));
    // A mirrored object keeps its outside out.
    let mirror = vec![-1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let image = draw(
        json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "lit": false, "matrix": mirror }] }),
    );
    assert_eq!(px(&image, 50, 50), [255, 0, 0, 255]);
}

#[test]
fn light_falls_where_it_should() {
    let (view, projection) = ortho();
    let lit = |extra: Value| {
        let mut s = json!({ "view": view, "projection": projection, "ambient": [0.2, 0.2, 0.2], "lights": [{ "direction": [-1, 0, 0.3], "color": [0.8, 0.8, 0.8] }], "objects": [{ "geometry": "sphere", "color": [0.5, 0.5, 0.5] }] });
        for (k, v) in extra.as_object().unwrap() {
            s[k] = v.clone();
        }
        draw(s)
    };
    let image = lit(json!({}));
    let (left, right, middle) = (px(&image, 30, 50), px(&image, 70, 50), px(&image, 50, 50));
    assert!(left[0] > middle[0] && middle[0] > right[0], "{left:?} {middle:?} {right:?}");
    // The unlit side is the ambient term alone: 0.5 sRGB is 0.214 linear, × 0.2 is 0.0428, back to sRGB: 58.
    assert_eq!(right, [58, 58, 58, 255]);
    // A hemisphere: the top takes the sky's term and the bottom the ground's.
    let image = lit(json!({ "lights": [], "ambient": [1, 1, 1], "ground": [0, 0, 0] }));
    assert!(px(&image, 50, 30)[0] > px(&image, 50, 50)[0] && px(&image, 50, 50)[0] > px(&image, 50, 70)[0]);
    // Unlit is the colour as written; normal colours face the camera as (128, 128, 255).
    let flat = draw(
        json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": [0.5, 0.25, 0.75], "lit": false }] }),
    );
    assert_eq!(px(&flat, 50, 50), [128, 64, 191, 255]);
    let normal = draw(json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "normalColors": true }] }));
    assert_eq!(px(&normal, 50, 50), [128, 128, 255, 255]);
    // Flat shading gives a face one colour; smooth shading of a sphere doesn't.
    let cube = |flat: bool| {
        draw(
            json!({ "view": view, "projection": projection, "ambient": [0.2, 0.2, 0.2], "lights": [{ "direction": [-1, 0.5, 1], "color": [0.8, 0.8, 0.8] }], "objects": [{ "geometry": "sphere", "color": [0.5, 0.5, 0.5], "flat": flat }] }),
        )
    };
    assert_ne!(cube(true), cube(false));
}

#[test]
fn vertex_colours_are_interpolated_across_a_triangle() {
    let (view, projection) = ortho();
    let mut g = quad();
    g.colors = Some(vec![1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
    let s = scene(json!({ "view": view, "projection": projection, "objects": [{ "geometry": "g", "lit": false, "vertexColors": true }] }));
    let image = scene3d::render(&s, |_| Some(g.clone()), 100, 100, Quality::Interactive);
    let (left, right) = (px(&image, 27, 50), px(&image, 72, 50));
    assert!(left[0] > 230 && left[2] < 90, "{left:?}");
    assert!(right[2] > 230 && right[0] < 90, "{right:?}");
    // Half-way, in linear light: (0.5, 0, 0.5) → 188.
    let middle = px(&image, 50, 50);
    assert!((middle[0] as i32 - 188).abs() <= 3 && (middle[2] as i32 - 188).abs() <= 3, "{middle:?}");
}

#[test]
fn lines_lie_on_a_surface_without_fighting_it_and_hide_behind_one() {
    for (view, projection) in [ortho(), persp([0.0, 0.0, 6.0]), persp([0.0, 4.0, 4.0]), persp([3.0, 1.0, 1.5])] {
        for quality in [Quality::Interactive, Quality::Rest] {
            // The line lies in the square's own plane.
            let on = draw_at(
                json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [
                    { "geometry": "quad", "color": RED, "lit": false, "side": "double" },
                    { "geometry": "line", "kind": "segments", "color": BLUE, "width": 3 },
                ]}),
                100,
                100,
                quality,
            );
            let alone = draw_at(
                json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [{ "geometry": "line", "kind": "segments", "color": BLUE, "width": 3 }] }),
                100,
                100,
                quality,
            );
            let mut whole = 0;
            for (a, b) in alone.data.chunks_exact(4).zip(on.data.chunks_exact(4)) {
                if a[3] >= 250 {
                    whole += 1;
                    assert!(b[2] >= 240 && b[0] <= 70, "the line is {a:?} alone and {b:?} on the square (eye row {:?})", &view[12..15]);
                }
            }
            assert!(whole > 30, "{whole}");
        }
    }
    // Behind the square, none of it shows. (Lines are drawn a few samples' worth of depth towards the camera:
    // 0.12 units for this one at this scale; nearer behind than that, it would show through.)
    for (view, projection) in [ortho(), persp([0.0, 0.0, 6.0])] {
        for quality in [Quality::Interactive, Quality::Rest] {
            let behind = draw_at(
                json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [
                    { "geometry": "quad", "color": RED, "lit": false, "side": "double" },
                    { "geometry": "line", "kind": "segments", "color": BLUE, "width": 3, "matrix": [0.8, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, -0.25, 1] },
                ]}),
                100,
                100,
                quality,
            );
            assert!(behind.data.chunks_exact(4).all(|p| p[2] == 0), "a line behind the square shows");
        }
    }
}

#[test]
fn lines_have_their_width_their_dashes_and_soft_edges() {
    let (view, projection) = ortho();
    // 4 units across 100 pixels; `w` 50 makes a drawing unit two pixels, so width 3 is 6 pixels.
    let image = draw(
        json!({ "w": 50, "h": 50, "view": view, "projection": projection, "objects": [{ "geometry": "line", "kind": "lines", "color": BLUE, "width": 3 }] }),
    );
    let column: Vec<u8> = (0..100).map(|y| px(&image, 50, y)[3]).collect();
    assert_eq!(column.iter().filter(|&&a| a == 255).count(), 6, "{:?}", &column[44..56]);
    assert!(column.iter().map(|&a| a as u32).sum::<u32>() == 6 * 255);
    // A thin line is faint, not gone: half a pixel wide is half covered.
    let thin = draw(
        json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [{ "geometry": "line", "kind": "lines", "color": BLUE, "width": 0.5, "matrix": moved(0.0, 0.02, 0.0) }] }),
    );
    let sum: u32 = (0..100).map(|y| px(&thin, 50, y)[3] as u32).sum();
    assert!((120..=135).contains(&sum), "{sum}");
    // Dashes of 0.5 on, 0.5 off along 2 units (50 pixels): half of the line's length shows.
    let dashed = draw(
        json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [{ "geometry": "line", "kind": "lines", "color": BLUE, "width": 2, "dash": [0.5, 0.5] }] }),
    );
    let on = (0..100).filter(|&x| px(&dashed, x, 50)[3] == 255).count();
    assert!((24..=26).contains(&on), "{on}");
    assert_eq!(px(&dashed, 26, 50)[3], 255);
    assert_eq!(px(&dashed, 45, 50)[3], 0);
}

#[test]
fn points_are_discs_of_their_size() {
    let (view, projection) = ortho();
    let image = draw(
        json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [{ "geometry": "point", "kind": "points", "color": BLUE, "size": 20 }] }),
    );
    let area: f64 = image.data.chunks_exact(4).map(|p| p[3] as f64 / 255.0).sum();
    let want = std::f64::consts::PI * 100.0;
    assert!((area - want).abs() < want * 0.03, "{area} against {want}");
    assert_eq!(px(&image, 50, 50), [0, 0, 255, 255]);
    assert_eq!(px(&image, 58, 50)[3], 255);
    assert_eq!(px(&image, 61, 50)[3], 0);
    // Under a perspective camera, Three.js's attenuation: size × (h / 2) / distance.
    let (view, projection) = persp([0.0, 0.0, 5.0]);
    let image = draw(
        json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [{ "geometry": "point", "kind": "points", "color": BLUE, "size": 2 }] }),
    );
    let across: f64 = (0..100).map(|x| px(&image, x, 50)[3] as f64 / 255.0).sum();
    assert!((19.5..=20.5).contains(&across), "{across}");
    // A point behind a square is hidden; in front, shown.
    let with = |z: f64| {
        draw(
            json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "lit": false }, { "geometry": "point", "kind": "points", "color": BLUE, "size": 2, "matrix": moved(0.0, 0.0, z) }] }),
        )
    };
    assert_eq!(px(&with(-0.5), 50, 50), [255, 0, 0, 255]);
    assert_eq!(px(&with(0.5), 50, 50), [0, 0, 255, 255]);
}

#[test]
fn a_wireframe_is_edges_only() {
    let (view, projection) = ortho();
    let image = draw(
        json!({ "w": 100, "h": 100, "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "wireframe": true, "width": 1 }] }),
    );
    assert_eq!(px(&image, 40, 45)[3], 0, "inside a triangle");
    assert!(px(&image, 50, 25)[3] > 100 || px(&image, 50, 24)[3] > 100, "the top edge");
    assert!(px(&image, 50, 50)[3] > 100 || px(&image, 49, 50)[3] > 100, "the diagonal");
}

#[test]
fn the_background_and_the_sprite_format() {
    let (view, projection) = ortho();
    let image = draw(
        json!({ "view": view, "projection": projection, "background": "#20406080", "objects": [{ "geometry": "cube", "color": RED, "lit": false }] }),
    );
    assert_eq!(px(&image, 5, 5), [0x20, 0x40, 0x60, 0x80]);
    assert_eq!(px(&image, 50, 50), [255, 0, 0, 255]);
    let bgra = image.to_bgra_premultiplied();
    assert_eq!(&bgra[0..4], &[0x30, 0x20, 0x10, 0x80]);
    let i = (50 * 100 + 50) * 4;
    assert_eq!(&bgra[i..i + 4], &[0, 0, 255, 255]);
    assert_eq!(image.clone().into_bgra_premultiplied(), bgra);
}

#[test]
fn a_renderer_keeps_its_geometry_between_frames() {
    let (view, projection) = ortho();
    let s = scene(
        json!({ "view": view, "projection": projection, "objects": [{ "geometry": "g1", "color": RED, "lit": false }, { "geometry": "g2" }, { "geometry": "g1" }] }),
    );
    let mut renderer = Renderer::new();
    assert_eq!(renderer.missing(&s), ["g1", "g2"]);
    let mut fetched = Vec::new();
    let mut fetch = |id: &str| {
        fetched.push(id.to_string());
        (id == "g1").then(quad)
    };
    let first = renderer.render_with(&s, &mut fetch, 50, 50, Quality::Rest);
    let second = renderer.render_with(&s, &mut fetch, 50, 50, Quality::Rest);
    assert_eq!(first, second);
    // g1 was fetched once; g2, which doesn't exist, is asked for again and its object skipped.
    assert_eq!(fetched, ["g1", "g2", "g2"]);
    assert!(renderer.contains("g1") && !renderer.contains("g2") && renderer.len() == 1);
    // The second g1, at the same depth, is drawn over the first (the depth test is <=): white under the default ambient light of a half.
    assert_eq!(px(&first, 25, 25), [188, 188, 188, 255]);
    renderer.retain(|id| id != "g1");
    assert!(renderer.is_empty());
    assert!(renderer.render(&s, 50, 50, Quality::Rest).data.iter().all(|&b| b == 0));
}

/// The renderer with the tests' buffers, and a scene.
fn ready(v: Value) -> (Renderer, Scene) {
    let (mut renderer, s) = (Renderer::new(), scene(v));
    for (id, geometry) in buffers() {
        renderer.insert(id, &geometry);
    }
    (renderer, s)
}

#[test]
fn a_probe_is_seen_in_front_of_a_surface_and_on_it_and_hidden_behind_it() {
    let (view, projection) = ortho();
    let (renderer, s) =
        ready(json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "lit": false }] }));
    for quality in [Quality::Interactive, Quality::Rest] {
        let probes =
            [[0.0, 0.0, 1.0], [0.0, 0.0, 0.0], [0.0, 0.0, -1.0], [1.6, 0.0, -1.0], [9.0, 0.0, -1.0], [0.0, 0.0, 50.0]].map(Probe::from);
        let (image, seen) = renderer.render_probed(&s, 100, 100, quality, &probes);
        // In front, on the surface, behind it, beside it, off the picture, behind the camera.
        assert_eq!(seen, [1.0, 1.0, 0.0, 1.0, 1.0, 1.0], "{quality:?}");
        // The picture is the one `render` makes.
        assert_eq!(image, renderer.render(&s, 100, 100, quality));
    }
    // Behind the square's edge: some of its taps are covered, some not.
    let (_, edge) = renderer.render_probed(&s, 100, 100, Quality::Rest, &[[1.0, 0.0, -1.0].into()]);
    assert!(edge[0] > 0.0 && edge[0] < 1.0, "{edge:?}");
    // A point on a surface turned well away from the camera is still on it, not behind it.
    let (turned, s2) = ready(
        json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "lit": false, "side": "double", "matrix": rot_y(50.0) }] }),
    );
    let (c, sn) = (50f64.to_radians().cos(), 50f64.to_radians().sin());
    let (_, on) = turned.render_probed(&s2, 200, 200, Quality::Rest, &[[0.5 * c, 0.3, -0.5 * sn].into(), [0.0, 0.0, -0.4].into()]);
    assert_eq!(on, [1.0, 0.0]);
    // What is seen through hides nothing.
    let (glass, s3) = ready(
        json!({ "view": view, "projection": projection, "objects": [{ "geometry": "quad", "color": RED, "lit": false, "opacity": 0.5 }] }),
    );
    assert_eq!(glass.render_probed(&s3, 100, 100, Quality::Rest, &[[0.0, 0.0, -1.0].into()]).1, [1.0]);
    // A point inside an object is seen through that object's own surface, and hidden by another's in front of it.
    let (cubes, s4) = ready(
        json!({ "view": view, "projection": projection, "objects": [{ "geometry": "cube", "color": RED, "lit": false }, { "geometry": "cube", "color": BLUE, "lit": false, "matrix": moved(0.9, 0.0, 3.0) }] }),
    );
    let middle = |at: [f64; 3]| Probe { point: at, inside: vec![0] };
    assert_eq!(
        cubes.render_probed(&s4, 100, 100, Quality::Rest, &[middle([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0].into(), middle([0.46, 0.0, 0.0])]).1,
        [1.0, 0.0, 0.0]
    );
    // Nothing to probe, nothing given back; an empty picture sees every probe.
    assert!(renderer.render_probed(&s, 100, 100, Quality::Rest, &[]).1.is_empty());
    assert_eq!(renderer.render_probed(&s, 0, 0, Quality::Rest, &[[0.0, 0.0, -1.0].into()]).1, [1.0]);
}

#[test]
fn coincident_surfaces_do_not_fight_the_later_object_is_drawn() {
    // Two squares in one plane, half over each other, seen in perspective from several sides: where both are,
    // every sample is the later object's, whichever is listed first and whichever's middle is nearer.
    let red = json!({ "geometry": "quad", "color": RED, "lit": false, "side": "double", "matrix": moved(-0.5, 0.0, 0.0) });
    let blue = json!({ "geometry": "quad", "color": BLUE, "lit": false, "side": "double", "matrix": moved(0.5, 0.0, 0.0) });
    for eye in [[3.0, 2.0, 6.0], [-3.0, 1.0, 5.0], [0.5, 4.0, 3.0], [-0.2, -3.5, 4.0], [5.5, 0.3, 2.5]] {
        let (view, projection) = persp(eye);
        let only =
            |object: &Value| draw_at(json!({ "view": view, "projection": projection, "objects": [object] }), 240, 240, Quality::Rest);
        let (r, b) = (only(&red), only(&blue));
        for (objects, last) in [(json!([red, blue]), [0u8, 0, 255, 255]), (json!([blue, red]), [255, 0, 0, 255])] {
            let both = draw_at(json!({ "view": view, "projection": projection, "objects": objects }), 240, 240, Quality::Rest);
            let (mut shared, mut wrong) = (0, 0);
            for (i, p) in both.data.chunks_exact(4).enumerate() {
                // Where both squares cover the pixel whole.
                if r.data[i * 4 + 3] == 255 && b.data[i * 4 + 3] == 255 {
                    shared += 1;
                    wrong += usize::from(p != last);
                }
            }
            assert!(shared > 400, "the squares overlap in the picture from {eye:?}");
            assert_eq!(wrong, 0, "from {eye:?}: {wrong} of {shared} shared pixels aren't the later object's");
        }
    }
}

#[test]
fn coverage_is_the_box_round_what_the_camera_sees() {
    let (view, projection) = ortho();
    let (renderer, s) =
        ready(json!({ "view": view, "projection": projection, "objects": [{ "geometry": "cube", "matrix": moved(0.5, 0.0, 0.0) }] }));
    // A unit cube half a unit right of the middle of a view 4 across.
    let cover = renderer.coverage(&s).expect("something is drawn");
    for (got, want) in cover.iter().zip([0.5, 0.375, 0.75, 0.625]) {
        assert!((got - want).abs() < 1e-9, "{cover:?}");
    }
    let (empty, none) = ready(json!({ "view": view, "projection": projection, "objects": [] }));
    assert_eq!(empty.coverage(&none), None);
    // Past the view's edge it is cut to the view; wholly outside, there is none.
    let (_, wide) =
        ready(json!({ "view": view, "projection": projection, "objects": [{ "geometry": "cube", "matrix": moved(1.8, 0.0, 0.0) }] }));
    assert!((renderer.coverage(&wide).unwrap()[2] - 1.0).abs() < 1e-9);
    let (_, out) =
        ready(json!({ "view": view, "projection": projection, "objects": [{ "geometry": "cube", "matrix": moved(9.0, 0.0, 0.0) }] }));
    assert_eq!(renderer.coverage(&out), None);
}
