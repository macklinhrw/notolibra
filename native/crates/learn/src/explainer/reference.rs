//! The visual reference agents read (`visual_format`, docs/learn-visuals.md →
//! For the agent): a short core, and topics read one at a time. Every word
//! is cut from two documents by their headings, so the documents and the
//! tool can't drift:
//!
//! - docs/learn-explainer-format.md: each topic is whole `##` sections of it;
//! - docs/learn-visual-reference.md: the core's own sections (`## Core`) and
//!   the cookbook (`## Examples`, the topic `examples`).
//!
//! A code block in them is tagged ```` ```js example ```` or ```` ```html
//! example ```` (a whole visual: the app's Learn check and
//! `scripts/learn/explainer_reference.test.mjs` draw every one and ask for
//! no problems) or ```` ```js fragment ```` (not a whole figure; not drawn).
//! The tags are taken off what an agent reads.

/// docs/learn-explainer-format.md, as built into the app.
pub const FORMAT: &str = include_str!("../../../../../docs/learn-explainer-format.md");
/// docs/learn-visual-reference.md, as built into the app.
pub const REFERENCE: &str = include_str!("../../../../../docs/learn-visual-reference.md");

/// Which document a section is cut from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Format,
    Reference,
}
use Source::{Format, Reference};

/// The two documents (the built-in ones, or a checkout's while its examples are being written).
#[derive(Clone, Copy)]
pub struct Docs<'a> {
    pub format: &'a str,
    pub reference: &'a str,
}

pub const DOCS: Docs<'static> = Docs { format: FORMAT, reference: REFERENCE };

/// A topic: its name, and the sections it is cut from (each a heading's
/// line; the section runs to the next heading of its level or higher).
pub struct Topic {
    pub name: &'static str,
    pub sections: &'static [(Source, &'static str)],
}

/// What `visual_format` answers with no topic: the reference document's
/// `## Core`, with the format's table of what each part mimics in its place.
pub const CORE: &[(Source, &str)] = &[
    (Reference, "### A visual"),
    (Reference, "### A figure program"),
    (Reference, "### Colours"),
    (Format, "## What each part mimics"),
    (Reference, "### Which picture for which idea"),
    (Reference, "### Check, then show"),
    (Reference, "### Five examples"),
    (Reference, "### Topics"),
];

/// The topics, in the order the core's index lists them.
pub const TOPICS: &[Topic] = &[
    Topic { name: "page", sections: &[(Format, "## Text and layout"), (Format, "## Figures")] },
    Topic { name: "shapes", sections: &[(Format, "## Shapes")] },
    Topic { name: "colour", sections: &[(Format, "## Colour")] },
    Topic { name: "interaction", sections: &[(Format, "## Pointer handlers")] },
    Topic { name: "motion", sections: &[(Format, "## Motion")] },
    Topic { name: "layout", sections: &[(Format, "## Layout")] },
    Topic { name: "charts", sections: &[(Format, "## Charts")] },
    Topic { name: "kits", sections: &[(Format, "## Components in the drawing")] },
    Topic { name: "3d", sections: &[(Format, "## 3D")] },
    Topic { name: "examples", sections: &[(Reference, "## Examples")] },
];

/// Other words for a topic an agent may write.
const ALIASES: &[(&str, &str)] = &[
    ("color", "colour"),
    ("colors", "colour"),
    ("colours", "colour"),
    ("shape", "shapes"),
    ("svg", "shapes"),
    ("interactions", "interaction"),
    ("handlers", "interaction"),
    ("pointer", "interaction"),
    ("animation", "motion"),
    ("gsap", "motion"),
    ("chart", "charts"),
    ("plotly", "charts"),
    ("chartjs", "charts"),
    ("chart.js", "charts"),
    ("kit", "kits"),
    ("graphs", "kits"),
    ("three", "3d"),
    ("three.js", "3d"),
    ("threejs", "3d"),
    ("example", "examples"),
    ("cookbook", "examples"),
    ("html", "page"),
    ("controls", "page"),
    ("text", "page"),
];

