//! Reads the LilyPond subset (docs/sheet-music.md) into [`ast::File`]. The
//! lexer runs on demand because lyrics and chord names are written in their
//! own modes. Anything outside the subset is an [`Error`] naming it.

use super::ast::*;
use crate::frac::Frac;
use std::ops::Range;

/// Where the supported subset is listed, for error messages.
pub const DOCS: &str = "docs/sheet-music.md (The LilyPond subset)";

#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub message: String,
    pub span: Range<usize>,
}

impl Error {
    /// The message with its line, for logs and tool results.
    pub fn describe(&self, source: &str) -> String {
        let line = source[..self.span.start.min(source.len())].matches('\n').count() + 1;
        format!("line {line}: {}", self.message)
    }
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// `\name`, and `\\`, `\<`, `\>`, `\!` as `\\`, `<`, `>`, `!`.
    Command(String),
    Word(String),
    Number(u64),
    Str(String),
    /// `{ } << >> < > ' , . ~ ( ) [ ] | = - ^ _ * / : ! ? #`
    Sym(&'static str),
    End,
}

const SYMBOLS: &[&str] =
    &["<<", ">>", "{", "}", "<", ">", "'", ",", ".", "~", "(", ")", "[", "]", "|", "=", "-", "^", "_", "*", "/", ":", "!", "?", "#", "+"];

const DYNAMICS: &[&str] = &[
    "ppppp", "pppp", "ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "ffff", "fffff", "fp", "sf", "sff", "sfz", "fz", "sp", "spp", "rfz",
    "sfp",
];

const UNSUPPORTED: &[(&str, &str)] = &[
    ("override", "\\override isn't read"),
    ("set", "\\set isn't read"),
    ("unset", "\\unset isn't read"),
    ("tweak", "\\tweak isn't read"),
    ("once", "\\once isn't read"),
    ("include", "\\include isn't read"),
    ("transpose", "\\transpose isn't read"),
    ("afterGrace", "\\afterGrace isn't read; \\grace, \\acciaccatura, \\appoggiatura and \\slashedGrace are"),
    ("markup", "\\markup isn't read; use ^\"text\" or _\"text\""),
    ("figuremode", "figured bass isn't read"),
    ("figures", "figured bass isn't read"),
    ("drummode", "drum staves aren't read"),
    ("drums", "drum staves aren't read"),
];

pub fn parse(source: &str) -> Result<File> {
    let mut parser =
        Parser { src: source, pos: 0, peeked: None, last: Duration { log: 2, dots: 0, scale: Frac::int(1) }, variables: Vec::new() };
    let mut file = File::default();
    loop {
        let (tok, span) = parser.peek()?;
        match tok {
            Tok::End => break,
            Tok::Command(name) if name == "version" => {
                parser.next()?;
                parser.expect_string()?;
            }
            Tok::Command(name) if name == "language" => {
                parser.next()?;
                let language = parser.expect_string()?;
                if language != "nederlands" {
                    return Err(Error {
                        message: format!("note names in \"{language}\" aren't read; write Dutch names (cis, bes) — see {DOCS}"),
                        span,
                    });
                }
            }
            Tok::Command(name) if name == "header" => {
                parser.next()?;
                file.header.extend(parser.header()?);
            }
            Tok::Command(name) if matches!(name.as_str(), "layout" | "midi" | "paper") => {
                parser.next()?;
                parser.skip_block()?;
            }
            Tok::Command(name) if name == "score" => {
                parser.next()?;
                parser.expect(Tok::Sym("{"))?;
                loop {
                    let (tok, _) = parser.peek()?;
                    match tok {
                        Tok::Sym("}") => {
                            parser.next()?;
                            break;
                        }
                        Tok::Command(name) if name == "header" => {
                            parser.next()?;
                            file.header.extend(parser.header()?);
                        }
                        Tok::Command(name) if matches!(name.as_str(), "layout" | "midi") => {
                            parser.next()?;
                            parser.skip_block()?;
                        }
                        Tok::End => return Err(parser.error("\\score { has no closing }")),
                        _ => file.music.push(parser.music()?),
                    }
                }
            }
            Tok::Word(name) if parser.is_assignment() => {
                parser.next()?;
                parser.expect(Tok::Sym("="))?;
                let value = parser.music()?;
                parser.variables.push(name.clone());
                file.variables.push((name, value));
            }
            _ => file.music.push(parser.music()?),
        }
    }
    if file.music.is_empty() {
        return Err(Error { message: "there's no music".into(), span: 0..0 });
    }
    Ok(file)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    peeked: Option<(Tok, Range<usize>)>,
    /// The duration a note without one takes (LilyPond carries it on).
    last: Duration,
    variables: Vec<String>,
}

impl<'a> Parser<'a> {
    fn error(&self, message: impl Into<String>) -> Error {
        let span = self.peeked.as_ref().map(|(_, s)| s.clone()).unwrap_or(self.pos..self.pos);
        Error { message: message.into(), span }
    }

    fn skip_space(&mut self) {
        let bytes = self.src.as_bytes();
        loop {
            while self.pos < bytes.len() && bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.src[self.pos..].starts_with("%{") {
                self.pos = self.src[self.pos..].find("%}").map_or(self.src.len(), |i| self.pos + i + 2);
            } else if self.pos < bytes.len() && bytes[self.pos] == b'%' {
                self.pos = self.src[self.pos..].find('\n').map_or(self.src.len(), |i| self.pos + i);
            } else {
                break;
            }
        }
    }

