//! Reads each `.ipynb` given and reports whether writing it back gives the
//! same bytes (never writes anything): `cargo run -p notebook --example
//! roundtrip -- a.ipynb b.ipynb`.

fn main() {
    let (mut same, mut total) = (0, 0);
    for path in std::env::args().skip(1) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        total += 1;
        match notebook::Notebook::parse(&text) {
            Ok(notebook) => {
                let written = notebook.to_json();
                if written == text {
                    same += 1;
                } else {
                    let at = written.bytes().zip(text.bytes()).position(|(a, b)| a != b).unwrap_or(written.len().min(text.len()));
                    let from = at.saturating_sub(60);
                    println!(
                        "DIFFERS {path} at byte {at}:\n  file:    {:?}\n  written: {:?}",
                        &text[from..(at + 60).min(text.len())],
                        &written[from..(at + 60).min(written.len())]
                    );
                }
            }
            Err(error) => println!("UNREADABLE {path}: {error}"),
        }
    }
    println!("{same} of {total} written back byte for byte");
}
