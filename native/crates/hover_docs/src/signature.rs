//! The signature: which block it is, its cleanup per server, and its
//! parameter list (to give documented parameters their types when the docs
//! name them without one, as JSDoc and Google docstrings do).

use crate::{Block, CodeBlock, Doc, Source};

/// Takes the signature out of `blocks` into `doc.signature`.
///
/// Every server but clangd sends it first (rust-analyzer after a module
/// path block, which becomes `provided_by`); clangd puts it last, after a
/// rule.
pub(crate) fn take(doc: &mut Doc, blocks: &mut Vec<Block>, source: Source) {
    let index = match source {
        Source::Clangd => {
            blocks.iter().rposition(|b| matches!(b, Block::Code(_))).filter(|&i| blocks[i + 1..].iter().all(|b| matches!(b, Block::Rule)))
        }
        _ => blocks.iter().position(|b| !matches!(b, Block::Rule)).filter(|&i| matches!(blocks[i], Block::Code(_))),
    };
    let Some(index) = index else { return };
    let Block::Code(mut code) = blocks.remove(index) else { unreachable!() };
    if source == Source::RustAnalyzer {
        // ```rust\ncore::option::Option\n``` then the declaration.
        let next = blocks.get(index).filter(|b| matches!(b, Block::Code(_)));
        if next.is_some() && is_module_path(&code.text) {
            let Block::Code(sig) = blocks.remove(index) else { unreachable!() };
            doc.provided_by = Some(code.text.trim().to_string());
            code = sig;
        }
    }
    if matches!(source, Source::Pyright | Source::TypeScript) {
        code.text = strip_kind_prefixes(&code.text);
    }
    doc.signature = Some(code);
}

