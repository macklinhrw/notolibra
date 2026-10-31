//! Questions: the parts of a test atom (`crate::test_atom`). Each targets
//! one learning objective (a skill atom) at that objective's Bloom level,
//! has a difficulty, and records the learner's response, with what they
//! thought while solving it, once answered. The types and their format are
//! in docs/learn-questions.md.
//!
//! In the test atom's body, a question is a `##` section:
//!
//! ```markdown
//! ## Question 1
//!
//! - type: multiple-choice
//! - objective: [[Apply the chain rule]]
//! - bloom: apply
//! - difficulty: 3
//! - time: 2m
//!
//! What is the derivative of $\sin(x^2)$?
//!
//! - [ ] $\cos(x^2)$
//! - [x] $2x\cos(x^2)$
//! - [ ] $2x\sin(x^2)$
//!
//! ### Explanation
//!
//! The outer derivative, $\cos(x^2)$, times the inner one, $2x$.
//!
//! ### Response
//!
//! - answered: 2026-10-29T20:10:00Z
//! - chosen: 2
//! - correct: yes
//! - seconds: 41
//!
//! #### Thoughts
//!
//! I took the outside first, then multiplied by the inside.
//! ```
//!
//! **The types** ([`Kind`]): `multiple-choice` (`- [x]` marks the correct
//! option; graded by the app), `free-response` (`### Answer` and
//! `### Rubric`; graded by the tutor or the learner) and `code` (`language`,
//! `file`, an optional `check`, `### Starter`, `### Answer`; the code lives
//! in a real file). A `type` the app doesn't know yet is kept and shown as
//! unsupported, so new types can be added without breaking older tests.
//!
//! **Any type** may have `time` (`90s`, `5m`, `1h 10m`): a soft limit, a
//! guide that never moves on or locks the answer.
//!
//! **Responses** record the time (`seconds`, `over`), the answer (`chosen`
//! for multiple choice, else `#### Answer`), a code question's check
//! (`check`, `#### Check output`), the grade (`grade` 0–1 and `graded` by
//! `app`, `tutor` or `self`), the grader's `#### Feedback` and the learner's
//! `#### Thoughts`. Older multiple-choice responses have their thoughts as
//! plain text after the fields; they are still read.
//!
//! Pool questions (`Research/Questions/<objective>.md`, docs/learn-pipeline.md)
//! use the same format with more: `source` (shown as a small link), the
//! pool's own fields (`provenance`, `adapted`, `verified`, `repaired`,
//! `rejected`, `used`), a `### Solution` (the reference path the tutor
//! compares the learner's thoughts with), and after a distractor
//! `← misconception: …` (hidden from the learner; the tutor diagnoses with it).

use crate::atom::Bloom;
use crate::props::link_name;
use chrono::{DateTime, SecondsFormat, Utc};

/// The difficulty scale: 1 (easy) to 5 (hard), relative to the objective.
pub const DIFFICULTY: std::ops::RangeInclusive<u8> = 1..=5;
const DEFAULT_DIFFICULTY: u8 = 3;

/// The types the app can ask, by id.
pub const TYPES: [&str; 3] = ["multiple-choice", "free-response", "code"];

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Options, exactly one of them correct. Graded by the app.
    MultipleChoice { options: Vec<String>, correct: usize },
    /// A written answer (Markdown), graded against `### Answer` and
    /// `### Rubric` by the tutor or the learner.
    FreeResponse,
    /// Code written in a real file, `file` (relative to the lesson's
    /// folder), made from `starter` the first time the question opens.
    /// `check`, when given, is a command run from the file's folder when the
    /// answer is submitted. Graded by the tutor or the learner.
    Code { language: String, file: String, check: Option<String>, starter: String },
    /// A `type` this version doesn't know (kept as written).
    Unsupported(String),
}

impl Kind {
    pub fn id(&self) -> &str {
        match self {
            Kind::MultipleChoice { .. } => "multiple-choice",
            Kind::FreeResponse => "free-response",
            Kind::Code { .. } => "code",
            Kind::Unsupported(id) => id,
        }
    }

    /// Graded by the app as soon as it is answered.
    pub fn graded_by_app(&self) -> bool {
        matches!(self, Kind::MultipleChoice { .. })
    }
}

/// Who graded an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grader {
    /// The app (multiple choice).
    App,
    /// The lesson's tutor (`grade_answers`).
    Tutor,
    /// The learner (Grade it myself).
    Learner,
}

impl Grader {
    pub fn id(self) -> &'static str {
        match self {
            Grader::App => "app",
            Grader::Tutor => "tutor",
            Grader::Learner => "self",
        }
    }

    pub fn parse(text: &str) -> Option<Grader> {
        match text.trim() {
            "app" => Some(Grader::App),
            "tutor" => Some(Grader::Tutor),
            "self" | "learner" => Some(Grader::Learner),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Grader::App => "graded by the app",
            Grader::Tutor => "graded by the tutor",
            Grader::Learner => "graded by you",
        }
    }
}

