//! The Organize applets' settings keys (Tasks, Pomodoro, Notifications), as
//! `electron/settings-schema.ts` validates them: the Pomodoro timer
//! profiles (a list of maps, read and written here), the all-day time and
//! the sync server's address. A child module of `settings`, so it reads the
//! frontmatter's nodes as the other keys do.

use super::{DEFAULT_BODY, Kind, Node, Value, document_parts, read_settings, scalar, yaml_string};

/// A named set of Pomodoro lengths, in minutes (`PomodoroProfile`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PomodoroProfile {
    pub id: String,
    pub name: String,
    pub focus: u32,
    pub short: u32,
    pub long: u32,
}

/// `defaultPomodoroProfiles`.
pub fn default_profiles() -> Vec<PomodoroProfile> {
    vec![
        PomodoroProfile { id: "classic".into(), name: "Classic".into(), focus: 25, short: 5, long: 15 },
        PomodoroProfile { id: "deep-work".into(), name: "Deep work".into(), focus: 50, short: 10, long: 15 },
    ]
}

/// `pomodoroLimits`.
pub const LIMITS: [(&str, u32, u32); 3] = [("focus", 1, 180), ("short", 1, 60), ("long", 1, 90)];
pub const MAX_PROFILES: usize = 20;
pub const NAME_LIMIT: usize = 40;

fn field<'a>(items: &'a [crate::yaml::Pair], key: &str) -> Option<&'a Node> {
    items.iter().find(|pair| matches!(scalar(Some(&pair.key)), Some(Value::Str(name)) if name == key)).and_then(|pair| pair.value.as_ref())
}

/// The schema's checks on a list of profiles.
pub fn validate(profiles: &[PomodoroProfile]) -> Result<(), String> {
    if profiles.is_empty() || profiles.len() > MAX_PROFILES {
        return Err(format!("Keep between 1 and {MAX_PROFILES} Pomodoro profiles."));
    }
    let mut ids = std::collections::HashSet::new();
    if !profiles.iter().all(|p| ids.insert(p.id.as_str())) {
        return Err("Pomodoro profile ids must be unique.".into());
    }
    for profile in profiles {
        if profile.id.is_empty()
            || profile.id.len() > 40
            || !profile.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!(
                "Pomodoro profile id {} must be lowercase letters, digits and hyphens.",
                crate::frontmatter::json_string(&profile.id)
            ));
        }
        if profile.name.trim().is_empty() || profile.name.chars().count() > NAME_LIMIT {
            return Err(format!("Each Pomodoro profile needs a name of up to {NAME_LIMIT} characters."));
        }
        for (key, min, max) in LIMITS {
            let minutes = match key {
                "focus" => profile.focus,
                "short" => profile.short,
                _ => profile.long,
            };
            if minutes < min || minutes > max {
                return Err(format!("Pomodoro {key} lengths must be whole minutes from {min} to {max}."));
            }
        }
    }
    Ok(())
}

/// `pomodoroProfiles`: a list of `{ id, name, focus, short, long }`.
pub(super) fn profiles(node: Option<&Node>) -> Result<Vec<PomodoroProfile>, String> {
    let message = || "pomodoroProfiles must be a list of profiles, each with an id, a name and focus, short and long minutes.".to_owned();
    let Some(Node { kind: Kind::Seq { items }, .. }) = node else { return Err(message()) };
    let mut out = Vec::new();
    for item in items {
        let Kind::Map { items: fields, .. } = &item.kind else { return Err(message()) };
        let text = |key: &str| match scalar(field(fields, key)) {
            Some(Value::Str(value)) => Ok(value.clone()),
            _ => Err(message()),
        };
        let minutes = |key: &str| match scalar(field(fields, key)) {
            Some(Value::Num(value)) if value.fract() == 0. && *value >= 0. => Ok(*value as u32),
            Some(Value::Num(_)) => Err(format!("Pomodoro {key} lengths must be whole minutes.")),
            _ => Err(message()),
        };
        out.push(PomodoroProfile {
            id: text("id")?,
            name: text("name")?,
            focus: minutes("focus")?,
            short: minutes("short")?,
            long: minutes("long")?,
        });
    }
    validate(&out)?;
    Ok(out)
}

