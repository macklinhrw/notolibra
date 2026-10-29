//! Writes each stage of our engine for check.json's first sentence to
//! `<dir>/<stage>.f32`, for comparing with a reference implementation.
fn main() {
    let dir = std::env::args().nth(1).expect("output folder");
    let check: serde_json::Value = serde_json::from_str(include_str!("../assets/check.json")).unwrap();
    let which: usize = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let ids: Vec<i32> = check["ids"][which].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i32).collect();
    let mut engine = tts::native::v2g().unwrap();
    for (name, data) in engine.stages(&ids) {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(format!("{dir}/{name}.f32"), bytes).unwrap();
        println!("{name}: {}", data.len());
    }
}
