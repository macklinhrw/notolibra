//! Limits and stages as settings (docs/learn-language-courses.md, "Limits
//! are settings, the defaults a guide"). Macklin: limits "should be able to
//! be manually set by the user or set for them by the tutor on request; the
//! defaults are just a guide".
//!
//! | Setting | Where it's kept | Default |
//! |---|---|---|
//! | New cards and reviews a day, across lessons | `Learning/Settings.md` | 30 and 300 |
//! | New cards and reviews a day, per lesson | the lesson note | from its minutes a day, else 10 and 100 |
//! | Per review, optional (`review_limits:`) | the lesson note or a deck | none |
//! | The stages (`stages:`) | a deck, else the lesson | the first review at once, the rest at 3 days' stability |
//! | Card audio plays by itself (`autoplay_audio`) | `Learning/Settings.md` | on |
//!
//! ```markdown
//! ---
//! type: learn-settings
//! new_per_day: 40
//! reviews_per_day: 300
//! set_by: { new_per_day: you }
//! ---
//! ```
//!
//! **Who set each value** is `set_by:`, a map from a setting's name to
//! `you` or `tutor`; a setting it doesn't name is the default. A lesson's
//! `new_per_day` or `reviews_per_day` written by hand before `set_by`
//! existed (a number that isn't what its minutes a day give) counts as set
//! by you. A value set by the learner or the tutor stays until changed; a
//! lesson's default limits follow its minutes a day.
//!
//! **Per review** (a deck's or the lesson's `review_limits:`): a review's
//! own caps, by its name or kind, within the lesson's:
//!
//! ```yaml
//! review_limits:
//!   - { review: stroke, new: 5, reviews: 50 }
//! ```
//!
//! **Stages** (a deck's or the lesson's `stages:`): when each review of a
//! card starts. `after` is `start`, another review of the card (it starts
//! once that one's stability reaches `stability` days, 3 by default), or a
//! place, as `taught_in` names one (it starts once the learner is past it).
//! `review: sense` sets when a new sense joins the card's first review.
//!
//! ```yaml
//! stages:
//!   - { review: production, after: recognition, stability: 3 }
//!   - { review: stroke, after: "[[Tobira 1.pdf#page=80]]" }
//!   - { review: pitch, after: start }
//! ```

use crate::props::{Props, object_list, set, set_raw};
use note_model::frontmatter::PropertyValue;

/// The settings note, in the `Learning` folder.
pub const FILE: &str = "Settings.md";
pub const TYPE: &str = "learn-settings";
/// New cards and reviews a day across every lesson, by default (Anki's
/// global limits).
pub const DEFAULT_NEW: u32 = 30;
pub const DEFAULT_REVIEWS: u32 = 300;
/// Whether a card's audio plays by itself (`crate::audio::autoplay`), by default.
pub const DEFAULT_AUTOPLAY: bool = true;
/// The stability (days) a review needs before the next stage starts, and a
/// new sense joins the first review, by default.
pub const STAGE_STABILITY: f32 = 3.;
/// The name `stages:` gives the senses' stage.
pub const SENSE_STAGE: &str = "sense";

/// `Learning/Settings.md`.
pub fn path() -> String {
    format!("{}/{FILE}", crate::FOLDER)
}

/// Who set a value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SetBy {
    #[default]
    Default,
    You,
    Tutor,
}

impl SetBy {
    pub fn id(self) -> &'static str {
        match self {
            SetBy::Default => "default",
            SetBy::You => "you",
            SetBy::Tutor => "tutor",
        }
    }

    /// As a settings screen shows it: "default", "set by you", "set by the tutor".
    pub fn label(self) -> &'static str {
        match self {
            SetBy::Default => "default",
            SetBy::You => "set by you",
            SetBy::Tutor => "set by the tutor",
        }
    }

    pub fn parse(text: &str) -> Option<SetBy> {
        match text.trim().to_lowercase().as_str() {
            "default" => Some(SetBy::Default),
            "you" | "learner" | "user" => Some(SetBy::You),
            "tutor" => Some(SetBy::Tutor),
            _ => None,
        }
    }
}

