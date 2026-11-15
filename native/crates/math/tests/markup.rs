//! KaTeX parity: the port's HTML must equal KaTeX's `renderToString`
//! byte for byte (goldens from `archive/electron/scripts/native-editor/gen-math-goldens.mjs`).

use math::{Settings, render};

fn fnv(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

#[test]
fn markup_matches_katex() {
    let golden: Vec<(String, u8, String)> = serde_json::from_str(include_str!("golden/markup.json")).unwrap();
    let mut failures = Vec::new();
    let mut panics = 0;
    for (tex, display, expected) in &golden {
        let settings = Settings::display(*display == 1);
        let tex2 = tex.clone();
        let result = std::panic::catch_unwind(move || render(&tex2, &settings).map(|n| n.markup()));
        let actual = match result {
            Err(_) => {
                panics += 1;
                "PANIC".to_owned()
            }
            Ok(Ok(markup)) => fnv(&markup),
            Ok(Err(e)) if e.internal => "X".to_owned(),
            Ok(Err(_)) => "E".to_owned(),
        };
        if &actual != expected {
            let detail = match render(tex, &Settings::display(*display == 1)) {
                Ok(n) => n.markup(),
                Err(e) => format!("{actual}: {e}"),
            };
            failures.push(format!("{display}\t{tex:?}\texpected {expected}\n{detail}\n"));
        }
    }
    let total = golden.len();
    let passed = total - failures.len();
    std::fs::write(std::env::temp_dir().join("math-markup-failures.txt"), failures.join("\n")).unwrap();
    println!("markup parity: {passed}/{total} identical to KaTeX ({panics} panics)");
    assert!(
        failures.is_empty(),
        "{} of {total} differ; see {}",
        failures.len(),
        std::env::temp_dir().join("math-markup-failures.txt").display()
    );
}
