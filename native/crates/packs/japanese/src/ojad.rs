//! OJAD (the Online Japanese Accent Dictionary) as a second opinion on the
//! pack's pitch accents, for the audit only: remlang's
//! `scripts/lib/ojadPitchAudit.ts` ported. The page's HTML is parsed for its
//! word rows (`tr#word_*`), headwords (`.midashi_word`) and the dictionary
//! form's morae (`.katsuyo_jisho_js .katsuyo_proc .katsuyo_accent [class^=mola_]`,
//! the drop at `.accent_top`). Nothing here fetches; `examples/pitch_audit.rs`
//! does, only when asked (`--ojad`).

use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use crate::kana::katakana_to_hiragana;

pub const SEARCH_URL_PREFIX: &str = "https://www.gavo.t.u-tokyo.ac.jp/ojad/search/index/display:print/sortprefix:accent/narabi1:kata_asc/narabi2:accent_asc/narabi3:mola_asc/yure:visible/curve:visible/details:visible/limit:20/word:";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Matches,
    ReadingMismatch,
    AccentMismatch,
    NoOjadMatch,
    OjadAmbiguous,
    OjadParseUncertain,
    OjadFetchError,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccentVariant {
    pub reading: String,
    pub accent_number: u8,
    pub mora_texts: Vec<String>,
    pub raw_mora_classes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WordEntry {
    pub headword: String,
    pub accent_variants: Vec<AccentVariant>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Parsed {
    pub entries: Vec<WordEntry>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LocalPitch {
    pub canonical_form: Option<String>,
    pub canonical_reading: Option<String>,
    pub display_reading: Option<String>,
    pub accent_numbers: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntrySummary {
    pub headword: String,
    pub readings: Vec<String>,
    pub accent_numbers: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub status: Status,
    pub local_accents: Vec<u8>,
    pub ojad_entries: Vec<EntrySummary>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

pub fn search_url(term: &str) -> String {
    let mut out = String::from(SEARCH_URL_PREFIX);
    for b in term.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(b) {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The term to search OJAD for: the displayed reading, else the reading, else the form.
pub fn lookup_term(local: &LocalPitch) -> Option<String> {
    [
        &local.display_reading,
        &local.canonical_reading,
        &local.canonical_form,
    ]
    .into_iter()
    .find_map(|v| normalize_text(v.as_deref()))
}

// A small HTML tree, enough for OJAD's markup.

#[derive(Debug)]
enum Node {
    Element {
        name: String,
        attrs: Vec<(String, String)>,
        children: Vec<usize>,
    },
    Text(String),
}

struct Dom {
    nodes: Vec<Node>,
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let chars: Vec<char> = tag.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '/') {
            i += 1;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' && chars[i] != '/' {
            i += 1;
        }
        let name: String = chars[start..i].iter().collect::<String>().to_lowercase();
        if name.is_empty() {
            i += 1;
            continue;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let q = chars[i];
                i += 1;
                let s = i;
                while i < chars.len() && chars[i] != q {
                    i += 1;
                }
                value = chars[s..i].iter().collect();
                i += 1;
            } else {
                let s = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                value = chars[s..i].iter().collect();
            }
        }
        attrs.push((name, value));
    }
    attrs
}

fn decode_entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

impl Dom {
    fn parse(html: &str) -> Dom {
        let mut nodes = vec![Node::Element {
            name: "#root".into(),
            attrs: Vec::new(),
            children: Vec::new(),
        }];
        let mut stack: Vec<usize> = vec![0];
        let mut rest = html;
        let push_child = |nodes: &mut Vec<Node>, parent: usize, node: Node| {
            let id = nodes.len();
            nodes.push(node);
            if let Node::Element { children, .. } = &mut nodes[parent] {
                children.push(id);
            }
            id
        };
        while !rest.is_empty() {
            let Some(lt) = rest.find('<') else {
                let parent = *stack.last().expect("root");
                push_child(&mut nodes, parent, Node::Text(decode_entities(rest)));
                break;
            };
            if lt > 0 {
                let parent = *stack.last().expect("root");
                push_child(&mut nodes, parent, Node::Text(decode_entities(&rest[..lt])));
            }
            rest = &rest[lt..];
            if rest.starts_with("<!--") {
                rest = rest.find("-->").map(|i| &rest[i + 3..]).unwrap_or("");
                continue;
            }
            let Some(gt) = rest.find('>') else { break };
            let tag = &rest[1..gt];
            rest = &rest[gt + 1..];
            if tag.starts_with('!') || tag.starts_with('?') {
                continue;
            }
            if let Some(close) = tag.strip_prefix('/') {
                let name = close.trim().to_lowercase();
                if let Some(pos) = stack.iter().rposition(
                    |&i| matches!(&nodes[i], Node::Element { name: n, .. } if *n == name),
                ) && pos > 0
                {
                    stack.truncate(pos);
                }
                continue;
            }
            let name_end = tag
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(tag.len());
            let name = tag[..name_end].to_lowercase();
            let attrs = parse_attrs(&tag[name_end..]);
            let parent = *stack.last().expect("root");
            let id = push_child(
                &mut nodes,
                parent,
                Node::Element {
                    name: name.clone(),
                    attrs,
                    children: Vec::new(),
                },
            );
            if name == "script" || name == "style" {
                let end = format!("</{name}");
                rest = rest.find(&end).map(|i| &rest[i..]).unwrap_or("");
                continue;
            }
            if !tag.ends_with('/') && !VOID.contains(&name.as_str()) {
                stack.push(id);
            }
        }
        Dom { nodes }
    }

    fn attr(&self, id: usize, key: &str) -> Option<&str> {
        match &self.nodes[id] {
            Node::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str()),
            Node::Text(_) => None,
        }
    }

    fn classes(&self, id: usize) -> Vec<&str> {
        self.attr(id, "class")
            .map(|c| c.split_whitespace().collect())
            .unwrap_or_default()
    }

    fn has_class(&self, id: usize, class: &str) -> bool {
        self.classes(id).contains(&class)
    }

    fn name(&self, id: usize) -> &str {
        match &self.nodes[id] {
            Node::Element { name, .. } => name,
            Node::Text(_) => "#text",
        }
    }

    fn descendants(&self, id: usize, pred: &dyn Fn(usize) -> bool) -> Vec<usize> {
        let mut out = Vec::new();
        if let Node::Element { children, .. } = &self.nodes[id] {
            for &c in children {
                if matches!(self.nodes[c], Node::Element { .. }) {
                    if pred(c) {
                        out.push(c);
                    }
                    out.extend(self.descendants(c, pred));
                }
            }
        }
        out
    }

    fn text(&self, id: usize) -> String {
        match &self.nodes[id] {
            Node::Text(t) => t.clone(),
            Node::Element { children, .. } => children.iter().map(|&c| self.text(c)).collect(),
        }
    }

    fn trimmed_text(&self, id: usize) -> String {
        self.text(id)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn normalize_text(v: Option<&str>) -> Option<String> {
    let n: String = v?.nfkc().collect::<String>().trim().to_string();
    if n.is_empty() { None } else { Some(n) }
}

fn kana_for_comparison(v: Option<&str>) -> Option<String> {
    normalize_text(v).map(|n| katakana_to_hiragana(&n).split_whitespace().collect())
}

fn unique_sorted(mut v: Vec<u8>) -> Vec<u8> {
    v.sort_unstable();
    v.dedup();
    v
}

/// remlang's `parseOjadSearchHtml`.
pub fn parse_search_html(html: &str) -> Parsed {
    let dom = Dom::parse(html);
    let rows = dom.descendants(0, &|i| {
        dom.name(i) == "tr" && dom.attr(i, "id").is_some_and(|v| v.starts_with("word_"))
    });
    let mut out = Parsed::default();
    for &row in &rows {
        let row_id = dom.attr(row, "id").unwrap_or("unknown").to_string();
        let headword = dom
            .descendants(row, &|i| dom.has_class(i, "midashi_word"))
            .first()
            .and_then(|&h| normalize_text(Some(&dom.trimmed_text(h))));
        let jisho = dom
            .descendants(row, &|i| dom.has_class(i, "katsuyo_jisho_js"))
            .first()
            .copied();
        let (Some(headword), Some(jisho)) = (headword, jisho) else {
            out.warnings
                .push(format!("row-missing-headword-or-jisho:{row_id}"));
            continue;
        };
        let mut variants: Vec<AccentVariant> = Vec::new();
        for proc_node in dom.descendants(jisho, &|i| dom.has_class(i, "katsuyo_proc")) {
            let Some(&accent) = dom
                .descendants(proc_node, &|i| dom.has_class(i, "katsuyo_accent"))
                .first()
            else {
                continue;
            };
            let morae = dom.descendants(accent, &|i| {
                dom.classes(i).iter().any(|c| c.starts_with("mola_"))
            });
            if morae.is_empty() {
                continue;
            }
            let texts: Vec<String> = morae
                .iter()
                .map(|&m| {
                    let chars = dom.descendants(m, &|i| dom.has_class(i, "char"));
                    if chars.is_empty() {
                        dom.trimmed_text(m)
                    } else {
                        chars.iter().map(|&c| dom.trimmed_text(c)).collect()
                    }
                })
                .collect();
            let reading: String = texts.concat();
            if reading.is_empty() {
                continue;
            }
            let top = morae.iter().position(|&m| dom.has_class(m, "accent_top"));
            let v = AccentVariant {
                reading,
                accent_number: top.map(|t| t as u8 + 1).unwrap_or(0),
                mora_texts: texts,
                raw_mora_classes: morae.iter().map(|&m| dom.classes(m).join(" ")).collect(),
            };
            if !variants
                .iter()
                .any(|x| x.reading == v.reading && x.accent_number == v.accent_number)
            {
                variants.push(v);
            }
        }
        if variants.is_empty() {
            out.warnings
                .push(format!("row-without-accent-variants:{row_id}"));
            continue;
        }
        out.entries.push(WordEntry {
            headword,
            accent_variants: variants,
        });
    }
    if rows.is_empty() {
        out.warnings.push("no-word-rows".into());
    }
    out
}

fn summary(e: &WordEntry) -> EntrySummary {
    let mut readings: Vec<String> = e
        .accent_variants
        .iter()
        .map(|v| v.reading.clone())
        .collect();
    readings.sort();
    readings.dedup();
    EntrySummary {
        headword: e.headword.clone(),
        readings,
        accent_numbers: unique_sorted(e.accent_variants.iter().map(|v| v.accent_number).collect()),
    }
}

/// remlang's `compareLocalPitchAgainstOjad`; `fetch_error` when the page couldn't be had.
pub fn compare(local: &LocalPitch, parsed: &Parsed, fetch_error: Option<&str>) -> Comparison {
    let local_accents = unique_sorted(local.accent_numbers.clone());
    let make = |status, entries: Vec<EntrySummary>, warnings: Vec<String>| Comparison {
        status,
        local_accents: local_accents.clone(),
        ojad_entries: entries,
        warnings,
        error: None,
    };
    if let Some(e) = fetch_error {
        return Comparison {
            status: Status::OjadFetchError,
            local_accents,
            ojad_entries: Vec::new(),
            warnings: parsed.warnings.clone(),
            error: Some(e.to_string()),
        };
    }
    let form = normalize_text(local.canonical_form.as_deref());
    let readings: Vec<String> = [
        kana_for_comparison(local.canonical_reading.as_deref()),
        kana_for_comparison(local.display_reading.as_deref()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let reading_hit = |v: &AccentVariant| {
        readings.contains(&kana_for_comparison(Some(&v.reading)).unwrap_or_default())
    };
    let exact_headword: Vec<&WordEntry> = match &form {
        Some(f) => parsed
            .entries
            .iter()
            .filter(|e| normalize_text(Some(&e.headword)).as_deref() == Some(f.as_str()))
            .collect(),
        None => Vec::new(),
    };
    let exact: Vec<&WordEntry> = exact_headword
        .iter()
        .copied()
        .filter(|e| readings.is_empty() || e.accent_variants.iter().any(reading_hit))
        .collect();
    let reading_matches: Vec<&WordEntry> = parsed
        .entries
        .iter()
        .filter(|e| e.accent_variants.iter().any(reading_hit))
        .collect();
    let exact_accents = unique_sorted(
        exact
            .iter()
            .flat_map(|e| {
                e.accent_variants
                    .iter()
                    .filter(|v| readings.is_empty() || reading_hit(v))
                    .map(|v| v.accent_number)
            })
            .collect(),
    );
    let warnings = parsed.warnings.clone();
    if !exact.is_empty() {
        let hit = exact_accents.iter().any(|a| local_accents.contains(a));
        return make(
            if hit {
                Status::Matches
            } else {
                Status::AccentMismatch
            },
            exact.iter().map(|e| summary(e)).collect(),
            warnings,
        );
    }
    if !exact_headword.is_empty() {
        return make(
            Status::ReadingMismatch,
            exact_headword.iter().map(|e| summary(e)).collect(),
            warnings,
        );
    }
    if form.is_some() && !reading_matches.is_empty() {
        let status = if reading_matches.len() > 1 {
            Status::OjadAmbiguous
        } else {
            Status::NoOjadMatch
        };
        return make(
            status,
            reading_matches.iter().map(|e| summary(e)).collect(),
            warnings,
        );
    }
    if reading_matches.len() > 1 {
        return make(
            Status::OjadAmbiguous,
            reading_matches.iter().map(|e| summary(e)).collect(),
            warnings,
        );
    }
    if let Some(e) = reading_matches.first() {
        let s = summary(e);
        let status = if s.accent_numbers.iter().any(|a| local_accents.contains(a)) {
            Status::Matches
        } else {
            Status::OjadAmbiguous
        };
        return make(status, vec![s], warnings);
    }
    let other: Vec<String> = warnings
        .into_iter()
        .filter(|w| w != "no-word-rows")
        .collect();
    if !other.is_empty() {
        return make(Status::OjadParseUncertain, Vec::new(), other);
    }
    make(Status::NoOjadMatch, Vec::new(), Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, headword: &str, procs: &[&[(&str, bool)]]) -> String {
        let procs: String = procs
            .iter()
            .map(|morae| {
                let n = morae.len();
                let spans: String = morae
                    .iter()
                    .enumerate()
                    .map(|(i, (c, top))| format!(r#"<span class="{}mola_-{}"><span class="inner"><span class="char">{c}</span></span></span>"#, if *top { "accent_top " } else { "" }, n - i))
                    .collect();
                format!(r#"<div class="katsuyo_proc"><p><span class="katsuyo_accent"><span class="accented_word">{spans}</span></span></p></div>"#)
            })
            .collect();
        format!(
            r#"<tr id="{id}"><td class="midashi"><div class="midashi_wrapper"><p class="midashi_word">{headword}</p></div></td><td class="katsuyo katsuyo_jisho_js">{procs}</td></tr>"#
        )
    }

    /// remlang's fixture: 碌 (heiban), 六 (2), 歯科 (1 and 2).
    fn fixture() -> String {
        format!(
            "<!DOCTYPE html><html><body><table id=\"word_table\"><tbody>{}{}{}</tbody></table></body></html>",
            row("word_11875", "碌", &[&[("ろ", false), ("く", false)]]),
            row("word_11876", "六", &[&[("ろ", false), ("く", true)]]),
            row(
                "word_6601",
                "歯科",
                &[
                    &[("し", true), ("か", false)],
                    &[("し", false), ("か", true)]
                ]
            ),
        )
    }

    #[test]
    fn parses_headwords_and_accents() {
        let p = parse_search_html(&fixture());
        assert!(p.warnings.is_empty());
        assert_eq!(p.entries.len(), 3);
        let roku = p.entries.iter().find(|e| e.headword == "六").unwrap();
        assert_eq!(
            roku.accent_variants
                .iter()
                .map(|v| (v.reading.as_str(), v.accent_number))
                .collect::<Vec<_>>(),
            vec![("ろく", 2)]
        );
        let shika = p.entries.iter().find(|e| e.headword == "歯科").unwrap();
        let mut a: Vec<u8> = shika
            .accent_variants
            .iter()
            .map(|v| v.accent_number)
            .collect();
        a.sort();
        assert_eq!(a, vec![1, 2]);
        let roku_plain = p.entries.iter().find(|e| e.headword == "碌").unwrap();
        assert_eq!(roku_plain.accent_variants[0].accent_number, 0);
    }

    #[test]
    fn compares_matching_reading_accent_and_missing() {
        let p = parse_search_html(&fixture());
        let local = |form: &str, reading: &str, accents: &[u8]| LocalPitch {
            canonical_form: Some(form.into()),
            canonical_reading: Some(reading.into()),
            display_reading: Some(reading.into()),
            accent_numbers: accents.to_vec(),
        };
        assert_eq!(
            compare(&local("六", "ろく", &[2]), &p, None).status,
            Status::Matches
        );
        assert_eq!(
            compare(&local("六", "ろく", &[1]), &p, None).status,
            Status::AccentMismatch
        );
        assert_eq!(
            compare(&local("六", "む", &[1]), &p, None).status,
            Status::ReadingMismatch
        );
        assert_eq!(
            compare(&local("猫", "ねこ", &[1]), &p, None).status,
            Status::NoOjadMatch
        );
        assert_eq!(
            compare(&local("六", "ろく", &[2]), &p, Some("HTTP 500")).status,
            Status::OjadFetchError
        );
        assert_eq!(
            lookup_term(&local("六", "ろく", &[2])).as_deref(),
            Some("ろく")
        );
        assert!(search_url("ろく").ends_with("word:%E3%82%8D%E3%81%8F"));
    }
}
