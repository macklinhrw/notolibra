//! Which instrument plays each staff (docs/sheet-music.md, Playback).
//!
//! A staff's `\with { midiInstrument = "violin" }` names it, as in
//! LilyPond, with General MIDI's names ("acoustic grand", "string
//! ensemble 1", "choir aahs"…; [`GM`]). Without one, its name does
//! ("Violino I", "Vc.", "Flauto", "Soprano"), in English, Italian, German
//! or French and their usual abbreviations; then a choir group makes it a
//! voice; anything else is a piano.
//!
//! Each instrument has its General MIDI program (the built-in sound) and,
//! where BBC Symphony Orchestra Core has it, that patch, or for synths a
//! Pigments preset. Voices, which Core has none of, play on winds (as the
//! teaching videos' orchestra does), and the organ stays on General MIDI.
//!
//! A score can also choose a staff's exact sound ([`Choice`], what the
//! score editor's Instruments panel writes): `midiInstrument` with a
//! library's prefix ("Ivory", "BBC Symphony Orchestra: Violins 1",
//! "Pigments: Voyage", "General MIDI: violin"), or a Pigments preset's name
//! alone. Without one, Settings → Music's defaults decide; they also stand
//! in when the chosen library isn't installed or doesn't load.

use crate::model::Score;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Keyboard,
    Strings,
    Woodwinds,
    Brass,
    Percussion,
    Voices,
    Synth,
    Other,
}

/// An instrument a staff can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instrument {
    pub id: &'static str,
    pub family: Family,
    /// General MIDI program, 0-based.
    pub program: u8,
    /// BBC Symphony Orchestra Core: (family, patch), the names its own
    /// browser shows ("Strings", "Violins 1").
    pub bbc: Option<(&'static str, &'static str)>,
    /// Arturia Pigments: the preset that plays it.
    pub pigments: Option<&'static str>,
    /// The lowest note it plays well, for checking a loaded patch sounds.
    pub probe: u8,
}

const fn inst(id: &'static str, family: Family, program: u8, bbc: Option<(&'static str, &'static str)>, probe: u8) -> Instrument {
    Instrument { id, family, program, bbc, pigments: None, probe }
}

/// A synth: plain, classic Pigments factory presets (tagged Simple, not
/// sequenced).
const fn synth(id: &'static str, program: u8, preset: &'static str, probe: u8) -> Instrument {
    Instrument { id, family: Family::Synth, program, bbc: None, pigments: Some(preset), probe }
}

use Family::*;

pub const PIANO: Instrument = inst("piano", Keyboard, 0, None, 60);