    fn lex(&mut self) -> Result<(Tok, Range<usize>)> {
        self.skip_space();
        let start = self.pos;
        let rest = &self.src[self.pos..];
        let Some(c) = rest.chars().next() else { return Ok((Tok::End, start..start)) };
        let tok = if c == '\\' {
            let after = &rest[1..];
            let name: String = after.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            if name.is_empty() {
                let Some(symbol) = after.chars().next() else { return Err(Error { message: "a lone \\".into(), span: start..start + 1 }) };
                self.pos += 1 + symbol.len_utf8();
                Tok::Command(symbol.to_string())
            } else {
                self.pos += 1 + name.len();
                Tok::Command(name)
            }
        } else if c.is_ascii_alphabetic() {
            let word: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            self.pos += word.len();
            Tok::Word(word)
        } else if c.is_ascii_digit() {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            self.pos += digits.len();
            Tok::Number(digits.parse().map_err(|_| Error { message: "a number too large".into(), span: start..self.pos })?)
        } else if c == '"' {
            let mut text = String::new();
            let mut chars = rest[1..].char_indices();
            let mut end = None;
            while let Some((i, ch)) = chars.next() {
                match ch {
                    '"' => {
                        end = Some(i + 2);
                        break;
                    }
                    '\\' => {
                        if let Some((_, escaped)) = chars.next() {
                            text.push(if escaped == 'n' { '\n' } else { escaped });
                        }
                    }
                    _ => text.push(ch),
                }
            }
            let Some(end) = end else { return Err(Error { message: "a string has no closing \"".into(), span: start..self.src.len() }) };
            self.pos += end;
            Tok::Str(text)
        } else if let Some(symbol) = SYMBOLS.iter().find(|s| rest.starts_with(**s)) {
            self.pos += symbol.len();
            Tok::Sym(symbol)
        } else {
            return Err(Error { message: format!("unexpected \"{c}\""), span: start..start + c.len_utf8() });
        };
        Ok((tok, start..self.pos))
    }

    fn peek(&mut self) -> Result<(Tok, Range<usize>)> {
        if self.peeked.is_none() {
            let token = self.lex()?;
            self.peeked = Some(token);
        }
        Ok(self.peeked.clone().unwrap())
    }

    fn next(&mut self) -> Result<(Tok, Range<usize>)> {
        let token = self.peek()?;
        self.peeked = None;
        Ok(token)
    }

    fn expect(&mut self, want: Tok) -> Result<Range<usize>> {
        let (tok, span) = self.next()?;
        if tok == want { Ok(span) } else { Err(Error { message: format!("expected {}, found {}", show(&want), show(&tok)), span }) }
    }

    fn expect_string(&mut self) -> Result<String> {
        match self.next()? {
            (Tok::Str(text), _) => Ok(text),
            (tok, span) => Err(Error { message: format!("expected a \"string\", found {}", show(&tok)), span }),
        }
    }

    fn expect_number(&mut self) -> Result<u64> {
        match self.next()? {
            (Tok::Number(n), _) => Ok(n),
            (tok, span) => Err(Error { message: format!("expected a number, found {}", show(&tok)), span }),
        }
    }

    /// `name =` at the top level.
    fn is_assignment(&mut self) -> bool {
        let saved = (self.pos, self.peeked.clone());
        let _ = self.next();
        let result = matches!(self.peek(), Ok((Tok::Sym("="), _)));
        (self.pos, self.peeked) = saved;
        result
    }

    /// Skips a `{ … }` block (`\layout`, `\midi`, `\with`).
    fn skip_block(&mut self) -> Result<()> {
        self.expect(Tok::Sym("{"))?;
        let mut depth = 1;
        while depth > 0 {
            match self.next()?.0 {
                Tok::Sym("{") => depth += 1,
                Tok::Sym("}") => depth -= 1,
                Tok::End => return Err(self.error("a block has no closing }")),
                _ => {}
            }
        }
        Ok(())
    }

    fn header(&mut self) -> Result<Vec<(String, String)>> {
        self.expect(Tok::Sym("{"))?;
        let mut fields = Vec::new();
        loop {
            match self.next()? {
                (Tok::Sym("}"), _) => return Ok(fields),
                (Tok::Word(key), _) => {
                    self.expect(Tok::Sym("="))?;
                    match self.next()? {
                        (Tok::Str(value), _) => fields.push((key, value)),
                        // `##f` and other Scheme values: left out.
                        (Tok::Sym("#"), _) => {
                            if let (Tok::Sym("#"), _) = self.peek()? {
                                self.next()?;
                            }
                            self.next()?;
                        }
                        (Tok::Command(name), _) if name == "markup" => fields.push((key, self.markup_text()?)),
                        (tok, span) => return Err(Error { message: format!("expected a header \"string\", found {}", show(&tok)), span }),
                    }
                }
                (Tok::End, span) => return Err(Error { message: "\\header { has no closing }".into(), span }),
                (tok, span) => return Err(Error { message: format!("unexpected {} in \\header", show(&tok)), span }),
            }
        }
    }

    /// One music expression.
    fn music(&mut self) -> Result<Music> {
        let music = self.music_inner()?;
        // `\addlyrics` follows the music it sings.
        let mut verses = Vec::new();
        while let (Tok::Command(name), _) = self.peek()? {
            if name != "addlyrics" {
                break;
            }
            self.next()?;
            if let Tok::Command(name) = self.peek()?.0
                && name == "lyricmode"
            {
                self.next()?;
            }
            verses.push(self.lyrics()?);
        }
        Ok(if verses.is_empty() { music } else { Music::Lyrics { music: Box::new(music), verses } })
    }

    fn music_inner(&mut self) -> Result<Music> {
        let (tok, span) = self.peek()?;
        match tok {
            Tok::Sym("{") => {
                self.next()?;
                let mut items = Vec::new();
                loop {
                    match self.peek()?.0 {
                        Tok::Sym("}") => {
                            self.next()?;
                            return Ok(Music::Sequential(items));
                        }
                        Tok::End => return Err(Error { message: "{ has no closing }".into(), span }),
                        _ => items.push(self.music()?),
                    }
                }
            }
            Tok::Sym("<<") => {
                self.next()?;
                let mut parts: Vec<Vec<Music>> = vec![Vec::new()];
                let mut voices = false;
                loop {
                    match self.peek()?.0 {
                        Tok::Sym(">>") => {
                            self.next()?;
                            break;
                        }
                        Tok::Command(name) if name == "\\" => {
                            self.next()?;
                            voices = true;
                            parts.push(Vec::new());
                        }
                        Tok::End => return Err(Error { message: "<< has no closing >>".into(), span }),
                        _ => {
                            let item = self.music()?;
                            parts.last_mut().unwrap().push(item);
                        }
                    }
                }
                let parts = if voices {
                    parts
                        .into_iter()
                        .map(|items| if items.len() == 1 { items.into_iter().next().unwrap() } else { Music::Sequential(items) })
                        .collect()
                } else {
                    parts.into_iter().flatten().collect()
                };
                Ok(Music::Simultaneous { parts, voices })
            }
            Tok::Sym("<") => self.chord(),
            Tok::Sym("|") => {
                self.next()?;
                Ok(Music::BarCheck)
            }
            Tok::Word(word) => self.note_or_rest(&word, span),
            Tok::Command(name) => self.command(&name, span),
            Tok::End => Err(Error { message: "the music ends too soon".into(), span }),
            tok => Err(Error { message: format!("unexpected {}", show(&tok)), span }),
        }
    }