fn fence(line: &str) -> Option<&str> {
    let bare = line.trim_start();
    bare.starts_with("```").then(|| bare.trim_start_matches('`').trim())
}

fn level(line: &str) -> Option<usize> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    (hashes > 0 && line[hashes..].starts_with(' ')).then_some(hashes)
}

/// The section under `heading` (a heading's whole line): from it to the next
/// heading of its level or higher, outside code blocks. `None` when the
/// document has no such heading.
pub fn section<'a>(doc: &'a str, heading: &str) -> Option<&'a str> {
    let own = level(heading)?;
    let (mut start, mut inside, mut at) = (None, false, 0);
    for line in doc.split_inclusive('\n') {
        let text = line.trim_end_matches(['\n', '\r']);
        if fence(text).is_some() {
            inside = !inside;
        } else if !inside {
            match start {
                None if text == heading => start = Some(at),
                Some(from) if level(text).is_some_and(|l| l <= own) => return Some(doc[from..at].trim_end()),
                _ => {}
            }
        }
        at += line.len();
    }
    start.map(|from| doc[from..].trim_end())
}

impl Docs<'_> {
    fn of(&self, source: Source) -> &str {
        match source {
            Format => self.format,
            Reference => self.reference,
        }
    }

    fn cut(&self, sections: &[(Source, &str)]) -> String {
        sections.iter().filter_map(|(source, heading)| section(self.of(*source), heading)).collect::<Vec<_>>().join("\n\n")
    }

    /// The core, as written (its examples still tagged).
    pub fn core_source(&self) -> String {
        self.cut(CORE)
    }

    /// A topic's text, as written.
    pub fn topic_source(&self, name: &str) -> Option<String> {
        TOPICS.iter().find(|t| t.name == name).map(|t| self.cut(t.sections))
    }

    /// The core as an agent reads it.
    pub fn core(&self) -> String {
        untagged(&self.core_source())
    }

    /// A topic as an agent reads it.
    pub fn topic(&self, name: &str) -> Option<String> {
        self.topic_source(name).map(|text| untagged(&text))
    }

    /// The core's index of topics (`### Topics`).
    pub fn index(&self) -> String {
        section(self.reference, "### Topics").unwrap_or_default().to_owned()
    }

    /// What `visual_format` answers: the core with no `topic`; one topic or
    /// several (`"charts, 3d"`) whole; for a name that isn't a topic, the list.
    pub fn answer(&self, topic: Option<&str>) -> String {
        let asked: Vec<String> = topic
            .unwrap_or_default()
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .map(|w| w.trim_matches(|c: char| c == '"' || c == '\'' || c == '`').to_lowercase())
            .filter(|w| !w.is_empty() && w != "and")
            .collect();
        if asked.is_empty() {
            return self.core();
        }
        let (mut known, mut unknown): (Vec<&str>, Vec<String>) = (Vec::new(), Vec::new());
        for word in &asked {
            let name = ALIASES.iter().find(|(alias, _)| alias == word).map_or(word.as_str(), |(_, name)| name);
            match TOPICS.iter().find(|t| t.name == name) {
                Some(topic) if !known.contains(&topic.name) => known.push(topic.name),
                Some(_) => {}
                None if name == "core" || name == "index" || name == "topics" => {}
                None => unknown.push(word.clone()),
            }
        }
        let mut out = Vec::new();
        if !unknown.is_empty() {
            let names: Vec<&str> = TOPICS.iter().map(|t| t.name).collect();
            out.push(format!(
                "No topic {}. The topics are {} (several at once: \"charts, 3d\"); no topic gives the core.\n\n{}",
                unknown.iter().map(|u| format!("\"{u}\"")).collect::<Vec<_>>().join(", "),
                names.join(", "),
                self.index()
            ));
        }
        if known.is_empty() && unknown.is_empty() {
            return self.core();
        }
        out.extend(known.iter().filter_map(|name| self.topic(name)));
        out.join("\n\n")
    }

    /// Every example of the core and the topics: whole visuals, as
    /// `html_render` would be given them.
    pub fn examples(&self) -> Vec<Example> {
        let mut out = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let parts = std::iter::once(("core", self.core_source())).chain(TOPICS.iter().map(|t| (t.name, self.cut(t.sections))));
        for (topic, text) in parts {
            let (mut heading, mut block, mut n): (String, Option<(String, Vec<&str>)>, usize) = (String::new(), None, 0);
            for line in text.lines() {
                match (fence(line), block.as_mut()) {
                    (Some(_), Some(_)) => {
                        let (tag, lines) = block.take().unwrap_or_default();
                        let code = lines.join("\n");
                        let html = match tag.as_str() {
                            "html example" => Some(code),
                            "js example" => Some(figures_of(&code)),
                            _ => None,
                        };
                        // The same block reached through two topics is one example.
                        if let Some(html) = html.filter(|html| !seen.contains(html)) {
                            n += 1;
                            seen.push(html.clone());
                            out.push(Example { topic, title: heading.clone(), n, html });
                        }
                    }
                    (Some(tag), None) => block = Some((tag.to_owned(), Vec::new())),
                    (None, Some((_, lines))) => lines.push(line),
                    (None, None) => {
                        if level(line).is_some() {
                            heading = line.trim_start_matches('#').trim().to_owned();
                        }
                    }
                }
            }
        }
        out
    }

    /// Code blocks in the core and the topics whose tag isn't one of the three: (topic, the tag).
    pub fn untagged_blocks(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        let parts = std::iter::once(("core", self.core_source())).chain(TOPICS.iter().map(|t| (t.name, self.cut(t.sections))));
        for (topic, text) in parts {
            let mut inside = false;
            for line in text.lines() {
                if let Some(tag) = fence(line) {
                    if !inside && !["html example", "js example", "js fragment", "html fragment"].contains(&tag) {
                        out.push((topic, tag.to_owned()));
                    }
                    inside = !inside;
                }
            }
        }
        out
    }
}

