//! Prints the port's KaTeX HTML for a formula: `cargo run -p math --example markup -- '<tex>' [--display]`.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let display = args.iter().any(|a| a == "--display");
    match math::render(&args[1], &math::Settings::display(display)) {
        Ok(node) => println!("{}", node.markup()),
        Err(e) => println!("ERROR {e}"),
    }
}