    fn command(&mut self, name: &str, span: Range<usize>) -> Result<Music> {
        if let Some((_, why)) = UNSUPPORTED.iter().find(|(n, _)| *n == name) {
            return Err(Error { message: format!("{why} — see {DOCS}"), span });
        }
        self.next()?;
        match name {
            "relative" => {
                let start = if matches!(self.peek()?.0, Tok::Word(_)) { Some(self.pitch()?.0) } else { None };
                Ok(Music::Relative { start, body: Box::new(self.music()?) })
            }
            "fixed" => {
                let start = self.pitch()?.0;
                Ok(Music::Fixed { start, body: Box::new(self.music()?) })
            }
            "absolute" => self.music(),
            "grace" | "acciaccatura" | "appoggiatura" | "slashedGrace" => {
                let kind = match name {
                    "grace" => "grace",
                    "acciaccatura" => "acciaccatura",
                    "appoggiatura" => "appoggiatura",
                    _ => "slashedGrace",
                };
                Ok(Music::Grace { kind, body: Box::new(self.music()?) })
            }
            "new" | "context" => {
                let (kind_name, kind_span) = match self.next()? {
                    (Tok::Word(word), span) => (word, span),
                    (tok, span) => {
                        return Err(Error { message: format!("expected a context name after \\new, found {}", show(&tok)), span });
                    }
                };
                let kind = match kind_name.as_str() {
                    "Staff" | "RhythmicStaff" => ContextKind::Staff,
                    "PianoStaff" => ContextKind::PianoStaff,
                    "GrandStaff" => ContextKind::GrandStaff,
                    "StaffGroup" => ContextKind::StaffGroup,
                    "ChoirStaff" => ContextKind::ChoirStaff,
                    "Voice" => ContextKind::Voice,
                    "ChordNames" => ContextKind::ChordNames,
                    "Dynamics" => ContextKind::Dynamics,
                    "Lyrics" => return self.lyrics_context(kind_span),
                    other => {
                        return Err(Error {
                            message: format!(
                                "\\new {other} isn't read; Staff, PianoStaff, GrandStaff, StaffGroup, ChoirStaff, Voice, ChordNames, Dynamics and Lyrics are — see {DOCS}"
                            ),
                            span: kind_span,
                        });
                    }
                };
                let name = if let Tok::Sym("=") = self.peek()?.0 {
                    self.next()?;
                    Some(self.expect_string()?)
                } else {
                    None
                };
                let with = self.with_block()?;
                let body = if kind == ContextKind::ChordNames { self.chord_body()? } else { self.music()? };
                Ok(Music::Context { kind, name, with, body: Box::new(body) })
            }
            "chords" | "chordmode" => {
                self.peeked = None;
                self.chord_mode()
            }
            "lyricmode" => Ok(Music::LyricsBlock(self.lyrics()?)),
            "lyricsto" => Err(Error { message: format!("\\lyricsto goes after \\new Lyrics — see {DOCS}"), span }),
            "markup" => Err(Error {
                message: format!("\\markup is read only as text on a note (c4^\\markup {{ … }}) and in \\with and \\header — see {DOCS}"),
                span,
            }),
            "repeat" => {
                let (kind, kind_span) = match self.next()? {
                    (Tok::Word(word), span) => (word, span),
                    (tok, span) => {
                        return Err(Error { message: format!("expected volta or unfold after \\repeat, found {}", show(&tok)), span });
                    }
                };
                let volta = match kind.as_str() {
                    "volta" => true,
                    "unfold" => false,
                    other => {
                        return Err(Error {
                            message: format!("\\repeat {other} isn't read; volta and unfold are — see {DOCS}"),
                            span: kind_span,
                        });
                    }
                };
                let times = self.expect_number()?.clamp(1, 64) as u32;
                let body = Box::new(self.music()?);
                let mut alternatives = Vec::new();
                if let Tok::Command(alt) = self.peek()?.0
                    && alt == "alternative"
                {
                    self.next()?;
                    self.expect(Tok::Sym("{"))?;
                    loop {
                        if let Tok::Sym("}") = self.peek()?.0 {
                            self.next()?;
                            break;
                        }
                        alternatives.push(self.music()?);
                    }
                }
                Ok(Music::Repeat { volta, times, body, alternatives })
            }
            "tuplet" | "times" => {
                let a = self.expect_number()? as i64;
                self.expect(Tok::Sym("/"))?;
                let b = self.expect_number()? as i64;
                if a == 0 || b == 0 {
                    return Err(Error { message: "a tuplet's ratio can't be 0".into(), span });
                }
                // `\tuplet 3/2 [8]`: a span duration may follow.
                if name == "tuplet" && matches!(self.peek()?.0, Tok::Number(_)) {
                    self.next()?;
                    while let Tok::Sym(".") = self.peek()?.0 {
                        self.next()?;
                    }
                }
                let (num, den) = if name == "tuplet" { (a, b) } else { (b, a) };
                let body = self.music()?;
                Ok(Music::Tuplet { num, den, body: Box::new(body) })
            }
            "key" => {
                let (tonic, tonic_span) = self.pitch()?;
                let mode = match self.next()? {
                    (Tok::Command(mode), span) => match mode.as_str() {
                        "major" | "ionian" => "major",
                        "minor" | "aeolian" => "minor",
                        "dorian" => "dorian",
                        "phrygian" => "phrygian",
                        "lydian" => "lydian",
                        "mixolydian" => "mixolydian",
                        "locrian" => "locrian",
                        other => {
                            return Err(Error {
                                message: format!("\\key mode \\{other} isn't read; \\major, \\minor and the church modes are"),
                                span,
                            });
                        }
                    },
                    (tok, span) => {
                        return Err(Error { message: format!("expected \\major or \\minor after \\key, found {}", show(&tok)), span });
                    }
                };
                let _ = tonic_span;
                Ok(Music::Key { fifths: key_fifths(tonic, mode), mode })
            }
            "time" => {
                let mut count = self.expect_number()?;
                // `\time 2,2,3 7/8`: the beat grouping is left out.
                while let Tok::Sym(",") = self.peek()?.0 {
                    self.next()?;
                    count = self.expect_number()?;
                }
                if let Tok::Number(_) = self.peek()?.0 {
                    count = self.expect_number()?;
                }
                self.expect(Tok::Sym("/"))?;
                let unit = self.expect_number()?;
                if count == 0 || !unit.is_power_of_two() || unit > 64 {
                    return Err(Error { message: format!("\\time {count}/{unit} isn't a time signature"), span });
                }
                Ok(Music::Time { count: count as u32, unit: unit as u32 })
            }
            "clef" => {
                let (name, name_span) = match self.next()? {
                    (Tok::Word(word), span) => (word, span),
                    (Tok::Str(text), span) => (text, span),
                    (tok, span) => return Err(Error { message: format!("expected a clef name, found {}", show(&tok)), span }),
                };
                let clef = match name.as_str() {
                    "treble" | "violin" | "G" | "G2" => "treble",
                    "bass" | "F" => "bass",
                    "alto" | "C" => "alto",
                    "tenor" => "tenor",
                    "soprano" => "soprano",
                    "mezzosoprano" => "mezzosoprano",
                    "baritone" => "baritone",
                    "french" => "french",
                    "treble_8" | "G_8" | "tenorG" => "treble_8",
                    "treble^8" | "G^8" => "treble^8",
                    "bass_8" | "F_8" => "bass_8",
                    "bass^8" | "F^8" => "bass^8",
                    other => {
                        return Err(Error {
                            message: format!(
                                "\\clef {other} isn't read; treble, bass, alto, tenor, soprano, baritone and \"treble_8\" are — see {DOCS}"
                            ),
                            span: name_span,
                        });
                    }
                };
                Ok(Music::Clef(clef))
            }
            "tempo" => {
                let text = if let Tok::Str(_) = self.peek()?.0 { Some(self.expect_string()?) } else { None };
                let (mut unit, mut bpm) = (None, None);
                if let Tok::Number(_) = self.peek()?.0 {
                    let duration = self.duration()?.ok_or_else(|| self.error("expected a duration in \\tempo"))?;
                    self.expect(Tok::Sym("="))?;
                    let n = self.expect_number()?;
                    // `4 = 60-70`: the range's first number.
                    if let Tok::Sym("-") = self.peek()?.0 {
                        self.next()?;
                        self.expect_number()?;
                    }
                    unit = Some(duration);
                    bpm = Some(n.clamp(1, 1000) as u32);
                }
                if text.is_none() && bpm.is_none() {
                    return Err(Error { message: "\\tempo needs \"text\" or 4 = 96".into(), span });
                }
                Ok(Music::Tempo { text, unit, bpm })
            }
            "partial" => {
                let duration = self.duration()?.ok_or_else(|| self.error("expected a duration after \\partial"))?;
                Ok(Music::Partial(duration))
            }
            "bar" => Ok(Music::Bar(self.expect_string()?)),
            "break"
            | "pageBreak"
            | "noBreak"
            | "noPageBreak"
            | "autoBeamOn"
            | "autoBeamOff"
            | "voiceOne"
            | "voiceTwo"
            | "voiceThree"
            | "voiceFour"
            | "oneVoice"
            | "stemUp"
            | "stemDown"
            | "stemNeutral"
            | "slurUp"
            | "slurDown"
            | "slurNeutral"
            | "tieUp"
            | "tieDown"
            | "tieNeutral"
            | "dynamicUp"
            | "dynamicDown"
            | "dynamicNeutral"
            | "cadenzaOn"
            | "cadenzaOff"
            | "numericTimeSignature"
            | "defaultTimeSignature" => Ok(Music::Sequential(Vec::new())),
            other if self.variables.iter().any(|v| v == other) => Ok(Music::Variable(other.to_owned(), span)),
            other if DYNAMICS.contains(&other) || matches!(other, "<" | ">" | "!") => {
                Err(Error { message: format!("\\{other} must follow a note, as in c4\\{other}"), span })
            }
            other => Err(Error { message: format!("\\{other} isn't in the subset the app reads — see {DOCS}"), span }),
        }
    }