/// A value and who set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting<T> {
    pub value: T,
    pub set_by: SetBy,
}

/// The settings across lessons (`Learning/Settings.md`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub new_per_day: Setting<u32>,
    pub reviews_per_day: Setting<u32>,
    /// A card's audio plays by itself: on its first look, on a front that
    /// has a clip (a listening review), and with the answer.
    pub autoplay_audio: Setting<bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            new_per_day: Setting { value: DEFAULT_NEW, set_by: SetBy::Default },
            reviews_per_day: Setting { value: DEFAULT_REVIEWS, set_by: SetBy::Default },
            autoplay_audio: Setting { value: DEFAULT_AUTOPLAY, set_by: SetBy::Default },
        }
    }
}

impl Settings {
    pub fn parse(content: &str) -> Settings {
        let props = Props::read(content);
        let set_by = set_by_of(&props);
        let get = |name: &str, default: u32| {
            let by = who(&set_by, name);
            match props.number(name) {
                Some(n) => {
                    Setting { value: n.max(0.) as u32, set_by: if by == SetBy::Default && n as u32 != default { SetBy::You } else { by } }
                }
                None => Setting { value: default, set_by: SetBy::Default },
            }
        };
        let autoplay_audio = match props.bool("autoplay_audio") {
            Some(on) => Setting {
                value: on,
                set_by: match who(&set_by, "autoplay_audio") {
                    SetBy::Default if on != DEFAULT_AUTOPLAY => SetBy::You,
                    by => by,
                },
            },
            None => Setting { value: DEFAULT_AUTOPLAY, set_by: SetBy::Default },
        };
        Settings { new_per_day: get("new_per_day", DEFAULT_NEW), reviews_per_day: get("reviews_per_day", DEFAULT_REVIEWS), autoplay_audio }
    }
}

/// A new settings note.
pub fn new_note() -> String {
    format!(
        "---\ntype: {TYPE}\nnew_per_day: {DEFAULT_NEW}\nreviews_per_day: {DEFAULT_REVIEWS}\nautoplay_audio: {DEFAULT_AUTOPLAY}\n---\nLearn's settings across every lesson: its limits, and whether a card's audio plays by itself. `set_by` says who set a value (you or the tutor); the rest are the defaults.\n"
    )
}

/// `set_by:`, read.
pub fn set_by_of(props: &Props) -> Vec<(String, SetBy)> {
    props.objects("set_by").into_iter().flatten().filter_map(|(k, v)| Some((k, SetBy::parse(&v)?))).collect()
}

/// Who set `name`, by `set_by`.
pub fn who(set_by: &[(String, SetBy)], name: &str) -> SetBy {
    set_by.iter().find(|(k, _)| k == name).map_or(SetBy::Default, |(_, b)| *b)
}

/// A review's own daily caps (`review_limits:`).
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewLimit {
    /// The review's name or kind.
    pub review: String,
    pub new_per_day: Option<u32>,
    pub reviews_per_day: Option<u32>,
}