/// A whole visual from the reference.
#[derive(Clone, Debug)]
pub struct Example {
    /// `"core"`, or the topic it is in.
    pub topic: &'static str,
    /// The heading it stands under.
    pub title: String,
    /// Its place among its topic's examples, from 1.
    pub n: usize,
    /// The visual's content, as `html_preview` and `html_render` take it.
    pub html: String,
}

impl Example {
    /// A name for files and figure ids: `charts-2`.
    pub fn slug(&self) -> String {
        format!("{}-{}", self.topic, self.n)
    }

    /// Its content with an id on every `<figure>` that has none (`ex-charts-2-a`), for a page of many examples.
    pub fn with_ids(&self) -> String {
        let mut out = String::new();
        let (mut rest, mut k) = (self.html.as_str(), 0u8);
        while let Some(at) = rest.find("<figure") {
            let after = &rest[at + 7..];
            let tag_end = after.find('>').unwrap_or(0);
            out.push_str(&rest[..at + 7]);
            if after.starts_with([' ', '>']) && !after[..tag_end].contains(" id=") {
                out.push_str(&format!(" id=\"ex-{}-{}\"", self.slug(), (b'a' + k) as char));
            }
            k += 1;
            rest = after;
        }
        out.push_str(rest);
        out
    }
}

/// A block of figure programs (each starting `figure(` at a line's start) as a visual: a `<figure>` each.
fn figures_of(code: &str) -> String {
    let mut figures: Vec<Vec<&str>> = Vec::new();
    for line in code.lines() {
        if line.starts_with("figure(") || figures.is_empty() {
            figures.push(Vec::new());
        }
        if let Some(last) = figures.last_mut() {
            last.push(line);
        }
    }
    figures.iter().map(|lines| format!("<figure>\n<script>\n{}\n</script>\n</figure>", lines.join("\n"))).collect::<Vec<_>>().join("\n")
}

