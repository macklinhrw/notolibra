//! The editor's gestures and commands, ported from `tests/artboard.test.ts`
//! ("artboard editor gestures").

use artboard::ArtboardEditor;
use artboard::actions::KeyInput;
use artboard::editor::{Camera, PasteOutcome, PointerInput, Request};
use artboard::geometry::{Rect, point};
use artboard::model::{Image, Item, Kind};
use std::cell::Cell;
use std::rc::Rc;

fn image(id: &str, z: &str, x: f64, y: f64, w: f64, h: f64) -> Item {
    let mut item = Item::new(id, z, Kind::Image(Image { src: format!("[[Refs/{id}.png]]"), w, h, crop: None, gray: false, pixel: false }));
    item.x = x;
    item.y = y;
    item.added = 1.;
    item
}
fn img100(id: &str, z: &str, x: f64, y: f64) -> Item {
    image(id, z, x, y, 100., 50.)
}

fn fresh(items: Vec<Item>) -> ArtboardEditor {
    let mut editor = ArtboardEditor::default();
    editor.load(items);
    editor.set_viewport(1000., 800., 1.);
    editor.camera = Camera { x: 0., y: 0., z: 1. };
    editor
}

struct Pointer(u64);
impl Pointer {
    fn at(&self, x: f64, y: f64, mods: Mods) -> PointerInput {
        PointerInput { x, y, id: self.0, button: 0, shift: mods.shift, alt: mods.alt, mod_: mods.cmd }
    }
}
#[derive(Clone, Copy, Default)]
struct Mods {
    shift: bool,
    alt: bool,
    cmd: bool,
}
const NONE: Mods = Mods { shift: false, alt: false, cmd: false };

fn drag(editor: &mut ArtboardEditor, pointer: &mut u64, from: (f64, f64), to: (f64, f64), mods: Mods) {
    *pointer += 1;
    let p = Pointer(*pointer);
    editor.pointer_down(p.at(from.0, from.1, mods));
    for t in 1..=4 {
        let t = t as f64 / 4.;
        editor.pointer_move(p.at(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, mods));
    }
    editor.pointer_up(p.at(to.0, to.1, mods));
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w - 1e-6 && b.x < a.x + a.w - 1e-6 && a.y < b.y + b.h - 1e-6 && b.y < a.y + a.h - 1e-6
}
fn sel(editor: &ArtboardEditor) -> Vec<String> {
    editor.selection().to_vec()
}

#[test]
fn selects_on_press_and_moves_in_one_undo_step() {
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.)]);
    let mut pointer = 1;
    drag(&mut editor, &mut pointer, (100., 100.), (200., 160.), NONE);
    let a = editor.store.get("a").unwrap();
    assert_eq!((a.x, a.y), (200., 160.));
    assert_eq!(sel(&editor), ["a"]);
    editor.undo();
    let a = editor.store.get("a").unwrap();
    assert_eq!((a.x, a.y), (100., 100.));
    assert!(!editor.store.can_undo());
}

#[test]
fn band_selects_by_intersection_and_clicks_narrow() {
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.), img100("b", "a1", 400., 100.), img100("c", "a2", 400., 500.)]);
    let mut pointer = 1;
    drag(&mut editor, &mut pointer, (140., 60.), (360., 140.), NONE);
    let mut selected = sel(&editor);
    selected.sort();
    assert_eq!(selected, ["a", "b"]);
    pointer += 1;
    let p = Pointer(pointer);
    editor.pointer_down(p.at(400., 100., NONE));
    editor.pointer_up(p.at(400., 100., NONE));
    assert_eq!(sel(&editor), ["b"]);
}

#[test]
fn locks_the_axis_and_rotates_in_45_degree_steps() {
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.)]);
    let mut pointer = 1;
    drag(&mut editor, &mut pointer, (100., 100.), (260., 130.), Mods { shift: true, ..NONE });
    let a = editor.store.get("a").unwrap();
    assert_eq!((a.x, a.y), (260., 100.));
    drag(&mut editor, &mut pointer, (300., 100.), (260., 160.), Mods { shift: true, cmd: true, ..NONE });
    let rotation = editor.store.get("a").unwrap().rotation;
    let step = std::f64::consts::PI / 4.;
    assert!((rotation / step - (rotation / step).round()).abs() < 1e-9);
    assert_ne!(rotation, 0.);
}

