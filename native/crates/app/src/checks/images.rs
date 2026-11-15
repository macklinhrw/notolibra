//! The image painter's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_IMAGES_TEST=1`): a hidden window of its own paints procedural
//! pictures through [`crate::images::paint_level`] (axis-aligned, turned 90° and
//! 30°, mirrored, cropped, nearest-neighbour, half opacity, grayscale, a
//! 3000 × 2400 level in tiles, and a file through the shared
//! [`crate::images::mips`] cache), saves the window's picture beside the capture
//! path (`-images.png`) and checks its pixels. Each check logs
//! `images: PASS` or `images: FAIL`, then a summary.
//!
//! It exercises the vendored gpui's `paint_image_quad` (vendor/README.md):
//! before that patch nothing but the first picture could be drawn.

use crate::capture::{mac, move_offscreen};
use crate::images::{Affine, Placement, Texture, mips, paint_level};
use gpui_kit::*;
use image_cache::{Bitmap, Lookup, MipLevel, tiles};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const BACKGROUND: (u8, u8, u8) = (0, 0, 0);

/// 200 × 100: red left half, blue right half, a 20 px green square at the top-left.
fn halves() -> Bitmap {
    let mut rgba = Vec::with_capacity(200 * 100 * 4);
    for y in 0..100 {
        for x in 0..200 {
            let pixel = if x < 20 && y < 20 {
                [0, 255, 0, 255]
            } else if x < 100 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    Bitmap::from_rgba(200, 100, rgba)
}

/// 4 × 4 black and white cells.
fn checker() -> Bitmap {
    let rgba = (0..16).flat_map(|i| if (i % 4 + i / 4) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
    Bitmap::from_rgba(4, 4, rgba)
}

fn solid(r: u8, g: u8, b: u8) -> Bitmap {
    Bitmap::from_rgba(50, 50, (0..2500).flat_map(|_| [r, g, b, 255]).collect())
}

/// 3000 × 2400: red rises left to right, green top to bottom.
fn gradient() -> Bitmap {
    let mut rgba = Vec::with_capacity(3000 * 2400 * 4);
    for y in 0..2400u32 {
        for x in 0..3000u32 {
            rgba.extend_from_slice(&[(x * 255 / 2999) as u8, (y * 255 / 2399) as u8, 0, 255]);
        }
    }
    Bitmap::from_rgba(3000, 2400, rgba)
}

fn level(bitmap: Bitmap) -> Arc<MipLevel<Texture>> {
    let (width, height) = (bitmap.width, bitmap.height);
    let tiles = tiles::split(bitmap)
        .into_iter()
        .map(|t| tiles::Tile {
            x: t.x,
            y: t.y,
            w: t.w,
            h: t.h,
            inset_x: t.inset_x,
            inset_y: t.inset_y,
            bytes: t.bytes,
            payload: Texture::from_bitmap(t.payload),
        })
        .collect();
    Arc::new(MipLevel { level: 0, width, height, tiles })
}

fn affine(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Affine {
    Affine([a, b, c, d, e, f])
}

fn rotation(angle: f64, e: f64, f: f64) -> Affine {
    let (sin, cos) = angle.sin_cos();
    affine(cos, sin, -sin, cos, e, f)
}

struct Probe {
    halves: Arc<MipLevel<Texture>>,
    checker: Arc<MipLevel<Texture>>,
    red: Arc<MipLevel<Texture>>,
    gradient: Arc<MipLevel<Texture>>,
    file: PathBuf,
    owner: u64,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (halves, checker, red, gradient, file, owner) =
            (self.halves.clone(), self.checker.clone(), self.red.clone(), self.gradient.clone(), self.file.clone(), self.owner);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                window.paint_quad(fill(bounds, rgb(0x000000)));
                let place = |natural: (f64, f64), crop: [f64; 4], to_window: Affine| Placement {
                    natural,
                    crop,
                    to_window,
                    opacity: 1.,
                    grayscale: false,
                    nearest: false,
                };
                let paint = |level: &MipLevel<Texture>, placement: Placement, window: &mut Window, cx: &mut App| {
                    paint_level(level, &placement, bounds, owner, window, cx);
                };
                let whole = [0., 0., 200., 100.];
                paint(&halves, place((200., 100.), whole, affine(1., 0., 0., 1., 20., 20.)), window, cx);
                // A quarter turn clockwise: (x, y) ↦ (520 − y, 20 + x).
                paint(&halves, place((200., 100.), whole, affine(0., 1., -1., 0., 520., 20.)), window, cx);
                // Mirrored: (x, y) ↦ (220 − x, 150 + y).
                paint(&halves, place((200., 100.), whole, affine(-1., 0., 0., 1., 220., 150.)), window, cx);
                // The right half only.
                paint(&halves, place((200., 100.), [100., 0., 100., 100.], affine(1., 0., 0., 1., 600., 150.)), window, cx);
                // 4 × 4 cells at 16 points each, nearest-neighbour.
                paint(
                    &checker,
                    Placement { nearest: true, ..place((4., 4.), [0., 0., 4., 4.], affine(16., 0., 0., 16., 750., 20.)) },
                    window,
                    cx,
                );
                paint(
                    &red,
                    Placement { opacity: 0.5, ..place((50., 50.), [0., 0., 50., 50.], affine(1., 0., 0., 1., 20., 300.)) },
                    window,
                    cx,
                );
                paint(
                    &red,
                    Placement { grayscale: true, ..place((50., 50.), [0., 0., 50., 50.], affine(1., 0., 0., 1., 100., 300.)) },
                    window,
                    cx,
                );
                // Tiles at a tenth: 300 × 240 at (200, 300).
                paint(&gradient, place((3000., 2400.), [0., 0., 3000., 2400.], affine(0.1, 0., 0., 0.1, 200., 300.)), window, cx);
                // Turned 30° about its top-left at (600, 320).
                paint(&red, place((50., 50.), [0., 0., 50., 50.], rotation(30f64.to_radians(), 600., 320.)), window, cx);
                // A file through the shared cache, at 0.1 at (700, 420).
                if let Lookup::Ready { level, .. } = mips().get(&file, 0.1 * window.scale_factor() as f64, false) {
                    paint(&level, place((1600., 1200.), [0., 0., 1600., 1200.], affine(0.1, 0., 0., 0.1, 700., 420.)), window, cx);
                }
                mips().tick();
            },
        )
        .size_full()
    }
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn ok(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("images: PASS {name}");
        } else {
            log::error!("images: FAIL {name}: {detail}");
            self.failed.push(name.to_owned());
        }
    }
}