    /// A pitch word with its octave marks and `!`/`?`.
    fn pitch(&mut self) -> Result<(Pitch, Range<usize>)> {
        let (word, span) = match self.next()? {
            (Tok::Word(word), span) => (word, span),
            (tok, span) => return Err(Error { message: format!("expected a note name, found {}", show(&tok)), span }),
        };
        let (step, alter) = pitch_name(&word).ok_or_else(|| Error {
            message: format!("\"{word}\" isn't a note name (c d e f g a b, with is/es) — see {DOCS}"),
            span: span.clone(),
        })?;
        let mut pitch = Pitch { step, alter, octave: 0, forced: false };
        self.octave_marks(&mut pitch)?;
        Ok((pitch, span.start..self.pos))
    }

    fn octave_marks(&mut self, pitch: &mut Pitch) -> Result<()> {
        loop {
            // Marks must touch the name: `c '` isn't `c'`.
            if self.peeked.is_none() && self.src[self.pos..].starts_with(char::is_whitespace) {
                return Ok(());
            }
            match self.peek()?.0 {
                Tok::Sym("'") => pitch.octave += 1,
                Tok::Sym(",") => pitch.octave -= 1,
                Tok::Sym("!") => pitch.forced = true,
                Tok::Sym("?") => pitch.forced = true,
                Tok::Sym("=") => return Err(self.error(format!("octave checks (c='') aren't read — see {DOCS}"))),
                _ => return Ok(()),
            }
            self.next()?;
        }
    }