pub fn review_limits(props: &Props) -> Vec<ReviewLimit> {
    props
        .objects("review_limits")
        .iter()
        .filter_map(|pairs| {
            let get = |keys: &[&str]| {
                pairs
                    .iter()
                    .find(|(k, _)| keys.contains(&k.as_str()))
                    .and_then(|(_, v)| v.trim().parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                    .map(|n| n.max(0.) as u32)
            };
            let review = pairs.iter().find(|(k, _)| k == "review").map(|(_, v)| v.trim().to_owned()).filter(|r| !r.is_empty())?;
            Some(ReviewLimit { review, new_per_day: get(&["new", "new_per_day"]), reviews_per_day: get(&["reviews", "reviews_per_day"]) })
        })
        .collect()
}

/// When a stage starts.
#[derive(Clone, Debug, PartialEq)]
pub enum After {
    /// With the card.
    Start,
    /// Once this review of the card has the rule's stability.
    Review(String),
    /// Once the learner is past this place (as `taught_in` names one).
    Place(String),
}

impl After {
    pub fn parse(text: &str) -> After {
        let t = text.trim();
        match t.to_lowercase().as_str() {
            "" | "start" | "none" | "-" => After::Start,
            _ if t.starts_with("[[") || t.starts_with("http") => After::Place(t.to_owned()),
            _ => After::Review(t.to_owned()),
        }
    }

    pub fn text(&self) -> String {
        match self {
            After::Start => "start".into(),
            After::Review(r) => r.clone(),
            After::Place(p) => p.clone(),
        }
    }
}

/// One review's stage (`stages:`).
#[derive(Clone, Debug, PartialEq)]
pub struct StageRule {
    pub review: String,
    pub after: After,
    /// Days of stability `after` (a review) needs.
    pub stability: f32,
}

pub fn stages(props: &Props) -> Vec<StageRule> {
    props
        .objects("stages")
        .iter()
        .filter_map(|pairs| {
            let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim());
            let review = get("review").filter(|r| !r.is_empty())?.to_owned();
            let stability =
                get("stability").and_then(|s| s.parse::<f32>().ok()).filter(|s| s.is_finite() && *s >= 0.).unwrap_or(STAGE_STABILITY);
            Some(StageRule { review, after: After::parse(get("after").unwrap_or("")), stability })
        })
        .collect()
}

/// A change to a setting. `None` puts a limit back to its default.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    NewPerDay(Option<u32>),
    ReviewsPerDay(Option<u32>),
    /// A review's caps; both `None` removes them.
    ReviewLimit {
        review: String,
        new_per_day: Option<u32>,
        reviews_per_day: Option<u32>,
    },
    /// A review's stage; `None` removes the rule (the default stage).
    Stage {
        review: String,
        rule: Option<(After, f32)>,
    },
    /// Whether card audio plays by itself (`Learning/Settings.md` only);
    /// `None` puts it back to the default (on).
    AutoplayAudio(Option<bool>),
}

impl Change {
    /// Its name in `set_by`.
    pub fn key(&self) -> &'static str {
        match self {
            Change::NewPerDay(_) => "new_per_day",
            Change::ReviewsPerDay(_) => "reviews_per_day",
            Change::ReviewLimit { .. } => "review_limits",
            Change::Stage { .. } => "stages",
            Change::AutoplayAudio(_) => "autoplay_audio",
        }
    }

    /// In words, for the log: "new_per_day 15", "stroke: 5 new a day".
    pub fn describe(&self) -> String {
        let value = |v: &Option<u32>| v.map_or("the default".to_owned(), |n| n.to_string());
        match self {
            Change::NewPerDay(v) => format!("new_per_day {}", value(v)),
            Change::ReviewsPerDay(v) => format!("reviews_per_day {}", value(v)),
            Change::ReviewLimit { review, new_per_day: None, reviews_per_day: None } => format!("{review}: no limits of its own"),
            Change::ReviewLimit { review, new_per_day, reviews_per_day } => {
                let mut parts = Vec::new();
                if let Some(n) = new_per_day {
                    parts.push(format!("{n} new"));
                }
                if let Some(n) = reviews_per_day {
                    parts.push(format!("{n} reviews"));
                }
                format!("{review}: {} a day", parts.join(", "))
            }
            Change::AutoplayAudio(None) => "autoplay_audio the default (on)".to_owned(),
            Change::AutoplayAudio(Some(on)) => format!("autoplay_audio {}", if *on { "on" } else { "off" }),
            Change::Stage { review, rule: None } => format!("{review}: the default stage"),
            Change::Stage { review, rule: Some((after, stability)) } => match after {
                After::Start => format!("{review}: starts with the card"),
                After::Review(r) => format!("{review}: starts at {stability} days' stability of {r}"),
                After::Place(p) => format!("{review}: starts after {p}"),
            },
        }
    }
}