/// Every instrument, by id.
pub const ALL: &[Instrument] = &[
    PIANO,
    inst("harpsichord", Keyboard, 6, None, 60),
    inst("organ", Keyboard, 19, None, 60),
    inst("violins 1", Strings, 48, Some(("Strings", "Violins 1")), 67),
    inst("violins 2", Strings, 48, Some(("Strings", "Violins 2")), 67),
    inst("violas", Strings, 48, Some(("Strings", "Violas")), 60),
    inst("celli", Strings, 48, Some(("Strings", "Celli")), 48),
    inst("basses", Strings, 48, Some(("Strings", "Basses")), 41),
    inst("violin", Strings, 40, Some(("Strings", "Violins 1")), 67),
    inst("viola", Strings, 41, Some(("Strings", "Violas")), 60),
    inst("cello", Strings, 42, Some(("Strings", "Celli")), 48),
    inst("contrabass", Strings, 43, Some(("Strings", "Basses")), 41),
    inst("piccolo", Woodwinds, 72, Some(("Woodwinds", "Piccolo")), 79),
    inst("flute", Woodwinds, 73, Some(("Woodwinds", "Flute")), 72),
    inst("flutes", Woodwinds, 73, Some(("Woodwinds", "Flutes a3")), 72),
    inst("oboe", Woodwinds, 68, Some(("Woodwinds", "Oboe")), 67),
    inst("oboes", Woodwinds, 68, Some(("Woodwinds", "Oboes a3")), 67),
    inst("clarinet", Woodwinds, 71, Some(("Woodwinds", "Clarinet")), 62),
    inst("clarinets", Woodwinds, 71, Some(("Woodwinds", "Clarinets a3")), 62),
    inst("bassoon", Woodwinds, 70, Some(("Woodwinds", "Bassoon")), 50),
    inst("bassoons", Woodwinds, 70, Some(("Woodwinds", "Bassoons a3")), 50),
    inst("horn", Brass, 60, Some(("Brass", "Horn")), 60),
    inst("horns", Brass, 60, Some(("Brass", "Horns a4")), 60),
    inst("trumpet", Brass, 56, Some(("Brass", "Trumpet")), 67),
    inst("trumpets", Brass, 56, Some(("Brass", "Trumpets a2")), 67),
    inst("trombone", Brass, 57, Some(("Brass", "Tenor Trombone")), 55),
    inst("trombones", Brass, 57, Some(("Brass", "Tenor Trombones a3")), 55),
    inst("bass trombones", Brass, 57, Some(("Brass", "Bass Trombones a2")), 48),
    inst("tuba", Brass, 58, Some(("Brass", "Tuba")), 41),
    inst("timpani", Percussion, 47, Some(("Percussion", "Timpani")), 45),
    inst("harp", Percussion, 46, Some(("Percussion", "Harp")), 60),
    inst("celeste", Percussion, 8, Some(("Percussion", "Celeste")), 72),
    inst("glockenspiel", Percussion, 9, Some(("Percussion", "Glockenspiel")), 79),
    inst("xylophone", Percussion, 13, Some(("Percussion", "Xylophone")), 72),
    inst("marimba", Percussion, 12, Some(("Percussion", "Marimba")), 60),
    inst("vibraphone", Percussion, 11, Some(("Percussion", "Vibraphone")), 60),
    inst("tubular bells", Percussion, 14, Some(("Percussion", "Tubular Bells")), 60),
    inst("soprano", Voices, 52, Some(("Woodwinds", "Flutes a3")), 72),
    inst("alto", Voices, 52, Some(("Woodwinds", "Clarinets a3")), 62),
    inst("tenor", Voices, 52, Some(("Woodwinds", "Bassoons a3")), 55),
    inst("bass", Voices, 52, Some(("Woodwinds", "Bassoons a3")), 48),
    inst("guitar", Other, 24, None, 60),
    synth("synth lead", 81, "Back To Analog", 60),
    synth("synth pad", 89, "Voyage", 60),
    synth("synth bass", 38, "Fingered Bass", 36),
    synth("synth strings", 50, "Call Me Monday", 60),
    synth("synth brass", 62, "Vintage Brass", 60),
];

/// Pigments' preset types as instruments, for a preset `midiInstrument`
/// names when Pigments is off.
fn of_kind(kind: &str) -> &'static Instrument {
    let id = match kind {
        "Pad" | "Template" | "Space" | "SFX" | "Sequence" => "synth pad",
        "Bass" => "synth bass",
        "Strings" => "synth strings",
        "Brass" => "synth brass",
        "Keys" => return by_program(4),
        "Organ" => "organ",
        "Percussion" => "marimba",
        _ => "synth lead",
    };
    by_id(id).unwrap_or(&PIANO)
}

pub fn by_id(id: &str) -> Option<&'static Instrument> {
    ALL.iter().find(|i| i.id == id)
}

