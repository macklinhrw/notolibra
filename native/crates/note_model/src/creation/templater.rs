//! `src/creation/templater-compatibility.ts`: a small, explicit template
//! language covering the Templater idioms the inspected vault uses. It
//! never evaluates JavaScript from a vault: anything outside the supported
//! patterns fails before a note is written (docs/note-creation.md,
//! "Replaceable Templater compatibility adapter").
//!
//! Supported: `{{title}}`, `{{date[:format]}}`, `{{time[:format]}}`;
//! `tp.file.title`; quoted-format `tp.file.creation_date`; `tp.date.now`
//! with a day offset and optional file-title date arguments; numbered
//! `tp.file.cursor` (the lowest number receives the caret); the Untitled
//! title-prompt idiom; `let x = await tp.system.prompt(...) ?? "default"`;
//! static JSON-array suggesters; `tR += variable`; template-literal
//! variables and static `tp.file.move` destinations.
//!
//! Offsets are UTF-8 byte offsets (the TypeScript's are UTF-16).

use super::moment;
use chrono::{Duration, NaiveDateTime};
use std::collections::HashMap;
use std::sync::LazyLock;

/// `TemplateContext`.
#[derive(Clone, Debug)]
pub struct TemplateContext {
    pub title: String,
    /// The note's date: the requested day for periodic notes, else `now`.
    pub date: NaiveDateTime,
    pub now: NaiveDateTime,
    pub date_format: String,
    pub time_format: String,
    pub values: HashMap<String, String>,
}

/// `TemplateField`: a prompt or suggester the creation dialog asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateField {
    pub name: String,
    pub label: String,
    pub options: Option<Vec<String>>,
}

/// `RenderedTemplate`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedTemplate {
    pub content: String,
    /// The first cursor's byte offset in `content`.
    pub cursor: Option<usize>,
    pub fields: Vec<TemplateField>,
    /// A static `tp.file.move` target, with `.md`.
    pub destination: Option<String>,
}

pub const UNSUPPORTED_SCRIPT: &str = "This template uses unsupported Templater scripting. Use a plain Markdown template, date/title/cursor expressions, simple prompts, or a static move. No note was created.";
pub const UNCLOSED: &str = "Unclosed or unsupported Templater expression. No note was created.";

fn re(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("template pattern")
}

fn fancy(pattern: &str) -> fancy_regex::Regex {
    fancy_regex::Regex::new(pattern).expect("template pattern")
}

// JavaScript's `\w` is ASCII; `.` stops at line terminators.
static EXECUTION: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?s)<%\*(.*?)(-?)%>(\r?\n)?"));
static OUTPUT_BLOCK: LazyLock<regex::Regex> = LazyLock::new(|| re(r"^\s*tR\s*\+="));
static EXPRESSION: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?s)<%(.*?)%>"));
static COMMENT: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?m)^\s*//[^\n]*"));
static TITLE_IDIOM: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(
        r#"let title\s*=\s*tp\.file\.title\s*;?\s*if\s*\(title\.startsWith\(["']Untitled["']\)\)\s*\{\s*title\s*=\s*await tp\.system\.prompt\(["'][^"']*["']\)\s*\?\?\s*["']Untitled["'];\s*await tp\.file\.rename\(`\$\{title\}`\);\s*\}"#,
    )
});
static TITLE_LET: LazyLock<regex::Regex> = LazyLock::new(|| re(r"let title\s*=\s*tp\.file\.title\s*;?"));
static PROMPT: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy(r#"let ([A-Za-z0-9_]+)\s*=\s*await tp\.system\.prompt\((["'])([^\n\r]*?)\2\)\s*\?\?\s*(["'])([^\n\r]*?)\4\s*;"#)
});
static SUGGESTER: LazyLock<regex::Regex> = LazyLock::new(|| {
    re(r#"let ([A-Za-z0-9_]+)\s*=\s*await tp\.system\.suggester\(\s*(\[(?s:.*?)\])\s*,\s*(\[(?s:.*?)\])\s*\)\s*\?\?\s*"([^"]*)"\s*;"#)
});
static LITERAL: LazyLock<regex::Regex> = LazyLock::new(|| re(r"let ([A-Za-z0-9_]+)\s*=\s*`([^`]*)`\s*;?"));
static RENAME: LazyLock<regex::Regex> = LazyLock::new(|| re(r"await tp\.file\.rename\(title\)\s*;"));
static MOVE: LazyLock<regex::Regex> = LazyLock::new(|| re(r"await tp\.file\.move\(`([^`]*)`\)\s*;"));
static INTERPOLATION: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\$\{([^}]+)\}"));
static CREATION_DATE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| fancy(r#"^tp\.file\.creation_date\(\s*(["'])([^\n\r]*?)\1\s*\)$"#));
static DATE_NOW: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy(r#"^tp\.date\.now\(\s*(["'])([^\n\r]*?)\1(?:\s*,\s*(-?\d+))?(?:\s*,\s*tp\.file\.title\s*,\s*(["'])([^\n\r]*?)\4)?\s*\)$"#)
});
static OUTPUT: LazyLock<regex::Regex> = LazyLock::new(|| re(r"^\*\s*tR\s*\+=\s*([A-Za-z0-9_]+)\s*;?$"));
static CURSOR: LazyLock<regex::Regex> = LazyLock::new(|| re(r"^tp\.file\.cursor\(\s*([0-9]*)\s*\)$"));
static CORE: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\{\{(title|date|time)(?::([^}]+))?\}\}"));
static MARKER: LazyLock<regex::Regex> = LazyLock::new(|| re("\u{0}CURSOR\u{0}([0-9]+)\u{0}CURSOR\u{0}"));