fn is_module_path(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && !text.contains('\n')
        && text.split("::").all(|part| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

/// Pyright's and TypeScript's `(function) `, `(method) `, `(variable) `…
/// prefixes removed from each line: the declaration shows its kind
/// (`def`, `class`, `function`), and the prefix isn't valid code to colour.
pub(crate) fn strip_kind_prefixes(text: &str) -> String {
    text.lines()
        .map(|line| {
            if let Some(rest) = line.strip_prefix('(')
                && let Some(close) = rest.find(") ")
            {
                let kind = &rest[..close];
                if !kind.is_empty() && kind.len() <= 20 && kind.chars().all(|c| c.is_ascii_lowercase() || c == ' ') {
                    return &rest[close + 2..];
                }
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A parameter from a signature: its name and type as written (with a
/// default, when there is one: `str = "x"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Param {
    pub name: String,
    pub ty: Option<String>,
}

/// The parameters of the first parameter list in a signature.
pub(crate) fn parameters(code: &CodeBlock) -> Vec<Param> {
    let text = &code.text;
    let lang = code.language.as_str();
    // Go methods start with their receiver: `func (r *T) Name(x int)`.
    let skip_receiver = lang == "go" && text.trim_start().starts_with("func (");
    let Some(open) = first_open_paren(text, skip_receiver) else { return Vec::new() };
    let Some(inner) = balanced(&text[open..]) else { return Vec::new() };
    let parts = split_top_level(inner);
    let mut params = Vec::new();
    match lang {
        "go" => {
            // `a, b int`: names without a type take the next one's.
            let mut pending: Vec<String> = Vec::new();
            for part in parts {
                let part = part.trim();
                match part.split_once(char::is_whitespace) {
                    Some((name, ty)) => {
                        let ty = ty.trim().to_string();
                        for name in pending.drain(..) {
                            params.push(Param { name, ty: Some(ty.clone()) });
                        }
                        params.push(Param { name: name.to_string(), ty: Some(ty) });
                    }
                    None if !part.is_empty() => pending.push(part.to_string()),
                    None => {}
                }
            }
        }
        "c" | "cpp" | "java" | "objective-c" => {
            for part in parts {
                let decl = part.split('=').next().unwrap_or(part).trim();
                let decl = decl.trim_end_matches("[]").trim_end();
                let name_start = decl.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
                let (ty, name) = (decl[..name_start].trim(), &decl[name_start..]);
                if ty.is_empty() || name.is_empty() {
                    continue;
                }
                params.push(Param { name: name.to_string(), ty: Some(ty.to_string()) });
            }
        }
        // `name: type` (Python, TypeScript, Rust…), `name = default`.
        _ => {
            for part in parts {
                let part = part.trim();
                if part.is_empty() || matches!(part, "/" | "*" | "...") {
                    continue;
                }
                let (name, ty) = match top_level_colon(part) {
                    Some(at) => (part[..at].trim(), Some(part[at + 1..].trim().to_string())),
                    None => (part.split('=').next().unwrap_or(part).trim(), None),
                };
                let name = name.trim_start_matches("...").trim_start_matches('*').trim_end_matches('?').trim();
                let name = name.strip_prefix("mut ").unwrap_or(name);
                if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') {
                    continue;
                }
                params.push(Param { name: name.to_string(), ty: ty.filter(|t| !t.is_empty()) });
            }
        }
    }
    params
}

fn first_open_paren(text: &str, skip_first_group: bool) -> Option<usize> {
    let mut angle = 0i32;
    let mut skipped = !skip_first_group;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => angle += 1,
            b'>' if i > 0 && bytes[i - 1] == b'=' => {}
            b'>' => angle = (angle - 1).max(0),
            b'(' if angle == 0 => {
                if skipped {
                    return Some(i);
                }
                let len = balanced(&text[i..])?.len();
                i += len + 2;
                skipped = true;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The text inside the bracket group that `text` starts with.
fn balanced(text: &str) -> Option<&str> {
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if b == q && bytes.get(i.wrapping_sub(1)) != Some(&b'\\') {
                quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' | b'`' => quote = Some(b),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[1..i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits at commas outside brackets, generics and strings.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if b == q && bytes.get(i.wrapping_sub(1)) != Some(&b'\\') {
                quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' | b'`' => quote = Some(b),
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if i > 0 && bytes[i - 1] == b'=' => {}
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if !text[start..].trim().is_empty() {
        parts.push(&text[start..]);
    }
    parts
}

fn top_level_colon(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, b) in text.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' | b'>' => depth -= 1,
            b':' if depth == 0 => return Some(i),
            b'=' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(text: &str, language: &str) -> Vec<(String, Option<String>)> {
        parameters(&CodeBlock { language: language.into(), text: text.into() }).into_iter().map(|p| (p.name, p.ty)).collect()
    }

    fn p(name: &str, ty: &str) -> (String, Option<String>) {
        (name.into(), Some(ty.into()))
    }

    #[test]
    fn languages() {
        assert_eq!(params("function add(a: number, b: number): number", "typescript"), vec![p("a", "number"), p("b", "number")]);
        assert_eq!(
            params(
                "Array<number>.map<number>(callbackfn: (value: number, index: number, array: number[]) => number, thisArg?: any): number[]",
                "typescript"
            ),
            vec![p("callbackfn", "(value: number, index: number, array: number[]) => number"), p("thisArg", "any")]
        );
        assert_eq!(
            params("def google(\n    a: int,\n    b: str = \"x\"\n) -> list[str]", "python"),
            vec![p("a", "int"), p("b", "str = \"x\"")]
        );
        assert_eq!(
            params("def join(a: LiteralString, /, *paths: LiteralString) -> LiteralString", "python"),
            vec![p("a", "LiteralString"), p("paths", "LiteralString")]
        );
        assert_eq!(params("func (s *S) Greet(a, b string, n int) string", "go"), vec![p("a", "string"), p("b", "string"), p("n", "int")]);
        assert_eq!(params("int add(int a, int b)", "cpp"), vec![p("a", "int"), p("b", "int")]);
        assert_eq!(params("unsigned long strlen(const char *__s)", "cpp"), vec![p("__s", "const char *")]);
        assert_eq!(params("pub fn add(a: u32, mut b: u32) -> u32", "rust"), vec![p("a", "u32"), p("b", "u32")]);
    }

    #[test]
    fn kind_prefixes() {
        assert_eq!(strip_kind_prefixes("(function) def f(x)"), "def f(x)");
        assert_eq!(strip_kind_prefixes("(method) JSON.stringify(value: any): string"), "JSON.stringify(value: any): string");
        assert_eq!(strip_kind_prefixes("(a, b) => c"), "(a, b) => c");
    }
}