    /// An optional duration: `4`, `8.`, `\breve`, `2*3/4`.
    fn duration(&mut self) -> Result<Option<Duration>> {
        let log = match self.peek()? {
            (Tok::Number(n), span) => {
                if !n.is_power_of_two() || n > 128 {
                    return Err(Error { message: format!("{n} isn't a note value (1 2 4 8 16 32 64 128)"), span });
                }
                self.next()?;
                n.trailing_zeros() as i32
            }
            (Tok::Command(name), _) if name == "breve" => {
                self.next()?;
                -1
            }
            (Tok::Command(name), _) if name == "longa" => {
                self.next()?;
                -2
            }
            _ => return Ok(None),
        };
        let mut dots = 0;
        while let Tok::Sym(".") = self.peek()?.0 {
            self.next()?;
            dots += 1;
        }
        let mut scale = Frac::int(1);
        while let Tok::Sym("*") = self.peek()?.0 {
            self.next()?;
            let n = self.expect_number()? as i64;
            let d = if let Tok::Sym("/") = self.peek()?.0 {
                self.next()?;
                self.expect_number()? as i64
            } else {
                1
            };
            scale = scale * Frac::new(n, d.max(1));
        }
        Ok(Some(Duration { log, dots, scale }))
    }

    fn note_duration(&mut self) -> Result<Duration> {
        match self.duration()? {
            Some(duration) => {
                self.last = Duration { scale: Frac::int(1), ..duration };
                Ok(duration)
            }
            None => Ok(self.last),
        }
    }

    fn note_or_rest(&mut self, word: &str, span: Range<usize>) -> Result<Music> {
        let kind = match word {
            "r" => Some(RestKind::Rest),
            "s" => Some(RestKind::Space),
            "R" => Some(RestKind::Bars),
            _ => None,
        };
        if let Some(kind) = kind {
            self.next()?;
            let duration = self.note_duration()?;
            let post = self.post_events()?;
            return Ok(Music::Rest { kind, duration, post, span: span.start..self.pos });
        }
        if word == "q" {
            return Err(Error { message: format!("q (repeat the chord) isn't read; write the chord again — see {DOCS}"), span });
        }
        if pitch_name(word).is_none() {
            return Err(Error { message: format!("\"{word}\" isn't a note name or a command; is a \\ missing? — see {DOCS}"), span });
        }
        let (pitch, _) = self.pitch()?;
        let duration = self.note_duration()?;
        let mut post = self.post_events()?;
        let tie = take_tie(&mut post);
        Ok(Music::Note(Note { pitches: vec![(pitch, tie)], chord: false, duration, post, span: span.start..self.pos }))
    }

    fn chord(&mut self) -> Result<Music> {
        let (_, open) = self.next()?;
        let mut pitches = Vec::new();
        loop {
            match self.peek()?.0 {
                Tok::Sym(">") => {
                    self.next()?;
                    break;
                }
                Tok::Word(_) => {
                    let (pitch, _) = self.pitch()?;
                    let mut tie = false;
                    // Per-note ties and marks inside the chord.
                    loop {
                        match self.peek()?.0 {
                            Tok::Sym("~") => {
                                self.next()?;
                                tie = true;
                            }
                            Tok::Sym("-") | Tok::Sym("^") | Tok::Sym("_") => {
                                self.next()?;
                                self.next()?;
                            }
                            _ => break,
                        }
                    }
                    pitches.push((pitch, tie));
                }
                tok => return Err(Error { message: format!("expected a note or > in the chord, found {}", show(&tok)), span: open }),
            }
        }
        if pitches.is_empty() {
            return Err(Error { message: "an empty chord <>".into(), span: open });
        }
        let duration = self.note_duration()?;
        let mut post = self.post_events()?;
        if take_tie(&mut post) {
            for (_, tie) in &mut pitches {
                *tie = true;
            }
        }
        Ok(Music::Note(Note { pitches, chord: true, duration, post, span: open.start..self.pos }))
    }

    fn post_events(&mut self) -> Result<Vec<Post>> {
        let mut post = Vec::new();
        loop {
            let (tok, span) = self.peek()?;
            let event = match tok {
                Tok::Sym("~") => Post::Tie,
                Tok::Sym("(") => Post::SlurStart,
                Tok::Sym(")") => Post::SlurEnd,
                Tok::Sym("[") => Post::BeamStart,
                Tok::Sym("]") => Post::BeamEnd,
                Tok::Command(name) => match command_post(&name) {
                    Some(event) => event,
                    None => break,
                },
                Tok::Sym(direction @ ("-" | "^" | "_")) => {
                    self.next()?;
                    let above = direction != "_";
                    let (tok, span) = self.next()?;
                    let event = match tok {
                        Tok::Sym(".") => Post::Articulation("stacc"),
                        Tok::Sym(">") => Post::Articulation("acc"),
                        Tok::Sym("-") => Post::Articulation("ten"),
                        Tok::Sym("^") => Post::Articulation("marc"),
                        Tok::Sym("!") => Post::Articulation("stacciss"),
                        Tok::Sym("_") => Post::Articulation("ten-stacc"),
                        Tok::Sym("+") => Post::Articulation("stop"),
                        Tok::Number(n) if (0..=9).contains(&n) => Post::Fingering(n as u32),
                        Tok::Str(text) => Post::Text { above, text },
                        Tok::Command(name) if name == "markup" => Post::Text { above, text: self.markup_text()? },
                        Tok::Sym("(") => Post::SlurStart,
                        Tok::Sym(")") => Post::SlurEnd,
                        Tok::Sym("~") => Post::Tie,
                        Tok::Command(name) => command_post(&name).ok_or_else(|| Error {
                            message: format!("\\{name} isn't a mark the app reads — see {DOCS}"),
                            span: span.clone(),
                        })?,
                        tok => return Err(Error { message: format!("unexpected {} after {direction}", show(&tok)), span }),
                    };
                    post.push(event);
                    continue;
                }
                _ => break,
            };
            let _ = span;
            self.next()?;
            post.push(event);
        }
        Ok(post)
    }