/// The text without the examples' tags (```` ```js example ```` reads ```` ```js ````).
fn untagged(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        match fence(body).and_then(|tag| tag.strip_suffix(" example").or_else(|| tag.strip_suffix(" fragment"))) {
            Some(language) => {
                out.push_str(&body[..body.len() - body.trim_start().len()]);
                out.push_str("```");
                out.push_str(language);
                out.push_str(&line[body.len()..]);
            }
            None => out.push_str(line),
        }
    }
    out
}

/// The built-in reference's answer (`visual_format`).
pub fn answer(topic: Option<&str>) -> String {
    DOCS.answer(topic)
}

/// The built-in reference's examples.
pub fn examples() -> Vec<Example> {
    DOCS.examples()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> usize {
        text.split_whitespace().count()
    }

    #[test]
    fn the_core_and_every_topic_resolve() {
        for (source, heading) in CORE.iter().chain(TOPICS.iter().flat_map(|t| t.sections.iter())) {
            let doc = DOCS.of(*source);
            assert!(section(doc, heading).is_some_and(|text| words(text) > 20), "{source:?} lacks a section {heading:?}");
        }
        let core = DOCS.core();
        assert!(words(&core) <= 2950, "the core is {} words; it should stay near 2,900", words(&core));
        for part in ["html_preview", "html_render", "| Topic |", "figure(", "f.plot", "Which picture"] {
            assert!(core.contains(part), "the core lacks {part:?}");
        }
        for topic in TOPICS {
            let text = DOCS.topic(topic.name).unwrap_or_default();
            assert!(words(&text) > 150, "the topic {} is {} words", topic.name, words(&text));
            assert!(
                !text.contains("```js example") && !text.contains("```html example") && !text.contains("```js fragment"),
                "{}: an example's tag is left in",
                topic.name
            );
            // Its first line of prose names what it mimics, in bold.
            let first = text.lines().find(|line| !line.trim().is_empty() && level(line).is_none()).unwrap_or_default();
            assert!(
                first.contains("**") && (first.contains("mimic") || first.contains("takes ")),
                "the topic {}'s first line doesn't name what it mimics: {first:?}",
                topic.name
            );
        }
    }

    /// The core's sections are the reference document's `## Core`, whole and in order, with the format's table among them.
    #[test]
    fn the_core_is_the_reference_documents_core_section() {
        let core = section(REFERENCE, "## Core").expect("## Core");
        let mut headings = Vec::new();
        let mut inside = false;
        for line in core.lines() {
            if fence(line).is_some() {
                inside = !inside;
            } else if !inside && level(line) == Some(3) {
                headings.push(line);
            }
        }
        let cut: Vec<&str> = CORE.iter().filter(|(source, _)| *source == Reference).map(|(_, heading)| *heading).collect();
        assert_eq!(headings, cut);
    }

    /// The index in the core names the topics, each with a line, in order.
    #[test]
    fn the_index_lists_the_topics() {
        let index = DOCS.index();
        let rows: Vec<&str> = index.lines().filter(|l| l.starts_with("| `")).filter_map(|l| l.split('`').nth(1)).collect();
        let names: Vec<&str> = TOPICS.iter().map(|t| t.name).collect();
        assert_eq!(rows, names, "docs/learn-visual-reference.md → Topics lists other topics than `reference::TOPICS`");
        // The format's table sends each part to a topic that is one.
        let table = section(FORMAT, "## What each part mimics").unwrap_or_default();
        let mut sent = 0;
        for row in table.lines().filter(|l| l.starts_with("| ") && !l.starts_with("| Part") && !l.starts_with("|--")) {
            let topic = row.trim_end_matches('|').trim_end().rsplit('|').next().unwrap_or_default().trim().trim_matches('`');
            assert!(names.contains(&topic), "\"What each part mimics\" sends a row to the topic {topic:?}: {row}");
            sent += 1;
        }
        assert!(sent >= 16, "{sent} rows");
    }

    #[test]
    fn visual_format_answers_the_core_topics_and_the_list() {
        assert_eq!(answer(None), DOCS.core());
        assert_eq!(answer(Some("  ")), DOCS.core());
        assert_eq!(answer(Some("charts")), DOCS.topic("charts").unwrap());
        let two = answer(Some("charts, 3d"));
        assert!(two.starts_with("## Charts") && two.contains("\n## 3D\n"), "{}", &two[..80]);
        assert_eq!(answer(Some("3D and Charts")), format!("{}\n\n{}", DOCS.topic("3d").unwrap(), DOCS.topic("charts").unwrap()));
        assert_eq!(answer(Some("color")), DOCS.topic("colour").unwrap());
        let unknown = answer(Some("fonts"));
        assert!(
            unknown.starts_with(
                "No topic \"fonts\". The topics are page, shapes, colour, interaction, motion, layout, charts, kits, 3d, examples"
            ),
            "{unknown}"
        );
        assert!(unknown.contains("| `kits` |"));
        let mixed = answer(Some("fonts, kits"));
        assert!(mixed.starts_with("No topic \"fonts\"") && mixed.contains("## Components in the drawing"));
    }

    /// Every method the engine gives `f` is named in a topic: the core's in the topic its table says, a module's in its own.
    #[test]
    fn every_method_of_f_is_named_in_its_topic() {
        let topics: Vec<(&str, String)> = TOPICS.iter().map(|t| (t.name, DOCS.topic(t.name).unwrap_or_default())).collect();
        let text_of = |name: &str| {
            topics
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, text)| text.as_str())
                .unwrap_or_else(|| panic!("the engine names a topic {name:?} that isn't one"))
        };
        let named = |text: &str, method: &str| {
            let call = format!("f.{method}");
            text.match_indices(&call).any(|(i, _)| !text[i + call.len()..].starts_with(|c: char| c.is_alphanumeric()))
        };
        let engine = crate::explainer::ENGINE;
        // The core's table: topic → names.
        let core = engine[0].1;
        let table = &core[core.find("const TOPICS = {};").expect("core.js's TOPICS")..];
        let table = &table[..table.find("})) for").expect("the table's end")];
        let mut checked = 0;
        for line in table.lines().filter(|l| l.contains(": '")) {
            let (topic, names) = line.trim().split_once(": '").unwrap();
            for method in names.trim_end_matches(',').trim_end_matches('\'').split(' ') {
                assert!(
                    named(text_of(topic), method),
                    "f.{method} is the core's, in the topic {topic:?} by its table, and that topic doesn't name it"
                );
                checked += 1;
            }
        }
        // Each module's methods (`    f.name = …`), in the topics its `extend` calls name.
        for (file, source) in &engine[1..] {
            let own: Vec<&str> = source.match_indices("{ topic: '").filter_map(|(i, _)| source[i + 10..].split('\'').next()).collect();
            assert!(!own.is_empty(), "{file} names no topic");
            for (i, _) in source.match_indices("    f.") {
                let rest = &source[i + 6..];
                let len = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(0);
                if rest[len..].starts_with(" = ") {
                    let method = &rest[..len];
                    assert!(
                        own.iter().any(|topic| named(text_of(topic), method)),
                        "f.{method} is {file}'s, and none of its topics ({own:?}) names it"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 80, "{checked} methods");
        // And the file check's list, whole: named somewhere.
        for method in crate::explainer::METHODS {
            assert!(topics.iter().any(|(_, text)| named(text, method)), "f.{method} is in no topic");
        }
    }

    /// An engine error that sends an agent to `visual_format topic "…"` names a topic there is.
    #[test]
    fn the_engines_errors_name_real_topics() {
        let names: Vec<&str> = TOPICS.iter().map(|t| t.name).collect();
        let mut found = 0;
        for (file, source) in crate::explainer::ENGINE {
            let mut check = |topic: &str, how: &str| {
                assert!(names.contains(&topic), "{file} names the topic {topic:?} ({how}), which visual_format doesn't have: {names:?}");
                found += 1;
            };
            for (i, _) in source.match_indices("visual_format topic \"") {
                let topic = source[i + 21..].split('"').next().unwrap_or_default();
                // `${where}`: a topic from the tables checked below.
                if !topic.starts_with("${") {
                    check(topic, "an error's text");
                }
            }
            for (i, _) in source.match_indices("{ topic: '") {
                check(source[i + 10..].split('\'').next().unwrap_or_default(), "extend");
            }
            if *file == "core.js" {
                let table = &source[source.find("const TOPICS = {};").unwrap()..source.find("function missingMethod").unwrap()];
                // The table's keys, and each `INSTEAD` entry's topic (`], 'charts']`).
                for line in table.lines().filter(|l| l.contains(": '") && !l.contains("[[")) {
                    check(line.trim().split(':').next().unwrap_or_default(), "TOPICS");
                }
                for (i, _) in table.match_indices("], '") {
                    check(table[i + 4..].split('\'').next().unwrap_or_default(), "INSTEAD");
                }
            }
        }
        assert!(found > 30, "{found} topics named");
    }

    /// Every code block of the reference says what it is, and every example is a visual the format's check passes.
    #[test]
    fn the_references_examples_are_whole_visuals() {
        assert_eq!(
            DOCS.untagged_blocks(),
            Vec::<(&str, String)>::new(),
            "a code block in the reference is tagged neither `example` nor `fragment`"
        );
        let examples = examples();
        let count = |topic: &str| examples.iter().filter(|e| e.topic == topic).count();
        assert_eq!(count("core"), 6, "the core has its figure program and five examples");
        assert!((15..=22).contains(&count("examples")), "the cookbook has {} examples", count("examples"));
        for topic in ["page", "motion", "layout", "charts", "kits", "3d"] {
            assert!(count(topic) >= 1, "the topic {topic} has no example");
        }
        for example in &examples {
            let (page, notes) = crate::explainer::visual::page_with_notes(&example.with_ids(), &example.title);
            let problems: Vec<String> = crate::explainer::check(&page).into_iter().filter(|p| !p.contains("components.js")).collect();
            assert!(problems.is_empty() && notes.is_empty(), "{} ({}): {problems:?} {notes:?}", example.slug(), example.title);
            // Colours are the palette's names, never hex.
            let hex = example.html.match_indices('#').any(|(i, _)| {
                let digits = example.html[i + 1..].bytes().take_while(u8::is_ascii_hexdigit).count();
                [3, 4, 6, 8].contains(&digits) && example.html[i + 1 + digits..].starts_with(['\'', '"'])
            });
            assert!(!hex, "{}: an example writes a hex colour", example.slug());
        }
    }

    #[test]
    fn sections_end_at_the_next_heading_of_their_level_outside_code() {
        let doc = "# T\n\n## A\none\n```md\n## not a heading\n```\n### A1\ntwo\n## B\nthree\n";
        assert_eq!(section(doc, "## A"), Some("## A\none\n```md\n## not a heading\n```\n### A1\ntwo"));
        assert_eq!(section(doc, "### A1"), Some("### A1\ntwo"));
        assert_eq!(section(doc, "## B"), Some("## B\nthree"));
        assert_eq!(section(doc, "## C"), None);
        assert_eq!(untagged("```js example\nx\n```\n  ```html fragment\n```"), "```js\nx\n```\n  ```html\n```");
        assert_eq!(
            figures_of("figure(a);\nfigure(b, () => {\n  x;\n});"),
            "<figure>\n<script>\nfigure(a);\n</script>\n</figure>\n<figure>\n<script>\nfigure(b, () => {\n  x;\n});\n</script>\n</figure>"
        );
    }
}