/// A code question's check, run when the answer was submitted.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckRun {
    /// It exited with status 0.
    pub passed: bool,
    /// How it ended when it didn't pass: `exit 1`, `timed out after 30 s`,
    /// `couldn't start: …`.
    pub status: String,
    /// What it printed (stdout, then stderr), trimmed to [`CHECK_OUTPUT_MAX`].
    pub output: String,
}

/// The most of a check's output a response keeps.
pub const CHECK_OUTPUT_MAX: usize = 8_000;

impl CheckRun {
    fn field(&self) -> String {
        match (self.passed, self.status.is_empty()) {
            (true, _) => "pass".into(),
            (false, true) => "fail".into(),
            (false, false) => format!("fail · {}", self.status),
        }
    }

    fn parse(field: &str) -> CheckRun {
        let field = field.trim();
        let passed = field.starts_with("pass");
        let status = field.split_once('·').map(|(_, s)| s.trim().to_owned()).unwrap_or_default();
        CheckRun { passed, status, output: String::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    pub answered: Option<DateTime<Utc>>,
    /// Multiple choice: the option chosen, from 0.
    pub chosen: Option<usize>,
    /// Multiple choice: whether it is the correct option.
    pub correct: bool,
    /// How long it took, from the question shown to the answer given
    /// (time on it across visits).
    pub seconds: u32,
    /// Seconds past the question's `time`, when it went over.
    pub over: u32,
    /// Free response: what the learner wrote; code: the code as submitted.
    pub answer: String,
    /// A code question's check, if it has one and it ran.
    pub check: Option<CheckRun>,
    /// From 0 to 1, once graded (multiple choice: 1 or 0, at once).
    pub grade: Option<f32>,
    pub graded: Option<Grader>,
    /// The grader's feedback.
    pub feedback: String,
    /// What the learner thought as they solved it.
    pub thoughts: String,
}

impl Response {
    /// A multiple-choice answer: graded by the app at once.
    pub fn choice(chosen: usize, correct: bool, seconds: u32, thoughts: String) -> Response {
        Response { answered: None, chosen: Some(chosen), correct, seconds, grade: Some(if correct { 1. } else { 0. }), graded: Some(Grader::App), thoughts, ..Default::default() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    /// Its heading, as written (`Question 1`).
    pub heading: String,
    pub kind: Kind,
    /// The objective (a skill atom's name) it tests; empty when the test
    /// names only one.
    pub objective: String,
    pub bloom: Option<Bloom>,
    /// 1 to 5.
    pub difficulty: u8,
    /// The time to spend on it, in seconds (`time`): a guide, never a limit.
    pub time: Option<u32>,
    pub prompt: String,
    pub explanation: String,
    /// The reference answer (`### Answer`), shown once the test is finished.
    pub answer: String,
    /// What full credit needs (`### Rubric`).
    pub rubric: String,
    pub response: Option<Response>,
    /// Where it comes from, shown as a small link (`source`; a wiki link or URL).
    pub source: Option<String>,
    /// Each option's misconception (after `←`), for diagnosis; never shown.
    pub misconceptions: Vec<Option<String>>,
    /// The reference solution, step by step (`### Solution`).
    pub solution: String,
    /// Every `- key: value` field as written (the pool's included).
    pub fields: Vec<(String, String)>,
}

impl Question {
    /// A field's value, unquoted.
    pub fn field(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim().trim_matches('"')).filter(|v| !v.is_empty())
    }

    /// Whether the app can ask it.
    pub fn is_supported(&self) -> bool {
        !matches!(self.kind, Kind::Unsupported(_))
    }

    /// Whether `chosen` is the correct option.
    pub fn is_correct(&self, chosen: usize) -> bool {
        matches!(&self.kind, Kind::MultipleChoice { correct, .. } if *correct == chosen)
    }

    /// Its answer's grade, once graded.
    pub fn grade(&self) -> Option<f32> {
        self.response.as_ref().and_then(|r| r.grade)
    }

    /// Whether it has an answer: an option chosen, a written answer, or
    /// code submitted. A response can hold only thoughts and time (kept as
    /// the learner works, before answering, or after clearing an answer).
    pub fn is_answered(&self) -> bool {
        let Some(r) = &self.response else { return false };
        match &self.kind {
            Kind::MultipleChoice { .. } => r.chosen.is_some(),
            Kind::FreeResponse => !r.answer.trim().is_empty(),
            Kind::Code { .. } => r.answered.is_some(),
            Kind::Unsupported(_) => true,
        }
    }

    /// Answered, and waiting for a grade (the tutor's or the learner's).
    pub fn waits_for_grade(&self) -> bool {
        self.is_supported() && self.is_answered() && self.grade().is_none()
    }

    /// Why it can't be asked as written, if it can't: each type's required
    /// parts, and a `time` the app can read.
    pub fn problem(&self) -> Option<String> {
        let h = &self.heading;
        if self.prompt.trim().is_empty() {
            return Some(format!("{h}: it has no prompt."));
        }
        if let Some(time) = self.field("time")
            && parse_time(time).is_none()
        {
            return Some(format!("{h}: `time: {time}` isn't a time like 90s, 5m or 1h 10m."));
        }
        match &self.kind {
            Kind::MultipleChoice { options, .. } if options.len() < 3 => Some(format!("{h}: a multiple-choice question needs at least three options.")),
            Kind::MultipleChoice { .. } => None,
            Kind::FreeResponse if self.answer.trim().is_empty() => Some(format!("{h}: a free-response question needs `### Answer`, the reference answer the grader compares with.")),
            Kind::FreeResponse if self.rubric.trim().is_empty() => Some(format!("{h}: a free-response question needs `### Rubric`, what full credit needs (a list with weights).")),
            Kind::FreeResponse => None,
            Kind::Code { language, file, starter, .. } => {
                if language.trim().is_empty() {
                    Some(format!("{h}: a code question needs `language:` (python, rust, …)."))
                } else if file.trim().is_empty() {
                    Some(format!("{h}: a code question needs `file:`, its file's path relative to the lesson's folder."))
                } else if !is_relative_file(file) {
                    Some(format!("{h}: `file: {file}` must be a path inside the lesson's folder (relative, without `..`)."))
                } else if starter.trim().is_empty() {
                    Some(format!("{h}: a code question needs `### Starter`, the code its file starts with (a fenced block)."))
                } else if self.answer.trim().is_empty() {
                    Some(format!("{h}: a code question needs `### Answer`, the reference code."))
                } else {
                    None
                }
            }
            Kind::Unsupported(kind) => Some(format!("{h}: `type: {kind}` isn't one the app can ask ({}).", TYPES.join(", "))),
        }
    }
}

/// A path inside a folder: relative, with no `..`, no empty parts.
pub fn is_relative_file(path: &str) -> bool {
    let path = path.trim();
    !path.is_empty() && !path.starts_with('/') && !path.starts_with('~') && !path.contains('\\') && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

/// A time to spend: `90s`, `5m`, `1h 10m`, `1h10m`, `2 min`, in seconds.
pub fn parse_time(text: &str) -> Option<u32> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    let mut total: u64 = 0;
    let mut rest = text.as_str();
    let mut parts = 0;
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        if digits == 0 {
            return None;
        }
        let n: u64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let unit_len = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let unit = &rest[..unit_len];
        rest = &rest[unit_len..];
        let scale = match unit {
            "s" | "sec" | "secs" | "second" | "seconds" => 1,
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
            _ => return None,
        };
        total += n * scale;
        parts += 1;
    }
    (parts > 0 && total > 0 && total <= u64::from(u32::MAX)).then_some(total as u32)
}

/// Seconds as a clock: `4:05`, `1:02:03`.
pub fn clock(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Seconds as a time to spend, as `time` is written: `90s`, `5m`, `1h 10m`.
pub fn time_text(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h}h"));
    }
    if m > 0 {
        parts.push(format!("{m}m"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s}s"));
    }
    parts.join(" ")
}

/// Fenced code blocks, line by line (``` or ~~~, three or more, closed by
/// at least as many of the same).
#[derive(Default)]
struct Fences {
    open: Option<(u8, usize)>,
}

impl Fences {
    /// Whether `line` is a fence or inside a fenced block.
    fn step(&mut self, line: &str) -> bool {
        let t = line.trim_start();
        if let Some(&c) = t.as_bytes().first()
            && (c == b'`' || c == b'~')
        {
            let n = t.bytes().take_while(|&b| b == c).count();
            if n >= 3 {
                match self.open {
                    None => {
                        self.open = Some((c, n));
                        return true;
                    }
                    Some((oc, on)) if oc == c && n >= on && t[n..].trim().is_empty() => {
                        self.open = None;
                        return true;
                    }
                    _ => {}
                }
            }
        }
        self.open.is_some()
    }
}

/// The code inside a fenced block (the first one), or `text` itself when it
/// has none.
pub fn code_of(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some(start) = lines.iter().position(|l| {
        let t = l.trim_start();
        t.starts_with("```") || t.starts_with("~~~")
    }) else {
        return text.trim_matches('\n').to_owned();
    };
    let indent = lines[start].len() - lines[start].trim_start().len();
    let mut fences = Fences::default();
    fences.step(lines[start]);
    let mut out = Vec::new();
    for line in &lines[start + 1..] {
        let before = fences.open;
        fences.step(line);
        if before.is_some() && fences.open.is_none() {
            break;
        }
        // The fence's own indent comes off each line.
        let cut = line.len() - line.trim_start().len();
        out.push(&line[cut.min(indent)..]);
    }
    let mut code = out.join("\n");
    code.push('\n');
    code
}

/// `code` in a fenced block, its fence longer than any run of backticks in it.
pub fn fenced(code: &str, language: &str) -> String {
    let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{}\n{fence}", code.trim_end_matches('\n'))
}

/// Text the learner (or a grader) wrote, made safe to store in a question's
/// section: headings that would end the section or its response (`#` to
/// `####`, outside code blocks) become level-5 headings.
pub fn contained(text: &str) -> String {
    let mut fences = Fences::default();
    let mut out = Vec::new();
    for line in text.trim().lines() {
        if fences.step(line) {
            out.push(line.to_owned());
            continue;
        }
        let hashes = line.bytes().take_while(|&b| b == b'#').count();
        if (1..=4).contains(&hashes) && line[hashes..].starts_with(' ') {
            out.push(format!("#####{}", &line[hashes..]));
        } else {
            out.push(line.to_owned());
        }
    }
    out.join("\n")
}

/// A question's section in the body: its byte range and the question.
#[derive(Clone, Debug)]
pub struct Section {
    pub range: std::ops::Range<usize>,
    pub question: Question,
}

/// Every `##` section of `body` holding a question (one with a `type`
/// field or `- [ ]` options), in order.
pub fn sections(body: &str) -> Vec<Section> {
    let mut starts: Vec<usize> = Vec::new();
    let mut offset = 0;
    let mut fences = Fences::default();
    for line in body.split_inclusive('\n') {
        if !fences.step(line) && line.starts_with("## ") {
            starts.push(offset);
        }
        offset += line.len();
    }
    let mut out = Vec::new();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(body.len());
        if let Some(question) = parse(&body[start..end]) {
            out.push(Section { range: start..end, question });
        }
    }
    out
}

fn field(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("- ")?;
    if rest.starts_with('[') {
        return None;
    }
    let (key, value) = rest.split_once(':')?;
    let key = key.trim();
    (!key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| (key.to_lowercase(), value.trim().to_owned()))
}

/// An option: whether it is the correct one, its text, and the misconception
/// written after `←` (`- [ ] cos(3x²) ← misconception: forgot the inner derivative`).
fn option(line: &str) -> Option<(bool, String, Option<String>)> {
    let rest = line.trim_start().strip_prefix("- [")?;
    let (mark, text) = rest.split_once(']')?;
    let checked = match mark {
        "x" | "X" => true,
        " " | "" => false,
        _ => return None,
    };
    let (text, note) = match text.split_once('←') {
        Some((text, note)) => {
            let note = note.trim();
            let note = note.strip_prefix("misconception:").unwrap_or(note).trim();
            (text, (!note.is_empty()).then(|| note.to_owned()))
        }
        None => (text, None),
    };
    Some((checked, text.trim().to_owned(), note))
}

/// `lines` split at headings of `level` (`###`, `####`) outside code
/// blocks: the lines before the first, then each heading's title
/// (lowercased) and lines.
fn split_at<'a>(lines: impl Iterator<Item = &'a str>, level: usize) -> (Vec<&'a str>, Vec<(String, Vec<&'a str>)>) {
    let marker = format!("{} ", "#".repeat(level));
    let mut main = Vec::new();
    let mut subs: Vec<(String, Vec<&str>)> = Vec::new();
    let mut fences = Fences::default();
    for line in lines {
        let fenced = fences.step(line);
        if !fenced && let Some(title) = line.strip_prefix(&marker) {
            subs.push((title.trim().to_lowercase(), Vec::new()));
        } else if let Some((_, body)) = subs.last_mut() {
            body.push(line);
        } else {
            main.push(line);
        }
    }
    (main, subs)
}