/// General MIDI's 128 program names, as LilyPond's `midiInstrument` takes
/// them.
pub const GM: [&str; 128] = [
    "acoustic grand",
    "bright acoustic",
    "electric grand",
    "honky-tonk",
    "electric piano 1",
    "electric piano 2",
    "harpsichord",
    "clav",
    "celesta",
    "glockenspiel",
    "music box",
    "vibraphone",
    "marimba",
    "xylophone",
    "tubular bells",
    "dulcimer",
    "drawbar organ",
    "percussive organ",
    "rock organ",
    "church organ",
    "reed organ",
    "accordion",
    "harmonica",
    "concertina",
    "acoustic guitar (nylon)",
    "acoustic guitar (steel)",
    "electric guitar (jazz)",
    "electric guitar (clean)",
    "electric guitar (muted)",
    "overdriven guitar",
    "distorted guitar",
    "guitar harmonics",
    "acoustic bass",
    "electric bass (finger)",
    "electric bass (pick)",
    "fretless bass",
    "slap bass 1",
    "slap bass 2",
    "synth bass 1",
    "synth bass 2",
    "violin",
    "viola",
    "cello",
    "contrabass",
    "tremolo strings",
    "pizzicato strings",
    "orchestral harp",
    "timpani",
    "string ensemble 1",
    "string ensemble 2",
    "synthstrings 1",
    "synthstrings 2",
    "choir aahs",
    "voice oohs",
    "synth voice",
    "orchestra hit",
    "trumpet",
    "trombone",
    "tuba",
    "muted trumpet",
    "french horn",
    "brass section",
    "synthbrass 1",
    "synthbrass 2",
    "soprano sax",
    "alto sax",
    "tenor sax",
    "baritone sax",
    "oboe",
    "english horn",
    "bassoon",
    "clarinet",
    "piccolo",
    "flute",
    "recorder",
    "pan flute",
    "blown bottle",
    "shakuhachi",
    "whistle",
    "ocarina",
    "lead 1 (square)",
    "lead 2 (sawtooth)",
    "lead 3 (calliope)",
    "lead 4 (chiff)",
    "lead 5 (charang)",
    "lead 6 (voice)",
    "lead 7 (fifths)",
    "lead 8 (bass+lead)",
    "pad 1 (new age)",
    "pad 2 (warm)",
    "pad 3 (polysynth)",
    "pad 4 (choir)",
    "pad 5 (bowed)",
    "pad 6 (metallic)",
    "pad 7 (halo)",
    "pad 8 (sweep)",
    "fx 1 (rain)",
    "fx 2 (soundtrack)",
    "fx 3 (crystal)",
    "fx 4 (atmosphere)",
    "fx 5 (brightness)",
    "fx 6 (goblin)",
    "fx 7 (echoes)",
    "fx 8 (sci-fi)",
    "sitar",
    "banjo",
    "shamisen",
    "koto",
    "kalimba",
    "bagpipe",
    "fiddle",
    "shanai",
    "tinkle bell",
    "agogo",
    "steel drums",
    "woodblock",
    "taiko drum",
    "melodic tom",
    "synth drum",
    "reverse cymbal",
    "guitar fret noise",
    "breath noise",
    "seashore",
    "bird tweet",
    "telephone ring",
    "helicopter",
    "applause",
    "gunshot",
];

/// What plays a staff: its instrument and, for `midiInstrument`, the
/// General MIDI program it names (which may be one no instrument here has).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Casting {
    pub instrument: &'static Instrument,
    pub program: u8,
    /// Named by `midiInstrument`.
    pub explicit: bool,
    /// The exact sound the score chose, if it chose one.
    pub forced: Option<crate::perform::Sound>,
}

impl Casting {
    /// What Settings → Music would play this staff on.
    pub fn unforced(self) -> Casting {
        Casting { forced: None, ..self }
    }
}

pub const IVORY: &str = "Ivory";
pub const BBC: &str = "BBC Symphony Orchestra: ";
pub const PIGMENTS: &str = "Pigments: ";
pub const GENERAL_MIDI: &str = "General MIDI: ";

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    (text.len() >= prefix.len() && text.is_char_boundary(prefix.len()) && text[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| text[prefix.len()..].trim())
}

/// The exact sound a `midiInstrument` value names, with the instrument it
/// stands for (its General MIDI program and test note): `None` for a
/// General MIDI name alone (an instrument; Settings → Music picks its
/// sound) or a value nothing knows.
pub fn exact(value: &str, second: bool) -> Option<(crate::perform::Sound, &'static Instrument, u8)> {
    use crate::perform::Sound;
    let value = value.trim();
    if value.eq_ignore_ascii_case(IVORY) {
        return Some((Sound::Ivory, &PIANO, 0));
    }
    if let Some(name) = strip_prefix_ci(value, GENERAL_MIDI) {
        let program = GM.iter().position(|g| g.eq_ignore_ascii_case(name))? as u8;
        return Some((Sound::BuiltIn, from_program(program, second), program));
    }
    if let Some(patch) = strip_prefix_ci(value, BBC) {
        let instrument = ALL.iter().find(|i| i.bbc.is_some_and(|(_, p)| p.eq_ignore_ascii_case(patch)))?;
        let (family, patch) = instrument.bbc?;
        return Some((Sound::Bbc(family, patch), instrument, instrument.program));
    }
    let name = strip_prefix_ci(value, PIGMENTS).unwrap_or(value);
    if GM.iter().any(|g| g.eq_ignore_ascii_case(name)) && strip_prefix_ci(value, PIGMENTS).is_none() {
        return None;
    }
    let preset = crate::pigments::find(name)?;
    let instrument = of_kind(&preset.kind);
    Some((Sound::Pigments(preset.name), instrument, instrument.program))
}