    /// `\with { instrumentName = "…" … }`: its settings with string (or
    /// `\markup`) values; others are left out.
    fn with_block(&mut self) -> Result<Vec<(String, String)>> {
        let mut settings = Vec::new();
        if !matches!(self.peek()?.0, Tok::Command(ref with) if with == "with") {
            return Ok(settings);
        }
        self.next()?;
        self.expect(Tok::Sym("{"))?;
        let mut depth = 1;
        while depth > 0 {
            match self.next()? {
                (Tok::Sym("{"), _) => depth += 1,
                (Tok::Sym("}"), _) => depth -= 1,
                (Tok::Word(key), _) if depth == 1 && matches!(self.peek()?.0, Tok::Sym("=")) => {
                    self.next()?;
                    // `#"violin"`: a Scheme string.
                    if matches!(self.peek()?.0, Tok::Sym("#")) {
                        self.next()?;
                    }
                    match self.peek()?.0 {
                        Tok::Str(_) => settings.push((key, self.expect_string()?)),
                        // `#'mixed`: a Scheme symbol.
                        Tok::Sym("'") => {
                            self.next()?;
                            if let (Tok::Word(word), _) = self.peek()? {
                                self.next()?;
                                settings.push((key, word));
                            }
                        }
                        Tok::Command(ref name) if name == "markup" => {
                            self.next()?;
                            settings.push((key, self.markup_text()?));
                        }
                        _ => {}
                    }
                }
                (Tok::End, span) => return Err(Error { message: "\\with { has no closing }".into(), span }),
                _ => {}
            }
        }
        Ok(settings)
    }

    /// A `\markup` (its command already read) as plain text: its strings
    /// and words, formatting commands (`\italic`, `\center-column`…) left
    /// out.
    fn markup_text(&mut self) -> Result<String> {
        let mut words = Vec::new();
        // Formatting commands before the text.
        loop {
            match self.peek()? {
                (Tok::Command(_), _) => {
                    self.next()?;
                    // `\center-column`: the name's tail after the hyphen.
                    if let (Tok::Sym("-"), _) = self.peek()? {
                        self.next()?;
                        self.next()?;
                    }
                }
                (Tok::Str(_), _) => return self.expect_string(),
                (Tok::Word(_), _) => {
                    if let (Tok::Word(word), _) = self.next()? {
                        return Ok(word);
                    }
                }
                (Tok::Sym("{"), _) => break,
                (tok, span) => return Err(Error { message: format!("expected markup text, found {}", show(&tok)), span }),
            }
        }
        let (text, _) = self.raw_block()?;
        let mut chars = text.chars().peekable();
        let mut word = String::new();
        let flush = |word: &mut String, words: &mut Vec<String>| {
            if !word.is_empty() {
                words.push(std::mem::take(word));
            }
        };
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    flush(&mut word, &mut words);
                    while chars.peek().is_some_and(|c| c.is_ascii_alphanumeric() || *c == '-') {
                        chars.next();
                    }
                }
                '"' => {
                    flush(&mut word, &mut words);
                    let mut quoted = String::new();
                    for c in chars.by_ref() {
                        if c == '"' {
                            break;
                        }
                        quoted.push(c);
                    }
                    words.push(quoted);
                }
                '{' | '}' => flush(&mut word, &mut words),
                c if c.is_whitespace() => flush(&mut word, &mut words),
                c => word.push(c),
            }
        }
        flush(&mut word, &mut words);
        Ok(words.join(" "))
    }

    /// `\new Lyrics [= "name"] [\with …] \lyricsto "voice" lyrics`, or
    /// `\new Lyrics { … }` (the syllables alone, which go nowhere).
    fn lyrics_context(&mut self, span: Range<usize>) -> Result<Music> {
        if let Tok::Sym("=") = self.peek()?.0 {
            self.next()?;
            self.expect_string()?;
        }
        self.with_block()?;
        match self.peek()?.0 {
            Tok::Command(name) if name == "lyricsto" => {
                self.next()?;
                let voice = self.expect_string()?;
                let lyrics = match self.peek()?.0 {
                    Tok::Command(name) if name == "lyricmode" => {
                        self.next()?;
                        Music::LyricsBlock(self.lyrics()?)
                    }
                    Tok::Command(name) if self.variables.iter().any(|v| *v == name) => {
                        let (_, span) = self.next()?;
                        Music::Variable(name, span)
                    }
                    Tok::Sym("{") => Music::LyricsBlock(self.lyrics()?),
                    tok => return Err(Error { message: format!("expected lyrics after \\lyricsto, found {}", show(&tok)), span }),
                };
                Ok(Music::LyricsTo { voice, lyrics: Box::new(lyrics) })
            }
            _ => Err(Error {
                message: format!("\\new Lyrics needs \\lyricsto \"voice\"; or put \\addlyrics {{ … }} after the melody — see {DOCS}"),
                span,
            }),
        }
    }

    /// The raw text of a `{ … }` block, for lyrics and chord names.
    fn raw_block(&mut self) -> Result<(String, usize)> {
        if self.peeked.is_some() {
            // Only `{` may have been peeked, and nothing after it lexed.
            match self.peeked.take().unwrap() {
                (Tok::Sym("{"), span) => self.pos = span.end,
                (tok, span) => return Err(Error { message: format!("expected {{, found {}", show(&tok)), span }),
            }
        } else {
            self.skip_space();
            if !self.src[self.pos..].starts_with('{') {
                return Err(self.error("expected {"));
            }
            self.pos += 1;
        }
        let start = self.pos;
        let mut depth = 1;
        let mut in_string = false;
        for (i, c) in self.src[start..].char_indices() {
            match c {
                '"' => in_string = !in_string,
                '{' if !in_string => depth += 1,
                '}' if !in_string => {
                    depth -= 1;
                    if depth == 0 {
                        self.pos = start + i + 1;
                        return Ok((self.src[start..start + i].to_owned(), start));
                    }
                }
                _ => {}
            }
        }
        Err(Error { message: "{ has no closing }".into(), span: start - 1..start })
    }

    fn lyrics(&mut self) -> Result<Vec<Syllable>> {
        let (text, start) = self.raw_block()?;
        let mut syllables: Vec<Syllable> = Vec::new();
        for word in lyric_words(&text) {
            match word.as_str() {
                "--" => {
                    if let Some(last) = syllables.last_mut() {
                        last.hyphen = true;
                    }
                }
                "__" => {
                    if let Some(last) = syllables.last_mut() {
                        last.extender = true;
                    }
                }
                "_" => syllables.push(Syllable { text: String::new(), hyphen: false, extender: false, skip: true }),
                "|" => {}
                w if w.starts_with('\\') => {
                    return Err(Error { message: format!("{w} isn't read in lyrics — see {DOCS}"), span: start..start + text.len() });
                }
                w => {
                    // `la4`: a duration on a syllable is left out.
                    let trimmed = w.trim_end_matches('.').trim_end_matches(|c: char| c.is_ascii_digit());
                    let text = if trimmed.is_empty() { w } else { trimmed };
                    syllables.push(Syllable {
                        text: text.replace('~', "\u{203F}").replace('_', " "),
                        hyphen: false,
                        extender: false,
                        skip: false,
                    });
                }
            }
        }
        Ok(syllables)
    }

    fn chord_body(&mut self) -> Result<Music> {
        match self.peek()?.0 {
            Tok::Command(name) if name == "chordmode" || name == "chords" => {
                self.next()?;
                self.peeked = None;
                self.chord_mode()
            }
            _ => self.chord_mode(),
        }
    }

    /// `\chordmode { c1 g:7 a2:m f/a }`.
    fn chord_mode(&mut self) -> Result<Music> {
        let (text, start) = self.raw_block()?;
        let mut symbols = Vec::new();
        let mut last = Duration { log: 2, dots: 0, scale: Frac::int(1) };
        let mut offset = 0;
        for token in text.split_whitespace() {
            let at = start + text[offset..].find(token).map_or(0, |i| offset + i);
            offset = at - start + token.len();
            let span = at..at + token.len();
            if token == "|" {
                continue;
            }
            let (symbol, duration) =
                chord_symbol(token, last).map_err(|message| Error { message: format!("{message} — see {DOCS}"), span })?;
            last = Duration { scale: Frac::int(1), ..duration };
            let name = chord_name(token);
            symbols.push(ChordSymbol { text: symbol, name, duration });
        }
        Ok(Music::Chords(symbols))
    }
}