#[test]
fn scales_flips_and_fades() {
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.)]);
    let mut pointer = 1;
    drag(&mut editor, &mut pointer, (140., 100.), (180., 100.), Mods { cmd: true, alt: true, ..NONE });
    assert!((editor.store.get("a").unwrap().scale - 2.).abs() < 1e-6);
    drag(&mut editor, &mut pointer, (100., 100.), (160., 102.), Mods { shift: true, alt: true, ..NONE });
    assert!(editor.store.get("a").unwrap().flip_x);
    drag(&mut editor, &mut pointer, (100., 100.), (60., 100.), Mods { shift: true, alt: true, cmd: true });
    assert!((editor.store.get("a").unwrap().opacity - 0.8).abs() < 1e-6);
}

#[test]
fn snaps_to_neighbours_with_shift_space() {
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.), img100("b", "a1", 400., 100.)]);
    editor.key_down(&KeyInput { code: "Space".into(), shift: true, ..Default::default() });
    let mut pointer = 1;
    drag(&mut editor, &mut pointer, (400., 100.), (225., 104.), Mods { shift: true, ..NONE });
    let b = editor.store.get("b").unwrap();
    assert!((b.x - 50. - 160.).abs() < 1e-6);
    assert!((b.y - 100.).abs() < 1e-6);
}

#[test]
fn arranges_groups_crops_and_reorders_as_single_steps() {
    let mut editor =
        fresh(vec![image("a", "a0", 0., 0., 200., 100.), image("b", "a1", 30., 30., 120., 300.), image("c", "a2", 60., 60., 80., 80.)]);
    editor.arrange_optimal();
    let boxes: Vec<Rect> = ["a", "b", "c"].iter().map(|id| editor.r#box(&editor.store.get(id).unwrap())).collect();
    for i in 0..3 {
        for j in i + 1..3 {
            assert!(!overlap(&boxes[i], &boxes[j]));
        }
    }
    editor.undo();
    let b = editor.store.get("b").unwrap();
    assert_eq!((b.x, b.y), (30., 30.));
    editor.select(["a".to_owned(), "b".to_owned()]);
    editor.group();
    let group = sel(&editor)[0].clone();
    assert!(editor.store.get(&group).unwrap().is_group());
    assert_eq!(editor.store.children(&group).len(), 2);
    assert!(editor.store.get(&group).unwrap().z < editor.store.get("a").unwrap().z);
    assert_eq!(editor.pick(point(0., 0.)).unwrap().id, group);
    editor.ungroup();
    assert!(editor.store.get(&group).is_none());
    editor.select(["a".to_owned()]);
    editor.reorder(true);
    assert_eq!(editor.store.all().last().unwrap().id, "a");
    editor.select(["c".to_owned()]);
    editor.key_down(&KeyInput::new("KeyC"));
    let mut pointer = 1;
    drag(&mut editor, &mut pointer, (40., 40.), (80., 80.), NONE);
    editor.key_up(&KeyInput::new("KeyC"));
    assert_eq!(editor.store.get("c").unwrap().image().unwrap().crop, Some([20., 20., 40., 40.]));
}

#[test]
fn notes_vanish_if_left_empty_and_paste_text_as_a_note() {
    let mut editor = fresh(vec![]);
    editor.add_note(Some(point(0., 0.)));
    let id = sel(&editor)[0].clone();
    editor.finish_editing();
    assert!(editor.store.get(&id).is_none());
    assert!(!editor.store.can_undo());
    editor.add_note(Some(point(0., 0.)));
    let kept = sel(&editor)[0].clone();
    editor.update_note_text(&kept, "Reference notes");
    editor.finish_editing();
    assert_eq!(editor.store.get(&kept).unwrap().note().unwrap().text, "Reference notes");
    editor.undo();
    assert!(editor.store.get(&kept).is_none());
    assert_eq!(editor.paste_text("Pasted words", ""), PasteOutcome::Handled);
    assert_eq!(editor.store.get(&sel(&editor)[0]).unwrap().note().unwrap().text, "Pasted words");
    assert!(matches!(editor.paste_text("https://example.com/a.png", ""), PasteOutcome::Download { .. }));
}

#[test]
fn copies_and_pastes_items_with_fresh_ids() {
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.)]);
    editor.select(["a".to_owned()]);
    editor.copy();
    let copied = editor.take_requests();
    assert!(matches!(&copied[0], Request::CopyText(text) if text.contains("notolibra-artboard-items")));
    editor.clear_selection();
    editor.duplicate();
    assert_eq!(editor.store.len(), 1);
    editor.select(["a".to_owned()]);
    editor.duplicate();
    assert_eq!(editor.store.len(), 2);
    assert_ne!(sel(&editor)[0], "a");
}

