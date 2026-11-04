//! Runs `is_code_path` over every path read from stdin (one per line) and
//! counts code files and notebooks: a quick check against a real vault.
fn main() {
    let (mut code, mut notebooks, mut total) = (0, 0, 0);
    for line in std::io::stdin().lines().map_while(Result::ok) {
        total += 1;
        if code_model::is_code_path(&line) {
            code += 1;
        }
        if code_model::is_notebook_path(&line) {
            notebooks += 1;
        }
    }
    println!("{total} paths: {code} code files, {notebooks} notebooks, no panic");
}