/// One `##` section.
fn parse(section: &str) -> Option<Question> {
    let mut lines = section.lines();
    let heading = lines.next()?.trim_start_matches('#').trim().to_owned();
    // `###` subsections: Answer, Rubric, Starter, Explanation, Solution, Response.
    let (main, subs) = split_at(lines, 3);
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut prompt: Vec<&str> = Vec::new();
    let mut options: Vec<(bool, String, Option<String>)> = Vec::new();
    let mut fences = Fences::default();
    for line in &main {
        let fenced = fences.step(line);
        if !fenced && prompt.iter().all(|l| l.trim().is_empty()) && options.is_empty()
            && let Some(f) = field(line)
        {
            fields.push(f);
        } else if !fenced && let Some(o) = option(line) {
            options.push(o);
        } else if options.is_empty() {
            prompt.push(line);
        }
    }
    let get = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim().trim_matches('"')).filter(|v| !v.is_empty());
    let sub = |name: &str| subs.iter().find(|(t, _)| t == name).map(|(_, b)| b.join("\n").trim().to_owned()).unwrap_or_default();
    let kind = match get("type") {
        None | Some("multiple-choice") if !options.is_empty() => {
            let correct = options.iter().position(|(checked, _, _)| *checked)?;
            Kind::MultipleChoice { options: options.iter().map(|(_, t, _)| t.clone()).collect(), correct }
        }
        None => return None,
        Some("free-response") => Kind::FreeResponse,
        Some("code") => {
            let starter = sub("starter");
            Kind::Code {
                language: get("language").unwrap_or_default().to_owned(),
                file: get("file").map(|f| f.trim_matches('`').trim().to_owned()).unwrap_or_default(),
                check: get("check").map(str::to_owned),
                starter: if starter.is_empty() { String::new() } else { code_of(&starter) },
            }
        }
        Some(other) => Kind::Unsupported(other.to_owned()),
    };
    let response = subs.iter().find(|(t, _)| t == "response").and_then(|(_, body)| parse_response(body, &kind));
    Some(Question {
        heading,
        objective: get("objective").map(link_name).unwrap_or_default(),
        bloom: get("bloom").and_then(Bloom::parse),
        difficulty: get("difficulty").and_then(|d| d.parse().ok()).map_or(DEFAULT_DIFFICULTY, |d: u8| d.clamp(*DIFFICULTY.start(), *DIFFICULTY.end())),
        time: get("time").and_then(parse_time),
        prompt: prompt.join("\n").trim().to_owned(),
        explanation: sub("explanation"),
        answer: sub("answer"),
        rubric: sub("rubric"),
        response,
        source: get("source").map(str::to_owned),
        misconceptions: options.into_iter().map(|(_, _, note)| note).collect(),
        solution: sub("solution"),
        kind,
        fields,
    })
}