fn near(pixel: [u8; 4], (r, g, b): (u8, u8, u8), tolerance: i32) -> bool {
    (pixel[0] as i32 - r as i32).abs() <= tolerance
        && (pixel[1] as i32 - g as i32).abs() <= tolerance
        && (pixel[2] as i32 - b as i32).abs() <= tolerance
}

pub async fn run(capture: &Path, cx: &mut AsyncApp) {
    let dir = std::env::temp_dir().join(format!("notolibra-images-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("photo.png");
    // 1600 × 1200 with a light centre, written as a PNG.
    let rgba: Vec<u8> = (0..1600u32 * 1200)
        .flat_map(|i| {
            let (x, y) = (i % 1600, i / 1600);
            if (600..1000).contains(&x) && (450..750).contains(&y) { [240, 200, 40, 255] } else { [30, 90, 160, 255] }
        })
        .collect();
    let _ = std::fs::write(&file, image_cache::decode::encode_png(&Bitmap::from_rgba(1600, 1200, rgba)).unwrap_or_default());
    let owner = cx.update(crate::images::GpuTextures::new_owner);
    let probe = Probe {
        halves: level(halves()),
        checker: level(checker()),
        red: level(solid(255, 0, 0)),
        gradient: level(gradient()),
        file: file.clone(),
        owner,
    };
    let mut check = Check { passed: 0, failed: Vec::new() };
    check.ok(
        "tiles: a 3000 × 2400 level is cut into 1024² pages",
        probe.gradient.tiles.len() == 9 && probe.gradient.tiles.iter().all(|t| t.payload.0.size(0).width.0 <= 1024),
        probe.gradient.tiles.len(),
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(900.), px(600.))))),
        focus: false,
        titlebar: None,
        ..Default::default()
    };
    let Ok((window, _)) = cx.update(|cx| gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| probe))) else {
        log::error!("images: FAIL cannot open the probe window");
        return;
    };
    let _ = window.update(cx, |_, window, _| move_offscreen(window));
    let ns = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten();
    let Some(ns) = ns else { return };
    let ns = ns as *mut objc2::runtime::AnyObject;
    // Until the file's level is decoded.
    for _ in 0..200 {
        let _ = window.update(cx, |_, window, _| window.refresh());
        mac::draw_frame(ns);
        if matches!(mips().get(&file, 0.2, false), Lookup::Ready { exact: true, .. }) {
            break;
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    for _ in 0..3 {
        let _ = window.update(cx, |_, window, _| window.refresh());
        mac::draw_frame(ns);
        cx.background_executor().timer(Duration::from_millis(60)).await;
    }
    let shot = capture.with_file_name(format!("{}-images.png", capture.file_stem().and_then(|s| s.to_str()).unwrap_or("native")));
    if let Err(error) = mac::save_window_png(ns, &shot) {
        check.ok("picture", false, error);
        return;
    }
    let scale = window.update(cx, |_, window, _| window.scale_factor() as f64).unwrap_or(2.);
    let Ok(picture) = image_cache::decode::decode(&shot, image_cache::Size::Natural) else {
        check.ok("picture", false, "unreadable");
        return;
    };
    // The window server's picture can start a device pixel or two before the
    // content (its frame): find where the first picture's red starts.
    let red_from = |horizontal: bool| {
        (0..(60. * scale) as u32)
            .find(|&i| {
                let p = if horizontal { picture.rgba_at(i, (60. * scale) as u32) } else { picture.rgba_at((60. * scale) as u32, i) };
                p.is_some_and(|p| p[0] > 128 && p[1] < 128)
            })
            .map_or(0., |i| i as f64 - 20. * scale)
    };
    let (dx, dy) = (red_from(true), red_from(false));
    log::info!("images: the picture's content starts at ({dx}, {dy}) device pixels");
    let at = |x: f64, y: f64| picture.rgba_at((x * scale + dx) as u32, (y * scale + dy) as u32).unwrap_or([0, 0, 0, 0]);
    let (red, green, blue, white, black) = ((255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255), (0, 0, 0));
    let expect = |check: &mut Check, name: &str, x: f64, y: f64, color: (u8, u8, u8), tolerance: i32| {
        let pixel = at(x, y);
        check.ok(name, near(pixel, color, tolerance), format!("({x}, {y}) is {pixel:?}, expected {color:?}"));
    };
    expect(&mut check, "axis-aligned: marker", 30., 30., green, 12);
    expect(&mut check, "axis-aligned: left half", 60., 90., red, 12);
    expect(&mut check, "axis-aligned: right half", 180., 90., blue, 12);
    expect(&mut check, "quarter turn: marker at the top-right", 510., 30., green, 12);
    expect(&mut check, "quarter turn: left half above", 450., 100., red, 12);
    expect(&mut check, "quarter turn: right half below", 450., 200., blue, 12);
    expect(&mut check, "quarter turn: nothing beside it", 530., 100., BACKGROUND, 8);
    expect(&mut check, "mirrored: marker at the top-right", 210., 160., green, 12);
    expect(&mut check, "mirrored: left half on the right", 150., 230., red, 12);
    expect(&mut check, "mirrored: right half on the left", 60., 230., blue, 12);
    expect(&mut check, "crop: only the right half", 610., 160., blue, 12);
    expect(&mut check, "crop: its far corner", 690., 240., blue, 12);
    expect(&mut check, "crop: nothing past its edge", 704., 200., BACKGROUND, 8);
    // Nearest-neighbour: a cell is one colour to within a point of its edge
    // (linear sampling would be near halfway to the next cell's colour there;
    // closer than that, the capture's own sub-pixel offset decides).
    expect(&mut check, "nearest: first cell", 758., 28., black, 6);
    expect(&mut check, "nearest: second cell", 774., 28., white, 6);
    expect(&mut check, "nearest: crisp up to the cell's edge", 765., 28., black, 6);
    expect(&mut check, "nearest: crisp from the next cell's edge", 767., 28., white, 6);
    expect(&mut check, "half opacity", 45., 325., (128, 0, 0), 14);
    expect(&mut check, "grayscale", 125., 325., (54, 54, 54), 14);
    // Tiles meet without a seam: the gradient is smooth across every page edge.
    let mut worst = 0;
    for &x in &[302.0, 302.2, 302.4, 404.2, 404.6] {
        for &y in &[350.0, 402.0, 402.4, 500.0] {
            let pixel = at(x, y);
            let expected_r = ((x - 200.) / 300. * 255.) as i32;
            let expected_g = ((y - 300.) / 240. * 255.) as i32;
            worst = worst.max((pixel[0] as i32 - expected_r).abs()).max((pixel[1] as i32 - expected_g).abs());
        }
    }
    check.ok("tiles: no seam where pages meet", worst <= 10, format!("worst channel error {worst}"));
    // Turned 30°: the square's centre is red, a point outside its rotated
    // corner isn't, and its edges are antialiased (a partly covered pixel).
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let centre = (600. + 25. * cos - 25. * sin, 320. + 25. * sin + 25. * cos);
    expect(&mut check, "30°: centre", centre.0, centre.1, red, 12);
    expect(&mut check, "30°: outside its top corner", 600. - 5., 322., BACKGROUND, 8);
    let edge = (0..40)
        .map(|i| at(600. + 50. * cos * i as f64 / 40., 320. + 50. * sin * i as f64 / 40. - 0.5 / scale))
        .filter(|p| p[0] > 30 && p[0] < 225)
        .count();
    check.ok("30°: antialiased edge", edge > 0, "no partly covered pixel along the edge");
    // The shared cache's level of the file: its light centre where it belongs.
    expect(&mut check, "cache: the file's centre", 780., 480., (240, 200, 40), 16);
    expect(&mut check, "cache: the file's edge", 705., 425., (30, 90, 160), 16);
    let stats = mips().stats();
    log::info!("images: cache {} images, {} decodes, {:.1} MB decoded", stats.images, stats.decodes, stats.bytes as f64 / 1e6);
    log::info!("images: summary {} passed, {} failed {:?}; picture {}", check.passed, check.failed.len(), check.failed, shot.display());
    let _ = std::fs::remove_dir_all(&dir);
}