/// The `midiInstrument` value that chooses `sound` (built-in: `program`).
pub fn choice_value(sound: crate::perform::Sound, program: u8) -> String {
    use crate::perform::Sound;
    match sound {
        Sound::BuiltIn => format!("{GENERAL_MIDI}{}", GM[program as usize % 128]),
        Sound::Ivory => IVORY.into(),
        Sound::Bbc(_, patch) => format!("{BBC}{patch}"),
        Sound::Pigments(preset) => format!("{PIGMENTS}{preset}"),
    }
}

/// A sound as people read it: "BBC SO · Violins 1", "Built-in · Violin".
pub fn describe(sound: crate::perform::Sound, program: u8) -> String {
    use crate::perform::Sound;
    match sound {
        Sound::BuiltIn => format!("Built-in · {}", title(GM[program as usize % 128])),
        Sound::Ivory => "Ivory · American Concert D".into(),
        Sound::Bbc(_, patch) => format!("BBC SO · {patch}"),
        Sound::Pigments(preset) => format!("Pigments · {preset}"),
    }
}

fn title(name: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    for ch in name.chars() {
        if start {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
        start = ch == ' ' || ch == '(';
    }
    out
}

/// One sound a staff can choose, for the Instruments panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The `midiInstrument` value; `None` for the default.
    pub value: Option<String>,
    pub label: String,
    pub group: String,
}

/// Every sound there is to choose, the installed libraries first: Ivory,
/// BBC SO's patches, Pigments' presets by type, then General MIDI's 128.
pub fn catalog(installed: crate::perform::Library) -> Vec<Entry> {
    let mut out = Vec::new();
    if installed.ivory {
        out.push(Entry { value: Some(IVORY.into()), label: "American Concert D".into(), group: "Ivory".into() });
    }
    if installed.bbc {
        let mut seen = Vec::new();
        for i in ALL {
            if let Some((family, patch)) = i.bbc
                && !seen.contains(&patch)
            {
                seen.push(patch);
                out.push(Entry {
                    value: Some(format!("{BBC}{patch}")),
                    label: patch.into(),
                    group: format!("BBC Symphony Orchestra · {family}"),
                });
            }
        }
    }
    if installed.pigments {
        for p in crate::pigments::presets() {
            let kind = if p.kind.is_empty() { "Other" } else { p.kind.as_str() };
            out.push(Entry { value: Some(format!("{PIGMENTS}{}", p.name)), label: p.name.into(), group: format!("Pigments · {kind}") });
        }
    }
    for name in GM {
        out.push(Entry { value: Some(format!("{GENERAL_MIDI}{name}")), label: title(name), group: "Built-in".into() });
    }
    out
}

/// The instrument of each staff.
pub fn cast(score: &Score) -> Vec<Casting> {
    (0..score.staves.len()).map(|staff| cast_staff(score, staff)).collect()
}

fn cast_staff(score: &Score, staff: usize) -> Casting {
    let s = &score.staves[staff];
    let second = s.name.as_deref().map(is_second).unwrap_or(false);
    if let Some(value) = &s.midi_instrument {
        if let Some((sound, instrument, program)) = exact(value, second) {
            return Casting { instrument, program, explicit: true, forced: Some(sound) };
        }
        let name = value.trim().to_lowercase();
        if let Some(program) = GM.iter().position(|g| *g == name) {
            let program = program as u8;
            let instrument = from_program(program, second);
            return Casting { instrument, program, explicit: true, forced: None };
        }
        log::warn!(
            "score: midiInstrument \"{value}\" names no instrument or sound (docs/sheet-music.md, Playback); its staff name decides"
        );
    }
    let choir = score.groups.iter().any(|g| g.choir && (g.first..=g.last).contains(&staff));
    let instrument =
        s.name.as_deref().and_then(|name| from_name(name, choir)).unwrap_or(if choir { by_id("soprano").unwrap() } else { &PIANO });
    Casting { instrument, program: instrument.program, explicit: false, forced: None }
}