/// A `### Response` section's lines.
fn parse_response(body: &[&str], kind: &Kind) -> Option<Response> {
    let (main, subs) = split_at(body.iter().copied(), 4);
    let mut fields = Vec::new();
    let mut loose = Vec::new();
    for line in main {
        match field(line) {
            Some(f) if loose.iter().all(|t: &&str| t.trim().is_empty()) => fields.push(f),
            _ => loose.push(line),
        }
    }
    let get = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    let sub = |name: &str| subs.iter().find(|(t, _)| t == name).map(|(_, b)| b.join("\n").trim().to_owned());
    let mut response = Response {
        answered: get("answered").and_then(|t| DateTime::parse_from_rfc3339(&t).ok()).map(|t| t.with_timezone(&Utc)),
        seconds: get("seconds").and_then(|s| s.parse().ok()).unwrap_or(0),
        over: get("over").and_then(|s| s.parse().ok()).unwrap_or(0),
        grade: get("grade").and_then(|g| g.parse::<f32>().ok()).filter(|g| g.is_finite()).map(|g| g.clamp(0., 1.)),
        graded: get("graded").and_then(|g| Grader::parse(&g)),
        feedback: sub("feedback").unwrap_or_default(),
        // Older responses: the thoughts as plain text after the fields.
        thoughts: sub("thoughts").unwrap_or_else(|| loose.join("\n").trim().to_owned()),
        ..Default::default()
    };
    match kind {
        Kind::MultipleChoice { .. } => {
            // No `chosen`: thoughts and time only, not answered yet.
            response.grade = None;
            response.graded = None;
            if let Some(chosen) = get("chosen") {
                let chosen: usize = chosen.parse().ok()?;
                response.chosen = Some(chosen.checked_sub(1)?);
                response.correct = get("correct").is_some_and(|c| c == "yes" || c == "true");
                response.grade = Some(if response.correct { 1. } else { 0. });
                response.graded = Some(Grader::App);
            }
        }
        Kind::Code { .. } => {
            let answer = sub("answer").unwrap_or_default();
            response.answer = if answer.is_empty() { answer } else { code_of(&answer) };
        }
        _ => response.answer = sub("answer").unwrap_or_default(),
    }
    if let Some(check) = get("check") {
        let mut run = CheckRun::parse(&check);
        run.output = sub("check output").map(|o| code_of(&o).trim_end().to_owned()).unwrap_or_default();
        response.check = Some(run);
    }
    if response.graded.is_some() && response.grade.is_none() {
        response.graded = None;
    }
    Some(response)
}