/// Replaces every match of `pattern` with `f`'s text, stopping at the
/// first error (`String.prototype.replace` with a throwing callback).
fn replace_all(
    text: &str,
    pattern: &regex::Regex,
    mut f: impl FnMut(&regex::Captures) -> Result<String, String>,
) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for captures in pattern.captures_iter(text) {
        let whole = captures.get(0).unwrap();
        out.push_str(&text[last..whole.start()]);
        out.push_str(&f(&captures)?);
        last = whole.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

fn replace_all_fancy(
    text: &str,
    pattern: &fancy_regex::Regex,
    mut f: impl FnMut(&fancy_regex::Captures<str>) -> Result<String, String>,
) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for captures in pattern.captures_iter(text) {
        let captures = captures.map_err(|error| error.to_string())?;
        let whole = captures.get(0).unwrap();
        out.push_str(&text[last..whole.start()]);
        out.push_str(&f(&captures)?);
        last = whole.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

struct Renderer<'a> {
    context: &'a TemplateContext,
    variables: HashMap<String, String>,
    fields: Vec<TemplateField>,
    destination: Option<String>,
}

impl Renderer<'_> {
    /// `dateCall`: `tp.file.creation_date("…")` and `tp.date.now(…)`.
    fn date_call(&self, expression: &str) -> Option<String> {
        if let Ok(Some(creation)) = CREATION_DATE.captures(expression) {
            return Some(moment::format(self.context.now, &creation[2]));
        }
        if let Ok(Some(now)) = DATE_NOW.captures(expression) {
            let base = if now.get(4).is_some() { self.context.date } else { self.context.now };
            let days: i64 = now.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            return Some(moment::format(base + Duration::days(days), &now[2]));
        }
        None
    }

    fn interpolate(&self, value: &str) -> Result<String, String> {
        replace_all(value, &INTERPOLATION, |captures| {
            let expression = captures[1].trim();
            self.variables
                .get(expression)
                .cloned()
                .or_else(|| self.date_call(expression))
                .ok_or_else(|| format!("Unsupported template expression: {}", &captures[1]))
        })
    }

    /// `program`: an execution block, which may only set up the supported
    /// variables, prompts and move.
    fn program(&mut self, input: &str) -> Result<String, String> {
        let code = COMMENT.replace_all(input, "");
        let code = code.trim();
        // The common title prompt/rename idiom is fulfilled by the creation
        // dialog's title.
        let code = TITLE_IDIOM.replace_all(code, "");
        let code = TITLE_LET.replace_all(&code, "").into_owned();
        let code = replace_all_fancy(&code, &PROMPT, |captures| {
            let name = captures[1].to_owned();
            self.fields.push(TemplateField { name: name.clone(), label: captures[3].to_owned(), options: None });
            let value = self.context.values.get(&name).cloned().unwrap_or_else(|| captures[5].to_owned());
            self.variables.insert(name, value);
            Ok(String::new())
        })?;
        let code = replace_all(&code, &SUGGESTER, |captures| {
            let name = captures[1].to_owned();
            let options: Vec<String> = serde_json::from_str::<serde_json::Value>(&captures[3])
                .ok()
                .and_then(|value| {
                    value.as_array().map(|items| items.iter().map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>())
                })
                .flatten()
                .ok_or_else(|| "Invalid template choices.".to_owned())?;
            self.fields.push(TemplateField { name: name.clone(), label: name.clone(), options: Some(options) });
            let value = self.context.values.get(&name).cloned().unwrap_or_else(|| captures[4].to_owned());
            self.variables.insert(name, value);
            Ok(String::new())
        })?;
        let code = replace_all(&code, &LITERAL, |captures| {
            let value = self.interpolate(&captures[2])?;
            self.variables.insert(captures[1].to_owned(), value);
            Ok(String::new())
        })?;
        let code = RENAME.replace_all(&code, "").into_owned();
        let code = replace_all(&code, &MOVE, |captures| {
            self.destination = Some(format!("{}.md", self.interpolate(&captures[1])?));
            Ok(String::new())
        })?;
        if !code.trim().is_empty() {
            return Err(UNSUPPORTED_SCRIPT.into());
        }
        Ok(String::new())
    }
}