#[test]
fn steps_focus_through_images() {
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.), img100("b", "a1", 2000., 100.)]);
    editor.step_image(1);
    assert_eq!(sel(&editor), ["a"]);
    editor.step_image(1);
    assert_eq!(sel(&editor), ["b"]);
    editor.step_image(1);
    assert_eq!(sel(&editor), ["a"]);
}

#[test]
fn camera_animates_over_180_ms_and_focus_toggles_back() {
    let now = Rc::new(Cell::new(1000.));
    let mut editor = fresh(vec![img100("a", "a0", 100., 100.)]);
    let clock = now.clone();
    editor.set_clock(Box::new(move || clock.get()));
    let before = editor.camera;
    editor.select(["a".to_owned()]);
    editor.focus_selection();
    assert!(editor.animating());
    now.set(1090.);
    editor.tick();
    assert_ne!(editor.camera, before);
    now.set(1200.);
    assert!(!editor.tick());
    let focused = editor.camera;
    assert!((focused.z - (1000. - 64.) / 100.).abs() < 1e-6);
    // Focusing the same selection again goes back.
    editor.focus_selection();
    now.set(1400.);
    editor.tick();
    assert_eq!(editor.camera, before);
}

#[test]
fn places_images_packed_in_one_step_and_runs_a_slideshow() {
    let now = Rc::new(Cell::new(0.));
    let mut editor = fresh(vec![]);
    let clock = now.clone();
    editor.set_clock(Box::new(move || clock.get()));
    editor.place(
        &[("Refs/x.png".into(), 400., 300.), ("Refs/y.png".into(), 200., 200.), ("Refs/z.png".into(), 3000., 2000.)],
        Some(point(0., 0.)),
    );
    assert_eq!(editor.store.len(), 3);
    assert_eq!(editor.selection().len(), 3);
    editor.undo();
    assert!(editor.store.is_empty());
    editor.redo();
    let boxes: Vec<Rect> = editor.store.all().iter().map(|i| editor.r#box(i)).collect();
    for i in 0..3 {
        for j in i + 1..3 {
            assert!(!overlap(&boxes[i], &boxes[j]));
        }
    }
    editor.clear_selection();
    assert!(editor.run_by_id("slideshow"));
    let first = editor.slideshow().unwrap().index;
    now.set(10_001.);
    editor.tick();
    assert_eq!(editor.slideshow().unwrap().index, (first + 1) % 3);
    editor.key_down(&KeyInput::new("Escape"));
    assert!(editor.slideshow().is_none());
}

#[test]
fn wheel_pans_and_zooms_like_electron() {
    let mut editor = fresh(vec![]);
    editor.wheel(artboard::editor::WheelInput { x: 500., y: 400., dx: 10., dy: 20., ..Default::default() });
    assert_eq!((editor.camera.x, editor.camera.y), (10., 20.));
    editor.wheel(artboard::editor::WheelInput { x: 0., y: 0., dy: -1., lines: true, ..Default::default() });
    assert!((editor.camera.z - 1.24).abs() < 1e-9);
    editor.camera = Camera { x: 0., y: 0., z: 1. };
    editor.wheel(artboard::editor::WheelInput { x: 0., y: 0., dy: -10., ctrl: true, ..Default::default() });
    assert!((editor.camera.z - 0.1f64.exp()).abs() < 1e-9);
}