fn take_tie(post: &mut Vec<Post>) -> bool {
    let before = post.len();
    post.retain(|p| *p != Post::Tie);
    post.len() != before
}

fn command_post(name: &str) -> Option<Post> {
    Some(match name {
        "<" | "cresc" => Post::Crescendo,
        ">" | "decresc" | "dim" => Post::Diminuendo,
        "!" => Post::HairpinEnd,
        "staccato" => Post::Articulation("stacc"),
        "accent" => Post::Articulation("acc"),
        "tenuto" => Post::Articulation("ten"),
        "marcato" => Post::Articulation("marc"),
        "staccatissimo" => Post::Articulation("stacciss"),
        "portato" => Post::Articulation("ten-stacc"),
        "upbow" => Post::Articulation("upbow"),
        "downbow" => Post::Articulation("dnbow"),
        "fermata" => Post::Fermata,
        "trill" => Post::Trill,
        "sustainOn" => Post::SustainOn,
        "sustainOff" => Post::SustainOff,
        name if DYNAMICS.contains(&name) => Post::Dynamic(name.to_owned()),
        _ => return None,
    })
}

/// A Dutch note name: `c` `cis` `ces` `cisis` `eses`, `as` and `es`.
pub fn pitch_name(word: &str) -> Option<(i32, i32)> {
    let mut chars = word.chars();
    let letter = chars.next()?;
    let step = "cdefgab".find(letter)? as i32;
    let rest = chars.as_str();
    let alter = match rest {
        "" => 0,
        "is" => 1,
        "isis" => 2,
        "es" => -1,
        "eses" => -2,
        "s" if matches!(letter, 'a' | 'e') => -1,
        "ses" if matches!(letter, 'a' | 'e') => -2,
        _ => return None,
    };
    Some((step, alter))
}

/// Sharps (+) or flats (−) in the key of `tonic` in `mode`.
pub fn key_fifths(tonic: Pitch, mode: &str) -> i32 {
    const STEP_FIFTHS: [i32; 7] = [0, 2, 4, -1, 1, 3, 5];
    let major = STEP_FIFTHS[tonic.step as usize] + 7 * tonic.alter;
    let shift = match mode {
        "minor" => -3,
        "dorian" => -2,
        "phrygian" => -4,
        "lydian" => 1,
        "mixolydian" => -1,
        "locrian" => -5,
        _ => 0,
    };
    (major + shift).clamp(-7, 7)
}

fn lyric_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() || c == '{' || c == '}' {
            chars.next();
        } else if c == '%' {
            while chars.peek().is_some_and(|c| *c != '\n') {
                chars.next();
            }
        } else if c == '"' {
            chars.next();
            let mut word = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                word.push(c);
            }
            words.push(word);
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == '{' || c == '}' {
                    break;
                }
                word.push(c);
                chars.next();
            }
            words.push(word);
        }
    }
    words
}

/// One `\chordmode` entry: `g:7`, `a2:m7`, `f/a`, `r4`.
fn chord_symbol(token: &str, last: Duration) -> std::result::Result<(String, Duration), String> {
    let letters: String = token.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let mut rest = &token[letters.len()..];
    rest = rest.trim_start_matches(['\'', ',']);
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    rest = &rest[digits.len()..];
    let mut dots = 0;
    while let Some(after) = rest.strip_prefix('.') {
        if after.starts_with(|c: char| c.is_ascii_digit()) {
            break;
        }
        dots += 1;
        rest = after;
    }
    let duration = if digits.is_empty() {
        last
    } else {
        let n: u64 = digits.parse().map_err(|_| format!("\"{token}\" has a bad duration"))?;
        if !n.is_power_of_two() || n > 128 {
            return Err(format!("{n} isn't a note value"));
        }
        Duration { log: n.trailing_zeros() as i32, dots, scale: Frac::int(1) }
    };
    let mut duration = duration;
    if let Some(after) = rest.strip_prefix('*') {
        let (n, d) = after.split_once('/').unwrap_or((after, "1"));
        let n: i64 =
            n.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().map_err(|_| format!("\"{token}\" has a bad *"))?;
        let d: i64 = d.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(1);
        duration.scale = Frac::new(n, d.max(1));
        rest = "";
    }
    if matches!(letters.as_str(), "r" | "s" | "R") {
        return Ok((String::new(), duration));
    }
    let (step, alter) = pitch_name(&letters).ok_or_else(|| format!("\"{token}\" isn't a chord (c, g:7, a:m, f/a)"))?;
    let mut text = note_label(step, alter);
    let (modifiers, bass) = match rest.split_once('/') {
        Some((m, b)) => (m, Some(b.trim_start_matches('+'))),
        None => (rest, None),
    };
    if let Some(modifiers) = modifiers.strip_prefix(':') {
        text.push_str(&chord_quality(modifiers));
    } else if !modifiers.is_empty() {
        return Err(format!("\"{token}\" isn't a chord (c, g:7, a:m, f/a)"));
    }
    if let Some(bass) = bass {
        let (step, alter) = pitch_name(bass.trim_end_matches(['\'', ','])).ok_or_else(|| format!("\"{bass}\" isn't a bass note"))?;
        text.push('/');
        text.push_str(&note_label(step, alter));
    }
    Ok((text, duration))
}

