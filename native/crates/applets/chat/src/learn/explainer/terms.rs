//! Term links' definitions (`<term-link>`, docs/learn-explainer-format.md):
//! the lesson's `Content/Terminology.md`, read into entries. A term is found
//! by an entry's bold label (`- **Upstream gradient**: …`) or its heading
//! (`## Upstream gradient`, the paragraph under it), ignoring case, a
//! parenthesised aside in the label ("Gradient (`node.grad`)") and a plural
//! "s"; a label with " / " names each of its terms.

use learn::explainer::doc::{Inline, Inlines};

pub const FILE: &str = "Terminology.md";

#[derive(Debug, Default)]
pub struct Terms {
    /// Each entry's label (as written) and its definition (Markdown).
    pub entries: Vec<(String, String)>,
}

fn normal(text: &str) -> String {
    text.replace('`', "").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The names a label goes by.
fn names(label: &str) -> Vec<String> {
    let mut out = vec![normal(label)];
    let mut bare = String::new();
    let mut inner = Vec::new();
    let mut depth = 0;
    let mut current = String::new();
    for ch in label.chars() {
        match ch {
            '(' => {
                depth += 1;
                if depth == 1 {
                    current.clear();
                    continue;
                }
            }
            ')' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    inner.push(current.clone());
                    continue;
                }
            }
            _ => {}
        }
        if depth == 0 {
            bare.push(ch);
        } else {
            current.push(ch);
        }
    }
    out.push(normal(&bare));
    out.extend(inner.iter().map(|i| normal(i)));
    for part in bare.split(" / ") {
        out.push(normal(part));
    }
    out.retain(|n| !n.is_empty());
    out
}

impl Terms {
    pub fn parse(markdown: &str) -> Terms {
        let mut entries = Vec::new();
        let body = match markdown.strip_prefix("---\n").and_then(|rest| rest.find("\n---").map(|end| &rest[end + 4..])) {
            Some(after) => after,
            None => markdown,
        };
        let lines: Vec<&str> = body.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i].trim();
            // A heading: the paragraph under it.
            if let Some(heading) = line.strip_prefix("## ").or_else(|| line.strip_prefix("### ")).or_else(|| line.strip_prefix("#### ")) {
                let mut text = Vec::new();
                let mut j = i + 1;
                while j < lines.len() && !lines[j].trim_start().starts_with('#') {
                    let l = lines[j].trim();
                    if l.is_empty() && !text.is_empty() {
                        break;
                    }
                    if !l.is_empty() && l != "---" {
                        text.push(l);
                    }
                    j += 1;
                }
                if !text.is_empty() {
                    entries.push((heading.trim().to_owned(), text.join(" ")));
                }
                i += 1;
                continue;
            }
            // A bold label: `- **Label**: definition` (or without the dash).
            let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).unwrap_or(line);
            if let Some(rest) = item.strip_prefix("**")
                && let Some(end) = rest.find("**")
            {
                let label = rest[..end].trim().trim_end_matches(':');
                let after = rest[end + 2..].trim_start();
                let definition = after
                    .strip_prefix(':')
                    .or_else(|| after.strip_prefix('—'))
                    .or_else(|| after.strip_prefix("–"))
                    .or_else(|| after.strip_prefix("- "))
                    .map(str::trim);
                if let Some(definition) = definition {
                    let mut text = definition.to_owned();
                    // Continuation lines, indented under the item.
                    let mut j = i + 1;
                    while j < lines.len()
                        && lines[j].starts_with("  ")
                        && !lines[j].trim().is_empty()
                        && !lines[j].trim_start().starts_with("- ")
                    {
                        text.push(' ');
                        text.push_str(lines[j].trim());
                        j += 1;
                    }
                    entries.push((label.to_owned(), text));
                }
            }
            i += 1;
        }
        Terms { entries }
    }

    /// The entry for `term`: its label and definition.
    pub fn find(&self, term: &str) -> Option<&(String, String)> {
        let wanted = normal(term);
        let singular = wanted.strip_suffix('s').map(str::to_owned);
        let matches = |n: &String| *n == wanted || singular.as_ref() == Some(n) || format!("{n}s") == wanted;
        self.entries.iter().find(|(label, _)| names(label).iter().any(matches))
    }
}