/// `allDayReminderTime`: `HH:MM`.
pub(super) fn all_day_time(node: Option<&Node>) -> Result<String, String> {
    let message = || "allDayReminderTime must be a time such as 09:00.".to_owned();
    let Some(Value::Str(value)) = scalar(node) else { return Err(message()) };
    let bytes = value.as_bytes();
    let valid = bytes.len() == 5
        && bytes[2] == b':'
        && value[..2].parse::<u32>().is_ok_and(|h| h < 24)
        && value[3..].parse::<u32>().is_ok_and(|m| m < 60)
        && value.bytes().enumerate().all(|(i, b)| i == 2 || b.is_ascii_digit());
    if valid { Ok(value.clone()) } else { Err(message()) }
}

/// `tasksSyncUrl`: empty, or a web address using https (http only on localhost).
pub fn check_sync_url(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(());
    }
    let Some((scheme, rest)) = value.split_once("://") else { return Err("tasksSyncUrl must be a web address.".into()) };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let name = if host.starts_with('[') {
        host.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
    } else {
        host.split(':').next().unwrap_or_default().to_owned()
    };
    if name.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return Err("tasksSyncUrl must be a web address.".into());
    }
    let local = matches!(name.as_str(), "localhost" | "127.0.0.1" | "[::1]");
    if scheme.eq_ignore_ascii_case("https") || (scheme.eq_ignore_ascii_case("http") && local) {
        Ok(())
    } else {
        Err("tasksSyncUrl must use https.".into())
    }
}

pub(super) fn sync_url(node: Option<&Node>) -> Result<String, String> {
    let Some(Value::Str(value)) = scalar(node) else { return Err("tasksSyncUrl must be text.".into()) };
    check_sync_url(value)?;
    Ok(value.clone())
}

