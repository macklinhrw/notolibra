//! Engraves a LilyPond snippet or a MusicXML file to SVG on stdout:
//! `cargo run -p score --example engrave -- <file> [width] [--mei|--ly]`.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = &args[1];
    let width: f32 = args.get(2).and_then(|w| w.parse().ok()).unwrap_or(640.);
    let palette = score::Palette { text: "#202020".into() };
    let started = std::time::Instant::now();
    let bytes = std::fs::read(path).unwrap();
    if args.iter().any(|a| a == "--ly") {
        print!("{}", score::write::write(&score::read_lilypond(&String::from_utf8(bytes).unwrap()).unwrap()));
        return;
    }
    if args.iter().any(|a| a == "--mei") {
        println!("{}", score::lilypond_to_mei(&String::from_utf8(bytes).unwrap()).unwrap());
        return;
    }
    let result = if path.ends_with(".ly") {
        score::engrave_lilypond(std::str::from_utf8(&bytes).unwrap(), &palette, width)
    } else {
        score::engrave_musicxml(&bytes, &palette, width)
    };
    match result {
        Ok(engraving) => {
            eprintln!("{:?}: {}x{} px, {} pages", started.elapsed(), engraving.width, engraving.height, engraving.pages);
            print!("{}", engraving.svg);
        }
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    }
}