/// A definition's Markdown as the format's inlines: bold, italic, code and
/// math; wiki links as their text.
pub fn inlines(markdown: &str) -> Inlines {
    fn text(out: &mut Inlines, t: &str) {
        if t.is_empty() {
            return;
        }
        if let Some(Inline::Text(last)) = out.last_mut() {
            last.push_str(t);
        } else {
            out.push(Inline::Text(t.to_owned()));
        }
    }
    fn parse(s: &str) -> Inlines {
        let mut out = Vec::new();
        let mut rest = s;
        while !rest.is_empty() {
            let next = rest.find(['`', '*', '$', '[', '_']);
            let Some(at) = next else {
                text(&mut out, rest);
                break;
            };
            text(&mut out, &rest[..at]);
            let tail = &rest[at..];
            let closed = |open: &str, close: &str| {
                tail.strip_prefix(open)
                    .and_then(|inner| inner.find(close).filter(|e| *e > 0).map(|e| (inner[..e].to_owned(), open.len() + e + close.len())))
            };
            if let Some((inner, len)) = closed("`", "`") {
                out.push(Inline::Code(vec![Inline::Text(inner)]));
                rest = &tail[len..];
            } else if let Some((inner, len)) = closed("**", "**") {
                out.push(Inline::Bold(parse(&inner)));
                rest = &tail[len..];
            } else if let Some((inner, len)) = closed("*", "*").or_else(|| closed("_", "_")) {
                out.push(Inline::Italic(parse(&inner)));
                rest = &tail[len..];
            } else if let Some((inner, len)) = closed("$", "$") {
                out.push(Inline::Math(inner));
                rest = &tail[len..];
            } else if let Some((inner, len)) = closed("[[", "]]") {
                let shown = inner.split_once('|').map_or(inner.as_str(), |(_, s)| s).to_owned();
                text(&mut out, &shown);
                rest = &tail[len..];
            } else {
                text(&mut out, &tail[..1]);
                rest = &tail[1..];
            }
        }
        out
    }
    parse(markdown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_are_found_by_label_or_heading() {
        let md = "---\ndate: x\n---\n# Terminology\n\n- **Upstream gradient**: the gradient of `out`.\n- **Gradient (`node.grad`)**: dL/d(node).\n- **Routes / swaps**: shorthand.\n\n## Leaf node\n\nA node no operation produced.\n";
        let terms = Terms::parse(md);
        assert_eq!(terms.find("upstream gradient").map(|e| e.1.as_str()), Some("the gradient of `out`."));
        assert_eq!(terms.find("gradients").map(|e| e.0.as_str()), Some("Gradient (`node.grad`)"));
        assert_eq!(terms.find("node.grad").map(|e| e.0.as_str()), Some("Gradient (`node.grad`)"));
        assert_eq!(terms.find("swaps").map(|e| e.0.as_str()), Some("Routes / swaps"));
        assert_eq!(terms.find("Leaf node").map(|e| e.1.as_str()), Some("A node no operation produced."));
        assert!(terms.find("tensor").is_none());
        assert_eq!(
            inlines("a `b` **c**"),
            vec![
                Inline::Text("a ".into()),
                Inline::Code(vec![Inline::Text("b".into())]),
                Inline::Text(" ".into()),
                Inline::Bold(vec![Inline::Text("c".into())])
            ]
        );
    }
}

impl crate::learn::pane::LearnPane {
    /// The term link under the pointer changed (from one term link to
    /// another, or off one).
    pub fn explainer_term_hover(
        &mut self,
        from: Option<(String, gpui_kit::Bounds<gpui_kit::Pixels>)>,
        to: Option<(String, gpui_kit::Bounds<gpui_kit::Pixels>)>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let Some(state) = self.explainer.as_ref() else { return };
        let mut hover = state.term_hover.borrow_mut();
        if to.is_some() && *hover == to {
            return;
        }
        match to {
            Some(t) => *hover = Some(t),
            None if hover.as_ref().map(|h| h.1) == from.map(|f| f.1) => *hover = None,
            None => return,
        }
        cx.notify();
    }

    /// The lesson's terminology (`Terminology.md` beside the explainer), read once.
    pub fn explainer_terms(&self) -> Option<std::rc::Rc<Terms>> {
        let state = self.explainer.as_ref()?;
        if let Some(terms) = state.terms.borrow().as_ref() {
            return Some(terms.clone());
        }
        let folder = state.path.rsplit_once('/').map_or("", |(f, _)| f);
        let file = self.vault.as_ref()?.join(folder).join(FILE);
        let terms = std::rc::Rc::new(std::fs::read_to_string(file).map(|md| Terms::parse(&md)).unwrap_or_default());
        *state.terms.borrow_mut() = Some(terms.clone());
        Some(terms)
    }

    /// The hovered term's card: its definition, or that it isn't in the terminology.
    pub(super) fn term_card(&self, draw: &super::view::Draw, _window: &mut gpui_kit::Window) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::*;
        let state = self.explainer.as_ref()?;
        let (term, bounds) = state.term_hover.borrow().clone()?;
        let terms = self.explainer_terms().unwrap_or_default();
        let found = terms.find(&term);
        let pal = draw.pal;
        let title = super::view::Text { weight: FontWeight::BOLD, ..draw.ui_text(15., 21.) };
        let body = super::view::Text { color: pal.ink, ..draw.ui_text(14., 21.) };
        let content = draw.unselectable(|| match found {
            Some((label, definition)) => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(draw.paragraph(&inlines(label), &title, super::flow::Align::Left))
                .child(draw.paragraph(&inlines(definition), &body, super::flow::Align::Left))
                .into_any_element(),
            None => div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(draw.paragraph(&[Inline::Text(term.clone())], &title, super::flow::Align::Left))
                .child(div().text_size(px(14.)).text_color(pal.muted).child("Not in the terminology."))
                .into_any_element(),
        });
        let c = draw.c;
        let card = ui::floating_surface(&c).w(px(380.)).px(px(14.)).py(px(10.)).child(content);
        Some(
            deferred(
                anchored()
                    .position(point(bounds.left(), bounds.bottom() + px(6.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(ui::floating(ui::themed(c.floating_scope(), card), ui::radius::LG)),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}
