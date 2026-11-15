//! `src/creation/model.ts`: periodic-note rules, their dates and paths.

use super::moment;
use chrono::{Datelike, NaiveDate};

/// `PeriodKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PeriodKind {
    Daily,
    Weekly,
    Monthly,
    Quarterly,
    Yearly,
}

impl PeriodKind {
    /// `periodKinds`.
    pub const ALL: [PeriodKind; 5] =
        [PeriodKind::Daily, PeriodKind::Weekly, PeriodKind::Monthly, PeriodKind::Quarterly, PeriodKind::Yearly];

    pub fn id(self) -> &'static str {
        match self {
            PeriodKind::Daily => "daily",
            PeriodKind::Weekly => "weekly",
            PeriodKind::Monthly => "monthly",
            PeriodKind::Quarterly => "quarterly",
            PeriodKind::Yearly => "yearly",
        }
    }

    /// `isPeriod`.
    pub fn from_id(id: &str) -> Option<PeriodKind> {
        PeriodKind::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// "Daily", as the creation dialog labels its note types.
    pub fn label(self) -> &'static str {
        match self {
            PeriodKind::Daily => "Daily",
            PeriodKind::Weekly => "Weekly",
            PeriodKind::Monthly => "Monthly",
            PeriodKind::Quarterly => "Quarterly",
            PeriodKind::Yearly => "Yearly",
        }
    }
}

/// `PeriodSettings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeriodSettings {
    pub enabled: bool,
    pub folder: String,
    pub format: String,
    pub template: String,
}

/// `Periods`: a rule per kind, in [`PeriodKind::ALL`]'s order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Periods(pub [PeriodSettings; 5]);

impl Periods {
    pub fn get(&self, kind: PeriodKind) -> &PeriodSettings {
        &self.0[kind as usize]
    }

    pub fn get_mut(&mut self, kind: PeriodKind) -> &mut PeriodSettings {
        &mut self.0[kind as usize]
    }

    pub fn daily(&self) -> &PeriodSettings {
        self.get(PeriodKind::Daily)
    }
}

impl Default for Periods {
    /// `defaultPeriods`.
    fn default() -> Self {
        let rule = |enabled, folder: &str, format: &str| PeriodSettings {
            enabled,
            folder: folder.into(),
            format: format.into(),
            template: String::new(),
        };
        Periods([
            rule(true, "Journal", "YYYY-MM-DD"),
            rule(false, "Journal/Weekly", "gggg-[W]ww"),
            rule(false, "Journal/Monthly", "YYYY-MM"),
            rule(false, "Journal/Quarterly", "YYYY-[Q]Q"),
            rule(false, "Journal/Yearly", "YYYY"),
        ])
    }
}

/// `periodDate(kind, day)`: the start of the period holding `day`.
pub fn period_date(kind: PeriodKind, day: NaiveDate) -> NaiveDate {
    match kind {
        PeriodKind::Daily => day,
        PeriodKind::Weekly => moment::start_of_week(day),
        PeriodKind::Monthly => day.with_day(1).unwrap_or(day),
        PeriodKind::Quarterly => NaiveDate::from_ymd_opt(day.year(), (day.month0() / 3) * 3 + 1, 1).unwrap_or(day),
        PeriodKind::Yearly => NaiveDate::from_ymd_opt(day.year(), 1, 1).unwrap_or(day),
    }
}

/// `datedPath(rule, date)`: the folder and the formatted date, `.md`.
pub fn dated_path(rule: &PeriodSettings, date: NaiveDate) -> String {
    let name = moment::format_date(date, &rule.format);
    let mut parts: Vec<&str> = Vec::new();
    if !rule.folder.is_empty() {
        parts.push(&rule.folder);
    }
    if !name.is_empty() {
        parts.push(&name);
    }
    format!("{}.md", parts.join("/"))
}

/// `dateFromNote(path, rule)`: the `YYYY-MM-DD` day a periodic note is
/// for, when its path is the rule's folder and an exact formatted date.
pub fn date_from_note(path: &str, rule: &PeriodSettings) -> Option<String> {
    let prefix = if rule.folder.is_empty() { String::new() } else { format!("{}/", rule.folder) };
    let value = path.strip_prefix(&prefix)?.strip_suffix(".md")?;
    let date = moment::parse_strict(value, &rule.format)?;
    (moment::format_date(date, &rule.format) == value).then(|| moment::format_date(date, "YYYY-MM-DD"))
}

/// `parseDay`: a `YYYY-MM-DD` day.
pub fn parse_day(value: &str) -> Option<NaiveDate> {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_and_paths() {
        let rules = Periods::default();
        let day = NaiveDate::from_ymd_opt(2026, 9, 23).unwrap();
        let path = |kind| dated_path(rules.get(kind), period_date(kind, day));
        assert_eq!(path(PeriodKind::Daily), "Journal/2026-09-23.md");
        assert_eq!(path(PeriodKind::Weekly), "Journal/Weekly/2026-W39.md");
        assert_eq!(path(PeriodKind::Monthly), "Journal/Monthly/2026-09.md");
        assert_eq!(path(PeriodKind::Quarterly), "Journal/Quarterly/2026-Q3.md");
        assert_eq!(path(PeriodKind::Yearly), "Journal/Yearly/2026.md");
        assert_eq!(period_date(PeriodKind::Weekly, day), NaiveDate::from_ymd_opt(2026, 9, 20).unwrap());
        assert_eq!(date_from_note("Journal/Weekly/2026-W39.md", rules.get(PeriodKind::Weekly)).as_deref(), Some("2026-09-20"));
        let root = PeriodSettings { enabled: true, folder: String::new(), format: "YYYY-MM-DD".into(), template: String::new() };
        assert_eq!(dated_path(&root, day), "2026-09-23.md");
        assert_eq!(date_from_note("2026-09-23.md", &root).as_deref(), Some("2026-09-23"));
        assert_eq!(parse_day("2026-02-14"), NaiveDate::from_ymd_opt(2026, 2, 14));
        assert_eq!(parse_day("2026-2-14"), None);
        assert_eq!(parse_day("soon"), None);
    }
}
