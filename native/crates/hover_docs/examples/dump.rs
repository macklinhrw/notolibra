//! Prints the lifted `Doc` for every captured hover reply, for a human to
//! eyeball: `cargo run -p hover_docs --example dump [filter]`.
//!
//! Replies: docs/research/hover-samples/hovers.json (ty, Pyright, tsgo,
//! gopls, clangd) and tests/fixtures/*.json (rust-analyzer, jdtls).

use hover_docs::{Block, Doc, Inline, LinkTarget, Source, from_hover};

const SAMPLES: &[(&str, &str)] = &[
    ("hovers.json", include_str!("../../../../docs/research/hover-samples/hovers.json")),
    ("rust-analyzer.json", include_str!("../tests/fixtures/rust-analyzer.json")),
    ("jdtls.json", include_str!("../tests/fixtures/jdtls.json")),
];

fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default();
    for (file, json) in SAMPLES {
        let all: serde_json::Value = serde_json::from_str(json).expect("valid JSON");
        let servers: Vec<(String, serde_json::Value)> = match all.get("hovers") {
            // A single server's capture.
            Some(_) => vec![(all["server_info"]["name"].as_str().unwrap_or("?").to_string(), all.clone())],
            None => all.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        };
        for (server, capture) in servers {
            let (source, language) = match server.as_str() {
                "ty" => (Source::Ty, "python"),
                "pyright" => (Source::Pyright, "python"),
                "typescript" => (Source::TypeScript, "typescript"),
                "gopls" => (Source::Gopls, "go"),
                "clangd" => (Source::Clangd, "c"),
                "rust-analyzer" => (Source::RustAnalyzer, "rust"),
                "jdtls" => (Source::Jdtls, "java"),
                _ => (Source::Other, ""),
            };
            for (name, hover) in capture["hovers"].as_object().unwrap() {
                let label = format!("{server} {name}");
                if !label.contains(&filter) {
                    continue;
                }
                println!("════ {label} ({file})");
                print_doc(&from_hover(&hover["contents"], source, language));
                println!();
            }
        }
    }
}

fn print_doc(doc: &Doc) {
    if let Some(sig) = &doc.signature {
        println!("signature [{}]:", sig.language);
        for line in sig.text.lines() {
            println!("  │ {line}");
        }
    }
    if let Some(d) = &doc.deprecated {
        println!("DEPRECATED: {}", inline_text(d));
    }
    if !doc.summary.is_empty() {
        println!("summary: {}", inline_text(&doc.summary));
    }
    for block in &doc.body {
        print_block(block, "body: ");
    }
    for section in &doc.sections {
        println!("[{}]", section.kind.label());
        for entry in &section.entries {
            let tags = if entry.tags.is_empty() { String::new() } else { format!(" ({})", entry.tags.join(", ")) };
            println!("  • {} : {}{tags}", entry.name.as_deref().unwrap_or("—"), entry.ty.as_deref().unwrap_or("—"));
            for block in &entry.description {
                print_block(block, "      ");
            }
        }
        for block in &section.blocks {
            print_block(block, "    ");
        }
    }
    if let Some(link) = &doc.docs_link {
        println!("docs link: {} → {}", inline_text(&link.text), target_text(&link.target));
    }
    if let Some(p) = &doc.provided_by {
        println!("provided by: {p}");
    }
}

fn print_block(block: &Block, prefix: &str) {
    match block {
        Block::Paragraph(p) => println!("{prefix}{}", inline_text(p)),
        Block::Math(m) => println!("{prefix}$$ {m} $$"),
        Block::Code(c) => {
            println!("{prefix}```{}", c.language);
            for line in c.text.lines() {
                println!("{prefix}{line}");
            }
            println!("{prefix}```");
        }
        Block::Heading { level, content } => println!("{prefix}{} {}", "#".repeat(*level as usize), inline_text(content)),
        Block::List { ordered, items } => {
            for (i, item) in items.iter().enumerate() {
                let mark = if *ordered { format!("{}.", i + 1) } else { "-".to_string() };
                for (j, b) in item.iter().enumerate() {
                    let p = if j == 0 { format!("{prefix}{mark} ") } else { format!("{prefix}   ") };
                    print_block(b, &p);
                }
            }
        }
        Block::Quote(inner) => {
            for b in inner {
                print_block(b, &format!("{prefix}> "));
            }
        }
        Block::Table { header, rows } => {
            println!("{prefix}| {} |", header.iter().map(|c| inline_text(c)).collect::<Vec<_>>().join(" | "));
            for row in rows {
                println!("{prefix}| {} |", row.iter().map(|c| inline_text(c)).collect::<Vec<_>>().join(" | "));
            }
        }
        Block::Rule => println!("{prefix}---"),
        Block::Preformatted(t) => {
            for line in t.lines() {
                println!("{prefix}┆ {line}");
            }
        }
    }
}

/// Inlines in a Markdown-like notation, links as `[text](→target)`.
fn inline_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(t) => out.push_str(t),
            Inline::Code(c) => out.push_str(&format!("`{c}`")),
            Inline::Math(m) => out.push_str(&format!("${m}$")),
            Inline::Emphasis(c) => out.push_str(&format!("*{}*", inline_text(c))),
            Inline::Strong(c) => out.push_str(&format!("**{}**", inline_text(c))),
            Inline::Strike(c) => out.push_str(&format!("~~{}~~", inline_text(c))),
            Inline::Link(l) => out.push_str(&format!("[{}](→{})", inline_text(&l.text), target_text(&l.target))),
            Inline::LineBreak => out.push('⏎'),
        }
    }
    out
}

fn target_text(target: &LinkTarget) -> String {
    match target {
        LinkTarget::Web(url) => url.clone(),
        LinkTarget::File { path, line, column } => format!(
            "file {}{}{}",
            path.display(),
            line.map(|l| format!(":{l}")).unwrap_or_default(),
            column.map(|c| format!(":{c}")).unwrap_or_default()
        ),
        LinkTarget::Server(uri) => format!("server {uri}"),
    }
}