/// A grade as written: `1`, `0.5`, `0.667`.
fn grade_text(grade: f32) -> String {
    let rounded = (grade.clamp(0., 1.) * 1000.).round() / 1000.;
    format!("{rounded}")
}

/// A response's `### Response` section, for a question of `kind`.
pub fn response_section(response: &Response, kind: &Kind) -> String {
    let mut out = String::from("### Response\n\n");
    if let Some(at) = response.answered {
        out.push_str(&format!("- answered: {}\n", at.to_rfc3339_opts(SecondsFormat::Secs, true)));
    }
    let choice = matches!(kind, Kind::MultipleChoice { .. });
    if choice && let Some(chosen) = response.chosen {
        out.push_str(&format!("- chosen: {}\n- correct: {}\n", chosen + 1, if response.correct { "yes" } else { "no" }));
    }
    out.push_str(&format!("- seconds: {}\n", response.seconds));
    if response.over > 0 {
        out.push_str(&format!("- over: {}\n", response.over));
    }
    if let Some(check) = &response.check {
        out.push_str(&format!("- check: {}\n", check.field()));
    }
    // Multiple choice's grade is `correct`.
    if !choice && let Some(grade) = response.grade {
        out.push_str(&format!("- grade: {}\n", grade_text(grade)));
        if let Some(by) = response.graded {
            out.push_str(&format!("- graded: {}\n", by.id()));
        }
    }
    let mut part = |title: &str, text: &str| {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n#### {title}\n\n{}\n", text.trim_end()));
        }
    };
    match kind {
        Kind::Code { language, .. } if !response.answer.trim().is_empty() => part("Answer", &fenced(&response.answer, language)),
        Kind::MultipleChoice { .. } => {}
        _ => part("Answer", &contained(&response.answer)),
    }
    if let Some(check) = &response.check
        && !check.output.trim().is_empty()
    {
        part("Check output", &fenced(&check.output, ""));
    }
    part("Feedback", &contained(&response.feedback));
    part("Thoughts", &contained(&response.thoughts));
    out
}