/// `content` (a lesson note, a deck or `Settings.md`) with `changes`
/// written, each recorded in `set_by` as `by`'s (a value put back to its
/// default leaves `set_by`). `default_limits`: what `new_per_day` and
/// `reviews_per_day` go back to (a lesson's from its minutes a day).
pub fn apply(content: &str, changes: &[Change], by: SetBy, default_limits: (u32, u32)) -> Result<String, String> {
    let props = Props::read(content);
    let mut set_by = set_by_of(&props);
    let mut limits = review_limits(&props);
    let mut rules = stages(&props);
    let mut text = content.to_owned();
    let mark = |key: &str, set: bool, set_by: &mut Vec<(String, SetBy)>| {
        set_by.retain(|(k, _)| k != key);
        if set && by != SetBy::Default {
            set_by.push((key.to_owned(), by));
        }
    };
    let (mut limits_changed, mut stages_changed) = (false, false);
    for change in changes {
        match change {
            Change::NewPerDay(v) | Change::ReviewsPerDay(v) => {
                let default = if matches!(change, Change::NewPerDay(_)) { default_limits.0 } else { default_limits.1 };
                text = set(&text, &[(change.key(), PropertyValue::Number(f64::from(v.unwrap_or(default))))])?;
                mark(change.key(), v.is_some(), &mut set_by);
            }
            Change::ReviewLimit { review, new_per_day, reviews_per_day } => {
                limits.retain(|l| !l.review.eq_ignore_ascii_case(review));
                if new_per_day.is_some() || reviews_per_day.is_some() {
                    limits.push(ReviewLimit { review: review.clone(), new_per_day: *new_per_day, reviews_per_day: *reviews_per_day });
                }
                limits_changed = true;
            }
            Change::AutoplayAudio(v) => {
                text = set(&text, &[(change.key(), PropertyValue::Bool(v.unwrap_or(DEFAULT_AUTOPLAY)))])?;
                mark(change.key(), v.is_some(), &mut set_by);
            }
            Change::Stage { review, rule } => {
                rules.retain(|r| !r.review.eq_ignore_ascii_case(review));
                if let Some((after, stability)) = rule {
                    rules.push(StageRule { review: review.clone(), after: after.clone(), stability: *stability });
                }
                stages_changed = true;
            }
        }
    }
    if limits_changed {
        let items: Vec<Vec<(&str, String)>> = limits
            .iter()
            .map(|l| {
                vec![
                    ("review", l.review.clone()),
                    ("new", l.new_per_day.map(|n| n.to_string()).unwrap_or_default()),
                    ("reviews", l.reviews_per_day.map(|n| n.to_string()).unwrap_or_default()),
                ]
            })
            .collect();
        text = set_raw(&text, "review_limits", &object_list(&items))?;
        mark("review_limits", !limits.is_empty(), &mut set_by);
    }
    if stages_changed {
        let items: Vec<Vec<(&str, String)>> = rules
            .iter()
            .map(|r| vec![("review", r.review.clone()), ("after", r.after.text()), ("stability", r.stability.to_string())])
            .collect();
        text = set_raw(&text, "stages", &object_list(&items))?;
        mark("stages", !rules.is_empty(), &mut set_by);
    }
    let map = set_by.iter().map(|(k, b)| format!("{k}: {}", b.id())).collect::<Vec<_>>().join(", ");
    if !set_by.is_empty() || props.objects("set_by").iter().any(|o| !o.is_empty()) || content.contains("\nset_by:") {
        text = set_raw(&text, "set_by", &format!(" {{ {map} }}").replace("{  }", "{}"))?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_with_who_set_them() {
        assert_eq!(Settings::parse(""), Settings::default());
        let s = Settings::parse("---\ntype: learn-settings\nnew_per_day: 40\nreviews_per_day: 300\nset_by: { new_per_day: tutor }\n---\n");
        assert_eq!(s.new_per_day, Setting { value: 40, set_by: SetBy::Tutor });
        assert_eq!(s.reviews_per_day, Setting { value: 300, set_by: SetBy::Default });
        // A number written by hand, not the default, is the learner's.
        let s = Settings::parse("---\nnew_per_day: 12\n---\n");
        assert_eq!(s.new_per_day.set_by, SetBy::You);
    }

    #[test]
    fn changes_are_written_with_their_provenance() {
        let text = apply(&new_note(), &[Change::NewPerDay(Some(45))], SetBy::Tutor, (DEFAULT_NEW, DEFAULT_REVIEWS)).unwrap();
        let s = Settings::parse(&text);
        assert_eq!(s.new_per_day, Setting { value: 45, set_by: SetBy::Tutor });
        assert!(text.contains("set_by: { new_per_day: tutor }"), "{text}");
        let text = apply(&text, &[Change::ReviewsPerDay(Some(500))], SetBy::You, (DEFAULT_NEW, DEFAULT_REVIEWS)).unwrap();
        let s = Settings::parse(&text);
        assert_eq!((s.new_per_day.set_by, s.reviews_per_day), (SetBy::Tutor, Setting { value: 500, set_by: SetBy::You }));
        // Back to the default.
        let text = apply(&text, &[Change::NewPerDay(None)], SetBy::You, (DEFAULT_NEW, DEFAULT_REVIEWS)).unwrap();
        assert_eq!(Settings::parse(&text).new_per_day, Setting { value: DEFAULT_NEW, set_by: SetBy::Default });
        assert!(text.contains("set_by: { reviews_per_day: you }"), "{text}");
    }

    #[test]
    fn autoplay_is_a_setting_with_who_set_it() {
        assert_eq!(Settings::parse(&new_note()).autoplay_audio, Setting { value: true, set_by: SetBy::Default });
        let text = apply(&new_note(), &[Change::AutoplayAudio(Some(false))], SetBy::You, (DEFAULT_NEW, DEFAULT_REVIEWS)).unwrap();
        assert!(text.contains("autoplay_audio: false") && text.contains("set_by: { autoplay_audio: you }"), "{text}");
        assert_eq!(Settings::parse(&text).autoplay_audio, Setting { value: false, set_by: SetBy::You });
        // Written by hand, off, it is the learner's.
        assert_eq!(Settings::parse("---\nautoplay_audio: no\n---\n").autoplay_audio, Setting { value: false, set_by: SetBy::You });
        let text = apply(&text, &[Change::AutoplayAudio(None)], SetBy::You, (DEFAULT_NEW, DEFAULT_REVIEWS)).unwrap();
        assert_eq!(Settings::parse(&text).autoplay_audio, Setting { value: true, set_by: SetBy::Default });
        assert_eq!(Change::AutoplayAudio(Some(false)).describe(), "autoplay_audio off");
    }

    #[test]
    fn review_limits_and_stages_round_trip() {
        let changes = [
            Change::ReviewLimit { review: "stroke".into(), new_per_day: Some(5), reviews_per_day: None },
            Change::Stage { review: "stroke".into(), rule: Some((After::Place("[[Tobira 1.pdf#page=80]]".into()), 3.)) },
            Change::Stage { review: "production".into(), rule: Some((After::Review("recognition".into()), 5.)) },
        ];
        let text = apply("---\ntype: memory-deck\n---\n", &changes, SetBy::Tutor, (10, 100)).unwrap();
        let props = Props::read(&text);
        assert_eq!(review_limits(&props), vec![ReviewLimit { review: "stroke".into(), new_per_day: Some(5), reviews_per_day: None }]);
        let rules = stages(&props);
        assert_eq!(rules[0], StageRule { review: "stroke".into(), after: After::Place("[[Tobira 1.pdf#page=80]]".into()), stability: 3. });
        assert_eq!(rules[1].after, After::Review("recognition".into()));
        assert_eq!(rules[1].stability, 5.);
        assert_eq!(who(&set_by_of(&props), "stages"), SetBy::Tutor);
        let text = apply(
            &text,
            &[Change::Stage { review: "stroke".into(), rule: None }, Change::Stage { review: "production".into(), rule: None }],
            SetBy::You,
            (10, 100),
        )
        .unwrap();
        assert!(stages(&Props::read(&text)).is_empty());
        assert_eq!(who(&set_by_of(&Props::read(&text)), "stages"), SetBy::Default);
        assert_eq!(
            Change::ReviewLimit { review: "stroke".into(), new_per_day: Some(5), reviews_per_day: None }.describe(),
            "stroke: 5 new a day"
        );
    }
}