/// The settings text with `pomodoroProfiles` set, written as a block list of
/// block maps: the existing block replaced, or added at the end of the
/// frontmatter.
pub fn set_pomodoro_profiles(text: &str, profiles: &[PomodoroProfile]) -> Result<String, String> {
    validate(profiles)?;
    let mut block = String::from("pomodoroProfiles:\n");
    for profile in profiles {
        block.push_str(&format!(
            "  - id: {}\n    name: {}\n    focus: {}\n    short: {}\n    long: {}\n",
            yaml_string(&profile.id),
            yaml_string(&profile.name),
            profile.focus,
            profile.short,
            profile.long
        ));
    }
    read_settings(text)?;
    let parts = document_parts(text)?;
    let out = match parts {
        None => format!("---\n{block}---\n{}", if text.is_empty() { DEFAULT_BODY } else { text }),
        Some(parts) => {
            let yaml = &text[parts.yaml.clone()];
            let eol = if text[..parts.yaml.start].ends_with("\r\n") { "\r\n" } else { "\n" };
            let block = block.replace('\n', eol);
            let lines: Vec<&str> = yaml.split_inclusive('\n').collect();
            let yaml = match lines.iter().position(|line| line.starts_with("pomodoroProfiles:")) {
                Some(start) => {
                    let mut end = start + 1;
                    while end < lines.len() && (lines[end].starts_with([' ', '\t', '-']) || lines[end].trim().is_empty()) {
                        end += 1;
                    }
                    let block = if end == lines.len() { block.trim_end_matches(['\n', '\r']) } else { block.as_str() };
                    format!("{}{block}{}", lines[..start].concat(), lines[end..].concat())
                }
                None if yaml.is_empty() => block.trim_end_matches(['\n', '\r']).to_owned(),
                None => format!("{yaml}{eol}{}", block.trim_end_matches(['\n', '\r'])),
            };
            let body = &text[parts.body..];
            format!(
                "{}{yaml}{}{}",
                &text[..parts.yaml.start],
                &text[parts.yaml.end..parts.body],
                if body.is_empty() { DEFAULT_BODY } else { body }
            )
        }
    };
    let read = read_settings(&out)?;
    if read.pomodoro_profiles != profiles {
        return Err("The Pomodoro profiles couldn’t be written. Edit .second-brain/settings.md by hand.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    // tests/pomodoro.test.ts › pomodoro settings (defaults and validation)
    #[test]
    fn reads_and_writes_the_organize_keys() {
        let defaults = Settings::default();
        assert_eq!(
            (
                defaults.pomodoro_profile.as_str(),
                defaults.pomodoro_long_break_every,
                defaults.pomodoro_pause_between,
                defaults.pomodoro_log,
                defaults.pomodoro_widget,
                defaults.pomodoro_folder.as_str()
            ),
            ("classic", 4., false, true, true, "Pomodoro")
        );
        assert_eq!(defaults.pomodoro_profiles, default_profiles());
        assert!(
            defaults.system_notifications
                && defaults.task_notifications
                && defaults.notification_sound
                && defaults.tasks_log
                && !defaults.tasks_sync
        );
        assert_eq!(
            (defaults.notification_volume, defaults.all_day_reminder_time.as_str(), defaults.tasks_folder.as_str()),
            (60., "09:00", "Tasks")
        );
        let text = "---\ntasksFolder: Areas/Tasks\npomodoroProfile: reading\npomodoroProfiles:\n  - id: reading\n    name: Reading\n    focus: 40\n    short: 8\n    long: 20\npomodoroLongBreakEvery: 3\npomodoroPauseBetween: true\nnotificationVolume: 35\nallDayReminderTime: \"08:30\"\ntasksSync: true\ntasksSyncUrl: https://life.example\n---\n";
        let read = read_settings(text).unwrap();
        assert_eq!(
            read.pomodoro_profiles,
            vec![PomodoroProfile { id: "reading".into(), name: "Reading".into(), focus: 40, short: 8, long: 20 }]
        );
        assert_eq!(
            (read.pomodoro_long_break_every, read.pomodoro_pause_between, read.notification_volume, read.all_day_reminder_time.as_str()),
            (3., true, 35., "08:30")
        );
        assert_eq!(
            (read.tasks_folder.as_str(), read.tasks_sync, read.tasks_sync_url.as_str(), read.pomodoro_profile.as_str()),
            ("Areas/Tasks", true, "https://life.example", "reading")
        );
        for (bad, needle) in [
            ("pomodoroProfiles: []", "between 1 and 20"),
            ("pomodoroProfiles:\n  - id: a\n    name: A\n    focus: 0\n    short: 5\n    long: 15", "focus lengths"),
            ("pomodoroProfiles:\n  - id: a\n    name: A\n    focus: 25\n    short: 2.5\n    long: 15", "whole minutes"),
            ("pomodoroProfiles:\n  - id: Bad id\n    name: A\n    focus: 25\n    short: 5\n    long: 15", "lowercase"),
            ("pomodoroProfiles:\n  - id: a\n    name: \" \"\n    focus: 25\n    short: 5\n    long: 15", "name of up to"),
            (
                "pomodoroProfiles:\n  - id: a\n    name: A\n    focus: 25\n    short: 5\n    long: 15\n  - id: a\n    name: B\n    focus: 25\n    short: 5\n    long: 15",
                "unique",
            ),
            ("pomodoroLongBreakEvery: 1", "pomodoroLongBreakEvery must be between 2 and 8"),
            ("pomodoroLog: yes", "pomodoroLog must be true or false"),
            ("notificationVolume: 33", "in steps of 5"),
            ("allDayReminderTime: 9am", "allDayReminderTime must be a time"),
            ("tasksSyncUrl: http://life.example", "tasksSyncUrl must use https"),
            ("tasksSyncUrl: not a url", "tasksSyncUrl must be a web address"),
        ] {
            let error = read_settings(&format!("---\n{bad}\n---\n")).unwrap_err();
            assert!(error.contains(needle), "{bad}: {error}");
        }
        assert!(read_settings("---\ntasksSyncUrl: http://localhost:8787\n---\n").is_ok());
        assert!(read_settings("---\ntasksSyncUrl: \"\"\n---\n").is_ok());
        // Writing profiles keeps the rest of the file.
        let profiles = vec![
            PomodoroProfile { id: "classic".into(), name: "Classic".into(), focus: 30, short: 5, long: 15 },
            PomodoroProfile { id: "profile-3".into(), name: "Profile 3".into(), focus: 25, short: 5, long: 15 },
        ];
        let out = set_pomodoro_profiles("---\ntheme: gruvbox\n---\nBody\n", &profiles).unwrap();
        assert_eq!(
            out,
            "---\ntheme: gruvbox\npomodoroProfiles:\n  - id: classic\n    name: Classic\n    focus: 30\n    short: 5\n    long: 15\n  - id: profile-3\n    name: Profile 3\n    focus: 25\n    short: 5\n    long: 15\n---\nBody\n"
        );
        let again = set_pomodoro_profiles(&out.replace("---\nBody", "fontSize: 18\n---\nBody"), &profiles[..1]).unwrap();
        assert!(again.contains("    long: 15\nfontSize: 18\n---\nBody\n"), "{again}");
        assert_eq!(read_settings(&again).unwrap().pomodoro_profiles, profiles[..1]);
        assert!(set_pomodoro_profiles("", &[]).is_err());
    }
}