/// The byte range of `text`'s `### <title>` subsection (to the next `###`
/// heading outside code blocks, or the end).
fn subsection(text: &str, title: &str) -> Option<std::ops::Range<usize>> {
    let mut start = None;
    let mut offset = 0;
    let mut fences = Fences::default();
    for line in text.split_inclusive('\n') {
        if !fences.step(line) && line.starts_with("### ") {
            if start.is_some() {
                return start.map(|s| s..offset);
            }
            if line.trim()[4..].trim().eq_ignore_ascii_case(title) {
                start = Some(offset);
            }
        }
        offset += line.len();
    }
    start.map(|s| s..text.len())
}

/// `body` with the `index`th question's response written (replacing one
/// already there), everything else as it was.
pub fn with_response(body: &str, index: usize, response: &Response) -> Option<String> {
    let section = sections(body).into_iter().nth(index)?;
    let text = &body[section.range.clone()];
    // The old response goes; the new one ends the question's section.
    let kept = match subsection(text, "Response") {
        Some(range) => format!("{}{}", &text[..range.start], &text[range.end..]),
        None => text.to_owned(),
    };
    let mut next = kept.trim_end_matches('\n').to_owned();
    next.push_str("\n\n");
    next.push_str(&response_section(response, &section.question.kind));
    if section.range.end < body.len() {
        next.push('\n');
    }
    Some(format!("{}{}{}", &body[..section.range.start], next, &body[section.range.end..]))
}

/// `body` with the `index`th question's answer graded: its grade (0 to 1),
/// who graded it and their feedback (kept when `feedback` is empty).
/// Refuses a question with no answer, or one the app grades.
pub fn with_grade(body: &str, index: usize, grade: f32, by: Grader, feedback: &str) -> Result<String, String> {
    let section = sections(body).into_iter().nth(index).ok_or_else(|| format!("There is no question {}.", index + 1))?;
    let q = &section.question;
    if q.kind.graded_by_app() {
        return Err(format!("{}: multiple choice is graded by the app.", q.heading));
    }
    if !q.is_supported() {
        return Err(format!("{}: its type ({}) isn't supported.", q.heading, q.kind.id()));
    }
    let mut response = q.response.clone().filter(|_| q.is_answered()).ok_or_else(|| format!("{}: it hasn't been answered.", q.heading))?;
    if !grade.is_finite() || !(0. ..=1.).contains(&grade) {
        return Err(format!("{}: a grade is from 0 to 1.", q.heading));
    }
    response.grade = Some(grade);
    response.graded = Some(by);
    if !feedback.trim().is_empty() {
        response.feedback = feedback.trim().to_owned();
    }
    with_response(body, index, &response).ok_or_else(|| "Couldn't write the grade.".into())
}