/// A `\chordmode` token without its duration: `a2:m7` is `a:m7`.
fn chord_name(token: &str) -> String {
    let letters: String = token.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '\'' || *c == ',').collect();
    let rest = &token[letters.len()..];
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = rest.trim_start_matches('.');
    let rest = match rest.find('*') {
        Some(star) => {
            let after = &rest[star + 1..];
            let end = after.find(|c: char| !(c.is_ascii_digit() || c == '/')).unwrap_or(after.len());
            format!("{}{}", &rest[..star], &after[end..])
        }
        None => rest.to_owned(),
    };
    format!("{letters}{rest}")
}

fn note_label(step: i32, alter: i32) -> String {
    let mut text = ["C", "D", "E", "F", "G", "A", "B"][step as usize].to_owned();
    for _ in 0..alter.abs() {
        text.push(if alter > 0 { '♯' } else { '♭' });
    }
    text
}

/// LilyPond's chord modifiers as a chord symbol's suffix.
fn chord_quality(modifiers: &str) -> String {
    match modifiers {
        "" | "5" => return String::new(),
        "1.5" => return "5".into(),
        "aug" => return "+".into(),
        "dim" => return "°".into(),
        "dim7" => return "°7".into(),
        "m7.5-" | "m7.5" => return "ø7".into(),
        "maj" => return "maj7".into(),
        _ => {}
    }
    let mut out = String::new();
    for (i, part) in modifiers.split('.').enumerate() {
        let part = if let Some(n) = part.strip_suffix('-') {
            format!("♭{n}")
        } else if let Some(n) = part.strip_suffix('+') {
            format!("♯{n}")
        } else {
            part.to_owned()
        };
        if i > 0 && !part.starts_with(['♭', '♯']) && !out.is_empty() {
            out.push_str("add");
        }
        out.push_str(&part);
    }
    out
}

fn show(tok: &Tok) -> String {
    match tok {
        Tok::Command(name) => format!("\\{name}"),
        Tok::Word(word) => format!("\"{word}\""),
        Tok::Number(n) => n.to_string(),
        Tok::Str(text) => format!("\"{text}\""),
        Tok::Sym(symbol) => format!("\"{symbol}\""),
        Tok::End => "the end".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(pitch_name("cis"), Some((0, 1)));
        assert_eq!(pitch_name("es"), Some((2, -1)));
        assert_eq!(pitch_name("ases"), Some((5, -2)));
        assert_eq!(pitch_name("bes"), Some((6, -1)));
        assert_eq!(pitch_name("x"), None);
    }

    #[test]
    fn keys() {
        let p = |w: &str| {
            let (step, alter) = pitch_name(w).unwrap();
            Pitch { step, alter, octave: 0, forced: false }
        };
        assert_eq!(key_fifths(p("g"), "major"), 1);
        assert_eq!(key_fifths(p("bes"), "major"), -2);
        assert_eq!(key_fifths(p("a"), "minor"), 0);
        assert_eq!(key_fifths(p("fis"), "minor"), 3);
        assert_eq!(key_fifths(p("d"), "dorian"), 0);
    }

    #[test]
    fn chord_symbols() {
        let last = Duration { log: 2, dots: 0, scale: Frac::int(1) };
        assert_eq!(chord_symbol("g:7", last).unwrap().0, "G7");
        assert_eq!(chord_symbol("a2:m7", last).unwrap(), ("Am7".into(), Duration { log: 1, dots: 0, scale: Frac::int(1) }));
        assert_eq!(chord_symbol("bes:maj7", last).unwrap().0, "B♭maj7");
        assert_eq!(chord_symbol("f/a", last).unwrap().0, "F/A");
        assert_eq!(chord_symbol("b:m7.5-", last).unwrap().0, "Bø7");
        assert_eq!(chord_symbol("c:7.9-", last).unwrap().0, "C7♭9");
        assert_eq!(chord_name("a2.:m7"), "a:m7");
        assert_eq!(chord_name("f4/a"), "f/a");
        assert_eq!(chord_name("r1*2"), "r");
    }

    #[test]
    fn parses_and_reports() {
        let file = parse("\\header { title = \"Song\" tagline = ##f }\nmelody = { c4 d }\n\\relative c'' { \\key g \\major \\time 3/4 d4 g,8[ a] b( c) | <d g>2.~\\p }").unwrap();
        assert_eq!(file.header, vec![("title".to_string(), "Song".to_string())]);
        assert_eq!(file.variables.len(), 1);
        let error = parse("{ c4 \\override Stem.color = #red }").unwrap_err();
        assert!(error.message.contains("\\override"), "{error:?}");
        assert!(error.message.contains(DOCS));
        let error = parse("{ c4 h4 }").unwrap_err();
        assert!(error.message.contains("\"h\""), "{error:?}");
        assert_eq!(error.describe("{ c4 h4 }"), format!("line 1: {}", error.message));
    }

    #[test]
    fn lyrics_and_chords() {
        let file = parse("{ c4 d e } \\addlyrics { Hel -- lo __ _ }\n\\chords { c2 g:7 }").unwrap();
        let Music::Lyrics { verses, .. } = &file.music[0] else { panic!() };
        assert_eq!(verses[0].len(), 3);
        assert!(verses[0][0].hyphen && verses[0][1].extender && verses[0][2].skip);
        let Music::Chords(symbols) = &file.music[1] else { panic!() };
        assert_eq!(symbols.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["C", "G7"]);
    }
}