/// "Violino II", "Vl. 2", "Violins 2": the second violins.
fn is_second(name: &str) -> bool {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| *w == "ii" || *w == "2")
}

/// The instrument a General MIDI program is closest to.
fn from_program(program: u8, second: bool) -> &'static Instrument {
    let id = match program {
        0..=5 => "piano",
        6 | 7 => "harpsichord",
        8 => "celeste",
        9 => "glockenspiel",
        10 | 14 => "tubular bells",
        11 => "vibraphone",
        12 => "marimba",
        13 => "xylophone",
        16..=23 => "organ",
        24..=31 => "guitar",
        38 | 39 => "synth bass",
        32..=37 => "contrabass",
        40 | 110 if second => "violins 2",
        40 | 110 => "violin",
        41 => "viola",
        42 => "cello",
        43 => "contrabass",
        50 | 51 => "synth strings",
        44 | 45 | 48 | 49 if second => "violins 2",
        44 | 45 | 48 | 49 => "violins 1",
        46 => "harp",
        47 => "timpani",
        52 | 53 => "soprano",
        54 | 88..=103 => "synth pad",
        80..=87 => "synth lead",
        62 | 63 => "synth brass",
        56 | 59 => "trumpet",
        57 => "trombone",
        58 => "tuba",
        60 | 61 => "horn",
        68 | 69 => "oboe",
        70 => "bassoon",
        71 | 64..=67 => "clarinet",
        72 => "piccolo",
        73..=79 => "flute",
        _ => return by_program(program),
    };
    by_id(id).unwrap_or(&PIANO)
}

/// A program none of ours is: General MIDI only.
fn by_program(program: u8) -> &'static Instrument {
    // Leaked once per program: a handful at most in a session.
    static OTHERS: std::sync::OnceLock<std::sync::Mutex<Vec<&'static Instrument>>> = std::sync::OnceLock::new();
    let others = OTHERS.get_or_init(Default::default);
    let mut others = others.lock().unwrap();
    if let Some(found) = others.iter().find(|i| i.program == program) {
        return found;
    }
    let made: &'static Instrument = Box::leak(Box::new(inst(GM[program as usize], Other, program, None, 60)));
    others.push(made);
    made
}