/// A template question for a test written by hand.
pub fn template(number: usize, objective: &str, bloom: Option<Bloom>) -> String {
    format!(
        "## Question {number}\n\n- type: multiple-choice\n- objective: [[{objective}]]\n- bloom: {}\n- difficulty: {DEFAULT_DIFFICULTY}\n\nWrite the question here.\n\n- [ ] A wrong option\n- [x] The correct option\n- [ ] Another wrong option\n- [ ] A third wrong option\n\n### Explanation\n\nWhy the correct option is correct, and why each other one isn't.\n",
        bloom.unwrap_or(Bloom::Apply).id()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "# Quiz\n\nRead each question.\n\n## Question 1\n\n- type: multiple-choice\n- objective: [[Apply the chain rule]]\n- bloom: apply\n- difficulty: 4\n\nWhat is the derivative of $\\sin(x^2)$?\n\n- [ ] $\\cos(x^2)$\n- [x] $2x\\cos(x^2)$\n- [ ] $2x\\sin(x^2)$\n\n### Explanation\n\nOuter times inner.\n\n## Question 2\n\n- type: drag-to-order\n- objective: [[Apply the chain rule]]\n\nOrder the steps.\n\n## Notes\n\nNot a question.\n";

    const MIXED: &str = "# Quiz\n\n## Question 1\n\n- type: free-response\n- objective: [[Chain rule]]\n- bloom: understand\n- difficulty: 3\n- time: 5m\n\nWhy does `o.grad` multiply the local derivative?\n\n### Answer\n\nThe chain rule: upstream times local.\n\n### Rubric\n\n- Names the chain rule (0.5).\n- Says why (0.5).\n\n### Explanation\n\nA nudge is scaled.\n\n## Question 2\n\n- type: code\n- objective: [[Chain rule]]\n- difficulty: 4\n- language: python\n- file: Exercises/Quiz/neuron.py\n- check: python3 check_neuron.py\n- time: 1h 10m\n\nWrite `Neuron.__call__`.\n\n### Starter\n\n```python\nclass Neuron:\n    ### the call\n    def __call__(self, x):\n        ...\n```\n\n### Answer\n\n```python\nclass Neuron:\n    def __call__(self, x):\n        return sum(x)\n```\n";

    #[test]
    fn reads_questions_and_keeps_unknown_types() {
        let found = sections(BODY);
        assert_eq!(found.len(), 2);
        let q = &found[0].question;
        assert_eq!(q.heading, "Question 1");
        assert_eq!(q.kind, Kind::MultipleChoice { options: vec!["$\\cos(x^2)$".into(), "$2x\\cos(x^2)$".into(), "$2x\\sin(x^2)$".into()], correct: 1 });
        assert_eq!((q.objective.as_str(), q.bloom, q.difficulty, q.time), ("Apply the chain rule", Some(Bloom::Apply), 4, None));
        assert_eq!(q.prompt, "What is the derivative of $\\sin(x^2)$?");
        assert_eq!(q.explanation, "Outer times inner.");
        assert!(q.response.is_none() && q.is_correct(1) && !q.is_correct(0));
        assert_eq!(found[1].question.kind, Kind::Unsupported("drag-to-order".into()));
        assert!(!found[1].question.is_supported());
        assert!(found[1].question.problem().is_some_and(|p| p.contains("drag-to-order")));
    }

    #[test]
    fn reads_free_response_and_code() {
        let found = sections(MIXED);
        assert_eq!(found.len(), 2);
        let free = &found[0].question;
        assert_eq!(free.kind, Kind::FreeResponse);
        assert_eq!(free.time, Some(300));
        assert_eq!(free.answer, "The chain rule: upstream times local.");
        assert!(free.rubric.starts_with("- Names the chain rule (0.5)."));
        assert_eq!(free.problem(), None);
        let code = &found[1].question;
        assert_eq!(
            code.kind,
            Kind::Code {
                language: "python".into(),
                file: "Exercises/Quiz/neuron.py".into(),
                check: Some("python3 check_neuron.py".into()),
                // A `###` comment inside the starter's code block stays code.
                starter: "class Neuron:\n    ### the call\n    def __call__(self, x):\n        ...\n".into(),
            }
        );
        assert_eq!(code.time, Some(4200));
        assert!(code.answer.contains("return sum(x)"));
        assert_eq!(code.problem(), None);
        // Each type's required parts.
        let no_rubric = MIXED.replace("### Rubric\n\n- Names the chain rule (0.5).\n- Says why (0.5).\n\n", "");
        assert!(sections(&no_rubric)[0].question.problem().is_some_and(|p| p.contains("Rubric")));
        let outside = MIXED.replace("file: Exercises/Quiz/neuron.py", "file: ../neuron.py");
        assert!(sections(&outside)[1].question.problem().is_some_and(|p| p.contains("inside the lesson's folder")));
        let bad_time = MIXED.replace("time: 5m", "time: soon");
        assert!(sections(&bad_time)[0].question.problem().is_some_and(|p| p.contains("time")));
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("90s"), Some(90));
        assert_eq!(parse_time("5m"), Some(300));
        assert_eq!(parse_time("1h 10m"), Some(4200));
        assert_eq!(parse_time("1h10m"), Some(4200));
        assert_eq!(parse_time("2 min"), Some(120));
        assert_eq!(parse_time("90"), None);
        assert_eq!(parse_time("soon"), None);
        assert_eq!(parse_time(""), None);
        assert_eq!((clock(65), clock(3725), time_text(4200), time_text(90)), ("1:05".into(), "1:02:05".into(), "1h 10m".into(), "1m 30s".into()));
    }

    #[test]
    fn writes_and_rewrites_a_response() {
        let at = DateTime::parse_from_rfc3339("2026-10-29T20:10:00Z").unwrap().with_timezone(&Utc);
        let response = Response { answered: Some(at), ..Response::choice(1, true, 41, "Outside first,\nthen the inside.".into()) };
        let body = with_response(BODY, 0, &response).unwrap();
        let found = sections(&body);
        assert_eq!(found[0].question.response.as_ref(), Some(&response));
        assert_eq!(found[0].question.explanation, "Outer times inner.");
        assert!(found[1].question.response.is_none());
        assert!(body.contains("## Notes\n\nNot a question.\n"));
        assert!(body.contains("- chosen: 2\n- correct: yes\n- seconds: 41\n"));
        // Answered again: replaced, not added.
        let again = Response { thoughts: String::new(), ..Response::choice(0, false, 41, String::new()) };
        let again = Response { answered: Some(at), ..again };
        let body = with_response(&body, 0, &again).unwrap();
        assert_eq!(body.matches("### Response").count(), 1);
        assert_eq!(sections(&body)[0].question.response.as_ref(), Some(&again));
        assert_eq!(sections(&body)[0].question.grade(), Some(0.));
        // The second question too.
        let body = with_response(&body, 1, &again).unwrap();
        assert!(sections(&body)[1].question.response.is_some());
        assert!(body.contains("## Notes"));
    }

    #[test]
    fn reads_old_thoughts_as_plain_text() {
        let old = BODY.replace("Outer times inner.\n\n## Question 2", "Outer times inner.\n\n### Response\n\n- chosen: 2\n- correct: yes\n- seconds: 12\n\ntwo plus two is four\n\n## Question 2");
        let r = sections(&old)[0].question.response.clone().unwrap();
        assert_eq!((r.chosen, r.correct, r.seconds, r.thoughts.as_str(), r.grade, r.graded), (Some(1), true, 12, "two plus two is four", Some(1.), Some(Grader::App)));
    }

    #[test]
    fn free_response_and_code_answers_round_trip_and_are_graded() {
        let free = Response { seconds: 372, over: 72, answer: "The chain rule.\n\n## Not a heading\n\n$$x^2$$".into(), thoughts: "### step one\nthen two".into(), ..Default::default() };
        let body = with_response(MIXED, 0, &free).unwrap();
        let q = sections(&body).remove(0).question;
        let r = q.response.clone().unwrap();
        assert_eq!((r.seconds, r.over, r.grade, r.graded), (372, 72, None, None));
        // Headings the learner wrote can't end the question's section.
        assert_eq!(r.answer, "The chain rule.\n\n##### Not a heading\n\n$$x^2$$");
        assert_eq!(r.thoughts, "##### step one\nthen two");
        assert!(q.waits_for_grade());
        assert_eq!(q.rubric, sections(MIXED)[0].question.rubric, "the rest of the question is untouched");

        let code = Response {
            seconds: 900,
            answer: "class Neuron:\n    ### the call\n    def __call__(self, x):\n        return sum(x)\n".into(),
            check: Some(CheckRun { passed: false, status: "exit 1".into(), output: "FAIL grads\n```weird```".into() }),
            thoughts: "summed".into(),
            ..Default::default()
        };
        let body = with_response(&body, 1, &code).unwrap();
        let found = sections(&body);
        assert_eq!(found.len(), 2);
        let r = found[1].question.response.clone().unwrap();
        assert_eq!(r.answer, code.answer);
        assert_eq!(r.check, code.check);
        assert_eq!(r.thoughts, "summed");
        assert!(body.contains("- check: fail · exit 1\n"));
        assert!(found[0].question.response.as_ref().is_some_and(|r| r.over == 72));

        // Graded: by the learner, then the tutor replaces it with feedback.
        let body = with_grade(&body, 0, 0.5, Grader::Learner, "").unwrap();
        assert_eq!(sections(&body)[0].question.response.as_ref().map(|r| (r.grade, r.graded)), Some((Some(0.5), Some(Grader::Learner))));
        let body = with_grade(&body, 0, 1., Grader::Tutor, "Right: you named the chain rule.").unwrap();
        let r = sections(&body)[0].question.response.clone().unwrap();
        assert_eq!((r.grade, r.graded, r.feedback.as_str()), (Some(1.), Some(Grader::Tutor), "Right: you named the chain rule."));
        assert_eq!(r.answer, "The chain rule.\n\n##### Not a heading\n\n$$x^2$$", "the answer is kept");
        assert_eq!(body.matches("### Response").count(), 2);
        assert!(with_grade(&body, 0, 1.5, Grader::Tutor, "").is_err());
        assert!(with_grade(MIXED, 1, 1., Grader::Tutor, "").unwrap_err().contains("hasn't been answered"));
        assert!(with_grade(BODY, 0, 1., Grader::Tutor, "").is_err(), "multiple choice is the app's");
    }

    #[test]
    fn code_blocks() {
        assert_eq!(code_of("```python\nx = 1\n```"), "x = 1\n");
        assert_eq!(code_of("    ```python\n    def f():\n        pass\n    ```"), "def f():\n    pass\n");
        assert_eq!(code_of("plain"), "plain");
        assert_eq!(fenced("a ``` b", "py"), "````py\na ``` b\n````");
    }

    #[test]
    fn a_template_reads_back() {
        let q = sections(&template(1, "Limits", None)).remove(0).question;
        assert!(matches!(q.kind, Kind::MultipleChoice { ref options, correct: 1 } if options.len() == 4));
        assert_eq!(q.objective, "Limits");
    }
    #[test]
    fn thoughts_alone_are_not_an_answer() {
        let body = "## Question 1\n\n- type: multiple-choice\n\nPick.\n\n- [x] A\n- [ ] B\n- [ ] C\n\n## Question 2\n\n- type: free-response\n\nWhy?\n\n### Answer\n\nBecause.\n\n### Rubric\n\n- Says because (1).\n";
        let thinking = Response { seconds: 9, thoughts: "not sure yet".into(), ..Default::default() };
        // Multiple choice with no option chosen: kept, read back, not answered.
        let body = with_response(body, 0, &thinking).unwrap();
        let q = sections(&body).remove(0).question;
        assert_eq!(q.response.as_ref().map(|r| (r.chosen, r.grade, r.thoughts.as_str())), Some((None, None, "not sure yet")));
        assert!(!q.is_answered() && !q.waits_for_grade());
        // A free response cleared: thoughts and time only.
        let body = with_response(&body, 1, &thinking).unwrap();
        let q = sections(&body).remove(1).question;
        assert!(q.response.is_some() && !q.is_answered());
        assert!(with_grade(&body, 1, 1., Grader::Tutor, "").is_err());
        let written = Response { answer: "Because.".into(), ..thinking };
        let body = with_response(&body, 1, &written).unwrap();
        assert!(sections(&body)[1].question.is_answered() && sections(&body)[1].question.waits_for_grade());
    }
}
