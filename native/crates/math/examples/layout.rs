//! Prints the layout of a formula: `cargo run -p math --example layout -- '<tex>' [--display]`.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let display = args.iter().any(|a| a == "--display");
    let node = math::render(&args[1], &math::Settings::display(display)).expect("parse");
    let l = math::layout::layout(&node, &math::layout::LayoutOptions::new(20.0));
    println!("width {:.3} height {:.3} depth {:.3}", l.width, l.height, l.depth);
    for g in &l.glyphs {
        println!("glyph {:?} {:?} size {:.2} at ({:.3}, {:.3}) w {:.3}", g.face, g.text, g.size, g.x, g.y, g.width());
    }
    for r in &l.rules {
        println!("rule ({:.3}, {:.3}) {:.3}x{:.3}", r.x, r.y, r.width, r.height);
    }
    for p in &l.paths {
        println!("path {} cmds clip {:?}", p.commands.len(), p.clip);
    }
}