/// The instrument a staff's name says, in the languages scores are
/// printed in.
fn from_name(name: &str, choir: bool) -> Option<&'static Instrument> {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |options: &[&str]| words.iter().any(|w| options.contains(w));
    let starts = |options: &[&str]| words.iter().any(|w| options.iter().any(|o| w.starts_with(o)));
    let second = is_second(name);
    let id = if starts(&["synth", "pigments"]) || has(&["pad", "lead"]) {
        if lower.contains("bass") {
            "synth bass"
        } else if lower.contains("pad") {
            "synth pad"
        } else if lower.contains("string") {
            "synth strings"
        } else if lower.contains("brass") {
            "synth brass"
        } else {
            "synth lead"
        }
    } else if starts(&["violin", "violon", "geige"]) && !starts(&["violoncell", "violone"])
        || has(&["vl", "vn", "vln", "vni", "vl1", "vl2"])
    {
        if second { "violins 2" } else { "violins 1" }
    } else if starts(&["viola", "viole", "bratsch"]) || has(&["va", "vla", "br"]) {
        "violas"
    } else if starts(&["violoncell", "cello", "celli", "violonchel"]) || has(&["vc", "vlc", "vcl"]) {
        "celli"
    } else if starts(&["kontrabass", "contrabass", "contrebasse", "violone", "double bass", "doublebass"])
        || has(&["cb", "kb", "db"])
        || (has(&["bass", "basses", "basso", "bassi"]) && !choir && !lower.contains("trombon") && !lower.contains("clarinet"))
    {
        "basses"
    } else if starts(&["piccolo", "ottavino"]) || has(&["picc"]) {
        "piccolo"
    } else if starts(&["flaut", "flute", "flöte", "flote"]) || has(&["fl", "fls"]) {
        if lower.contains("a3") || lower.contains("flutes") || lower.contains("flauti") { "flutes" } else { "flute" }
    } else if starts(&["oboe", "oboi", "hautbois"]) || has(&["ob", "obs"]) {
        if lower.contains("a3") || lower.contains("oboes") || lower.contains("oboi") { "oboes" } else { "oboe" }
    } else if starts(&["clarinet", "klarinett", "clarinette", "basset"]) || has(&["cl", "cls", "clt"]) {
        if lower.contains("a3") || lower.contains("clarinets") || lower.contains("clarinetti") { "clarinets" } else { "clarinet" }
    } else if starts(&["fagott", "bassoon", "basson"]) || has(&["fg", "bsn", "fag"]) {
        if lower.contains("a3") || lower.contains("bassoons") || lower.contains("fagotti") { "bassoons" } else { "bassoon" }
    } else if (starts(&["corn", "horn"]) && !starts(&["cornet"])) || has(&["cor", "hn", "hns"]) {
        if lower.contains("a4") || lower.contains("horns") || lower.contains("corni") { "horns" } else { "horn" }
    } else if starts(&["tromba", "trombe", "trumpet", "trompete", "trompette", "clarino", "clarini"]) || has(&["tpt", "tpts", "tr", "trp"])
    {
        if lower.contains("a2") || lower.contains("trumpets") || lower.contains("trombe") { "trumpets" } else { "trumpet" }
    } else if starts(&["trombon", "posaune"]) || has(&["trb", "tbn", "tbns", "pos"]) {
        if lower.contains("bass") {
            "bass trombones"
        } else if lower.contains("a3") || lower.contains("trombones") || lower.contains("tromboni") {
            "trombones"
        } else {
            "trombone"
        }
    } else if starts(&["tuba"]) || has(&["tb"]) {
        "tuba"
    } else if starts(&["timp", "pauke", "timbales"]) {
        "timpani"
    } else if starts(&["harp", "arpa", "harfe", "harpe"]) && !starts(&["harpsichord"]) {
        "harp"
    } else if starts(&["celest", "celesta"]) {
        "celeste"
    } else if starts(&["glock"]) {
        "glockenspiel"
    } else if starts(&["xylo"]) {
        "xylophone"
    } else if starts(&["marimba"]) {
        "marimba"
    } else if starts(&["vibra"]) {
        "vibraphone"
    } else if starts(&["campan", "tubular", "chimes"]) {
        "tubular bells"
    } else if starts(&["organ", "organo", "orgel", "orgue"]) {
        "organ"
    } else if starts(&["cembalo", "harpsichord", "clavecin"]) {
        "harpsichord"
    } else if starts(&["guitar", "chitarra", "gitarre", "guitare"]) {
        "guitar"
    } else if starts(&["sopran", "canto", "treble"]) || (choir && has(&["s"])) {
        "soprano"
    } else if starts(&["alto", "contralto", "mezzo"]) || (choir && has(&["a", "alt"])) {
        "alto"
    } else if starts(&["tenor"]) || (choir && has(&["t"])) {
        "tenor"
    } else if starts(&["bariton"]) || (choir && (starts(&["bass"]) || has(&["b"]))) {
        "bass"
    } else if starts(&["piano", "klavier", "fortepiano", "clavier"]) || has(&["pf", "pno", "pft"]) {
        "piano"
    } else {
        return None;
    };
    by_id(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(source: &str) -> Vec<&'static str> {
        let score = crate::read_lilypond(source).unwrap();
        cast(&score).iter().map(|c| c.instrument.id).collect()
    }

    #[test]
    fn names_and_midi_instruments() {
        let staff = |name: &str| format!("\\new Staff \\with {{ instrumentName = \"{name}\" }} {{ c'1 }}");
        let names = [
            "Violino I",
            "Violino II",
            "Viola",
            "Vc., Basso ed Organo",
            "Contrabasso",
            "Flauto",
            "Oboi",
            "Clarinetto in B",
            "Fagotto",
            "Corno in F",
            "Tromba in D",
            "Trombone",
            "Timpani",
            "Arpa",
            "Pianoforte",
            "Organo",
            "Soprano",
        ];
        let source = format!("<< {} >>", names.iter().map(|n| staff(n)).collect::<Vec<_>>().join(" "));
        assert_eq!(
            ids(&source),
            [
                "violins 1",
                "violins 2",
                "violas",
                "celli",
                "basses",
                "flute",
                "oboes",
                "clarinet",
                "bassoon",
                "horn",
                "trumpet",
                "trombone",
                "timpani",
                "harp",
                "piano",
                "organ",
                "soprano"
            ]
        );
        // A choir's Basso is a voice; a lone staff with no name is a piano.
        let choir = "\\new ChoirStaff << \\new Staff \\with { instrumentName = \"Soprano\" } { c''1 } \\new Staff \\with { instrumentName = \"Alto\" } { c'1 } \\new Staff \\with { instrumentName = \"Tenore\" } { c1 } \\new Staff \\with { instrumentName = \"Basso\" } { c,1 } >>";
        assert_eq!(ids(choir), ["soprano", "alto", "tenor", "bass"]);
        assert_eq!(ids("{ c'1 }"), ["piano"]);
        // `midiInstrument` wins, with LilyPond's Scheme string or a plain one.
        let named = "<< \\new Staff \\with { instrumentName = \"Right hand\" midiInstrument = #\"flute\" } { c''1 } \\new Staff \\with { midiInstrument = \"choir aahs\" } { c'1 } \\new Staff \\with { midiInstrument = \"electric piano 1\" } { c'1 } >>";
        let score = crate::read_lilypond(named).unwrap();
        let cast = cast(&score);
        assert_eq!((cast[0].instrument.id, cast[1].instrument.id, cast[2].program), ("flute", "soprano", 4));
    }

    #[test]
    fn a_score_chooses_exact_sounds() {
        use crate::perform::{Library, Sound, sound_for};
        let source = r#"<< \new Staff \with { instrumentName = "Violino I" midiInstrument = "General MIDI: violin" } { c''1 }
            \new Staff \with { instrumentName = "Flauto" midiInstrument = "BBC Symphony Orchestra: Celli" } { c'1 }
            \new Staff \with { midiInstrument = "ivory" } { c'1 }
            \new Staff \with { instrumentName = "Viola" midiInstrument = "BBC Symphony Orchestra: Kazoo" } { c'1 }
            \new Staff \with { instrumentName = "Viola" } { c'1 } >>"#;
        let score = crate::read_lilypond(source).unwrap();
        let cast = cast(&score);
        let everything = Library { ivory: true, bbc: true, pigments: true };
        let sounds: Vec<Sound> = cast.iter().map(|c| sound_for(c, everything)).collect();
        // Chosen sounds win over the defaults; an unknown patch leaves it to them.
        assert_eq!(
            sounds,
            [
                Sound::BuiltIn,
                Sound::Bbc("Strings", "Celli"),
                Sound::Ivory,
                Sound::Bbc("Strings", "Violas"),
                Sound::Bbc("Strings", "Violas")
            ]
        );
        assert_eq!(cast[0].program, 40);
        let nothing = Library::default();
        assert_eq!(sound_for(&cast[1], nothing), Sound::Bbc("Strings", "Celli"));
        assert_eq!(sound_for(&cast[1].unforced(), nothing), Sound::BuiltIn);
        // What the panel writes reads back as the same sound.
        for (sound, program) in [(Sound::BuiltIn, 52), (Sound::Ivory, 0), (Sound::Bbc("Brass", "Horns a4"), 60)] {
            let value = choice_value(sound, program);
            assert_eq!(exact(&value, false).map(|(s, _, p)| (s, p)), Some((sound, program)), "{value}");
        }
        assert!(catalog(Library::default()).iter().all(|e| e.group == "Built-in"));
        assert_eq!(catalog(Library::default()).len(), 128);
        // A lone staff keeps its choice through the writer.
        let mut one = crate::read_lilypond("{ c'1 }").unwrap();
        one.staves[0].midi_instrument = Some(choice_value(Sound::Ivory, 0));
        let text = crate::write::write(&one);
        assert!(text.contains("midiInstrument = \"Ivory\""), "{text}");
        assert_eq!(crate::read_lilypond(&text).unwrap().staves[0].midi_instrument.as_deref(), Some("Ivory"));
    }
}