/// `renderTemplate(source, context)`.
pub fn render_template(source: &str, context: &TemplateContext) -> Result<RenderedTemplate, String> {
    let mut renderer = Renderer {
        context,
        variables: HashMap::from([("title".to_owned(), context.title.clone())]),
        fields: Vec::new(),
        destination: None,
    };
    const MARK: &str = "\u{0}CURSOR\u{0}";
    let mut cursor_rank = u64::MAX;
    // Execution blocks set up the supported variables before output.
    let content = replace_all(source, &EXECUTION, |captures| {
        let body = &captures[1];
        if OUTPUT_BLOCK.is_match(body) {
            return Ok(captures[0].to_owned());
        }
        let out = renderer.program(body)?;
        let newline = if captures[2].is_empty() { captures.get(3).map_or("", |m| m.as_str()) } else { "" };
        Ok(out + newline)
    })?;
    let content = replace_all(&content, &EXPRESSION, |captures| {
        let expression = captures[1].trim();
        if let Some(output) = OUTPUT.captures(expression)
            && let Some(value) = renderer.variables.get(&output[1])
        {
            return Ok(value.clone());
        }
        if expression == "tp.file.title" {
            return Ok(renderer.variables["title"].clone());
        }
        if let Some(date) = renderer.date_call(expression) {
            return Ok(date);
        }
        if let Some(cursor) = CURSOR.captures(expression) {
            let rank = if cursor[1].is_empty() { 1 } else { cursor[1].parse().unwrap_or(u64::MAX) };
            if rank < cursor_rank {
                cursor_rank = rank;
                return Ok(format!("{MARK}{rank}{MARK}"));
            }
            return Ok(String::new());
        }
        Err(format!("Unsupported template expression: {expression}"))
    })?;
    let content = replace_all(&content, &CORE, |captures| {
        let format = captures.get(2).map(|m| m.as_str());
        Ok(match &captures[1] {
            "title" => renderer.variables["title"].clone(),
            "date" => moment::format(context.date, format.unwrap_or(&context.date_format)),
            _ => moment::format(context.now, format.unwrap_or(&context.time_format)),
        })
    })?;
    if content.contains("<%") {
        return Err(UNCLOSED.into());
    }
    let mut cursor = None;
    let mut removed = 0;
    let content = replace_all(&content, &MARKER, |captures| {
        let whole = captures.get(0).unwrap();
        if captures[1].parse::<u64>().ok() == Some(cursor_rank) {
            cursor = Some(whole.start() - removed);
        }
        removed += whole.len();
        Ok(String::new())
    })?;
    Ok(RenderedTemplate { content, cursor, fields: renderer.fields, destination: renderer.destination })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn context() -> TemplateContext {
        let now = NaiveDate::from_ymd_opt(2026, 9, 23).unwrap().and_hms_opt(14, 35, 0).unwrap();
        TemplateContext {
            title: "202609231435".into(),
            date: now,
            now,
            date_format: "YYYY-MM-DD".into(),
            time_format: "HH:mm".into(),
            values: HashMap::new(),
        }
    }

    pub(crate) const UNIQUE: &str = "---<%*\n// Title prompt from Templater\nlet title = tp.file.title\nif (title.startsWith(\"Untitled\")) {\n    title = await tp.system.prompt(\"Title\") ?? \"Untitled\";\n    await tp.file.rename(`${title}`);\n} %>\ndate: \"<% tp.file.creation_date(\"YYYY-MM-DD\") %>\"\ntags: [unique-note]\n---\n# <% tp.date.now(\"dddd, MMMM D\", 0, tp.file.title, \"YYYY-MM-DD\") %>\n<% tp.file.cursor(1) %>";

    #[test]
    fn renders_the_unique_note_template_without_exposing_scripts_or_losing_the_cursor() {
        let result = render_template(UNIQUE, &context()).unwrap();
        assert_eq!(result.content, "---\ndate: \"2026-09-23\"\ntags: [unique-note]\n---\n# Wednesday, September 23\n");
        assert_eq!(result.cursor, Some(result.content.len()));
    }

    #[test]
    fn uses_requested_daily_date_actual_creation_date_and_core_formats() {
        let mut context = context();
        context.date = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap().and_hms_opt(0, 0, 0).unwrap();
        let result = render_template(
            "{{title}} {{date:YYYY/MM/DD}} {{time}} <% tp.file.creation_date(\"YYYY-MM-DD\") %> <% tp.date.now(\"YYYY-MM-DD\", -1, tp.file.title, \"YYYY-MM-DD\") %>",
            &context,
        )
        .unwrap();
        assert_eq!(result.content, "202609231435 2026/01/05 14:35 2026-09-23 2026-01-04");
    }

    #[test]
    fn expands_prompts_and_static_destinations_without_evaluating_javascript() {
        let mut context = context();
        context.values.insert("link".into(), "https://example.com".into());
        let result = render_template(
            "<%* let link = await tp.system.prompt(\"Link\") ?? \"\"; await tp.file.move(`Media/${title}`); %>\n<%* tR += link %>",
            &context,
        )
        .unwrap();
        assert_eq!(result.fields, vec![TemplateField { name: "link".into(), label: "Link".into(), options: None }]);
        assert_eq!(result.destination.as_deref(), Some("Media/202609231435.md"));
        assert!(result.content.contains("https://example.com"));
    }

    #[test]
    fn maps_the_first_cursor_after_removing_earlier_higher_numbered_markers() {
        let result = render_template("a<% tp.file.cursor(2) %>b<% tp.file.cursor(1) %>c", &context()).unwrap();
        assert_eq!(result.content, "abc");
        assert_eq!(result.cursor, Some(2));
    }

    #[test]
    fn fails_explicitly_for_unknown_programs() {
        let error = render_template("<%* globalThis.test = 1 %>", &context()).unwrap_err();
        assert!(error.contains("unsupported Templater"), "{error}");
        assert!(render_template("<% tp.system.clipboard() %>", &context()).unwrap_err().contains("Unsupported template expression"));
        assert_eq!(render_template("<% tp.file.title", &context()).unwrap_err(), UNCLOSED);
    }

    #[test]
    fn suggesters_offer_static_choices() {
        let source = "<%* let kind = await tp.system.suggester([\"A\", \"B\"], [\"a\", \"b\"]) ?? \"a\"; %>\nKind: <%* tR += kind %>";
        let result = render_template(source, &context()).unwrap();
        assert_eq!(result.fields[0].options.as_deref(), Some(&["a".to_owned(), "b".to_owned()][..]));
        // The block keeps its line break, as in the TypeScript.
        assert_eq!(result.content, "\nKind: a");
        let bad = "<%* let kind = await tp.system.suggester([\"A\"], [1]) ?? \"a\"; %>";
        assert_eq!(render_template(bad, &context()).unwrap_err(), "Invalid template choices.");
    }
}
