//! Finding other browsers' profiles on this machine.
//!
//! - **Firefox family** (Zen, Firefox, LibreWolf, Floorp, Waterfox): the
//!   browser's folder holds `profiles.ini`, whose `[ProfileN]` sections name
//!   each profile's folder (`Path`, relative to the ini when `IsRelative=1`)
//!   and whose `[Install…]` sections name each installation's default
//!   profile (`Default`, the profile it opens). Older versions mark the
//!   default with `Default=1` on the profile instead. Firefox 138's
//!   selectable profiles keep the others in `Profile Groups/<StoreID>.sqlite`;
//!   those aren't listed yet (their profiles.ini section, the group's
//!   default, is).
//! - **Chromium family** (Chrome, Arc, Brave, Helium, Edge): the user-data
//!   folder's `Local State` (JSON) lists profiles in `profile.info_cache`,
//!   keyed by folder (`Default`, `Profile 1`), with their names.
//!
//! Discovery reads only these index files, never a profile's contents.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    /// Gecko browsers: places.sqlite, sessionstore, cookies.sqlite, logins.json.
    Firefox,
    /// Chromium browsers: History, Bookmarks, Cookies, Login Data.
    Chromium,
}

/// A browser this machine might have.
#[derive(Debug, PartialEq, Eq)]
pub struct Browser {
    /// Stable id: "zen", "firefox", "chrome".
    pub id: &'static str,
    pub name: &'static str,
    pub family: Family,
    /// Its data folder relative to the platform's application-data folder:
    /// `~/Library/Application Support` on macOS, `%APPDATA%` (Firefox
    /// family) or `%LOCALAPPDATA%` (Chromium) on Windows. On Linux, relative
    /// to the home folder (`linux`).
    pub mac: &'static str,
    pub windows: &'static str,
    pub linux: &'static str,
}

/// Every browser discovery looks for, Firefox family first.
pub const BROWSERS: &[Browser] = &[
    Browser { id: "zen", name: "Zen", family: Family::Firefox, mac: "zen", windows: "zen", linux: ".zen" },
    Browser {
        id: "firefox",
        name: "Firefox",
        family: Family::Firefox,
        mac: "Firefox",
        windows: "Mozilla/Firefox",
        linux: ".mozilla/firefox",
    },
    Browser { id: "librewolf", name: "LibreWolf", family: Family::Firefox, mac: "librewolf", windows: "librewolf", linux: ".librewolf" },
    Browser { id: "floorp", name: "Floorp", family: Family::Firefox, mac: "Floorp", windows: "Floorp", linux: ".floorp" },
    Browser { id: "waterfox", name: "Waterfox", family: Family::Firefox, mac: "Waterfox", windows: "Waterfox", linux: ".waterfox" },
    Browser {
        id: "chrome",
        name: "Google Chrome",
        family: Family::Chromium,
        mac: "Google/Chrome",
        windows: "Google/Chrome/User Data",
        linux: ".config/google-chrome",
    },
    Browser {
        id: "arc",
        name: "Arc",
        family: Family::Chromium,
        mac: "Arc/User Data",
        windows: "Packages/TheBrowserCompany.Arc_ttt1ap7aakyb4/LocalCache/Local/Arc/User Data",
        linux: "",
    },
    Browser {
        id: "brave",
        name: "Brave",
        family: Family::Chromium,
        mac: "BraveSoftware/Brave-Browser",
        windows: "BraveSoftware/Brave-Browser/User Data",
        linux: ".config/BraveSoftware/Brave-Browser",
    },
    Browser {
        id: "helium",
        name: "Helium",
        family: Family::Chromium,
        mac: "net.imput.helium",
        windows: "imput/Helium/User Data",
        linux: ".config/net.imput.helium",
    },
    Browser {
        id: "edge",
        name: "Microsoft Edge",
        family: Family::Chromium,
        mac: "Microsoft Edge",
        windows: "Microsoft/Edge/User Data",
        linux: ".config/microsoft-edge",
    },
];

pub fn browser(id: &str) -> Option<&'static Browser> {
    BROWSERS.iter().find(|b| b.id == id)
}

/// One profile of another browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceProfile {
    pub browser: &'static Browser,
    /// The profile's own name ("Default (release)", "Work").
    pub name: String,
    /// The profile's folder.
    pub path: PathBuf,
    /// The one the browser opens by default.
    pub default: bool,
}

impl SourceProfile {
    /// `"<browser id>:<profile folder name>"`: the same for this profile on
    /// every run and machine (Firefox profile folders carry a random salt).
    pub fn key(&self) -> String {
        let folder = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("{}:{folder}", self.browser.id)
    }

    /// "Zen — Default (release)".
    pub fn label(&self) -> String {
        format!("{} — {}", self.browser.name, self.name)
    }
}

/// The platform's application-data folder for a browser.
fn data_dir(browser: &Browser, home: &Path) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(home.join("Library/Application Support").join(browser.mac))
    } else if cfg!(windows) {
        let var = if browser.family == Family::Firefox { "APPDATA" } else { "LOCALAPPDATA" };
        std::env::var_os(var).map(|base| PathBuf::from(base).join(browser.windows))
    } else if browser.linux.is_empty() {
        None
    } else {
        Some(home.join(browser.linux))
    }
}

/// Every profile of every known browser under `home`, default profiles
/// first within each browser. Missing or unreadable index files are skipped.
pub fn discover(home: &Path) -> Vec<SourceProfile> {
    let mut found = Vec::new();
    for browser in BROWSERS {
        let Some(dir) = data_dir(browser, home) else { continue };
        let mut profiles = match browser.family {
            Family::Firefox => firefox_profiles(browser, &dir),
            Family::Chromium => chromium_profiles(browser, &dir),
        };
        profiles.sort_by_key(|p| !p.default);
        found.extend(profiles);
    }
    found
}

/// A parsed INI file: sections in order, each with its keys in order.
pub fn parse_ini(text: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push((name.trim().to_owned(), Vec::new()));
        } else if let Some((key, value)) = line.split_once('=')
            && let Some((_, keys)) = sections.last_mut()
        {
            keys.push((key.trim().to_owned(), value.trim().to_owned()));
        }
    }
    sections
}

/// The profiles `profiles.ini` in `dir` lists (and `installs.ini`'s
/// defaults, for versions that keep them only there).
pub fn firefox_profiles(browser: &'static Browser, dir: &Path) -> Vec<SourceProfile> {
    let Ok(text) = std::fs::read_to_string(dir.join("profiles.ini")) else { return Vec::new() };
    let sections = parse_ini(&text);
    let get = |keys: &[(String, String)], name: &str| keys.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    // Each installation's default profile (its `Path` value).
    let mut install_defaults: Vec<String> =
        sections.iter().filter(|(name, _)| name.starts_with("Install")).filter_map(|(_, keys)| get(keys, "Default")).collect();
    if let Ok(installs) = std::fs::read_to_string(dir.join("installs.ini")) {
        install_defaults.extend(parse_ini(&installs).iter().filter_map(|(_, keys)| get(keys, "Default")));
    }
    let mut profiles = Vec::new();
    for (name, keys) in &sections {
        if !name.starts_with("Profile") {
            continue;
        }
        let Some(path_value) = get(keys, "Path") else { continue };
        let relative = get(keys, "IsRelative").is_none_or(|v| v != "0");
        let path = if relative { dir.join(&path_value) } else { PathBuf::from(&path_value) };
        if !path.is_dir() {
            continue;
        }
        let default =
            if install_defaults.is_empty() { get(keys, "Default").as_deref() == Some("1") } else { install_defaults.contains(&path_value) };
        let name = get(keys, "Name").unwrap_or_else(|| path_value.rsplit('/').next().unwrap_or(&path_value).to_owned());
        profiles.push(SourceProfile { browser, name, path, default });
    }
    profiles
}

/// The profiles a Chromium browser's `Local State` lists.
pub fn chromium_profiles(browser: &'static Browser, dir: &Path) -> Vec<SourceProfile> {
    let Ok(text) = std::fs::read_to_string(dir.join("Local State")) else { return Vec::new() };
    let Ok(state) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let last_used = state.pointer("/profile/last_used").and_then(|v| v.as_str()).unwrap_or("Default").to_owned();
    let Some(cache) = state.pointer("/profile/info_cache").and_then(|v| v.as_object()) else { return Vec::new() };
    cache
        .iter()
        .filter(|(folder, _)| dir.join(folder).is_dir())
        .map(|(folder, info)| SourceProfile {
            browser,
            name: info.get("name").and_then(|v| v.as_str()).unwrap_or(folder).to_owned(),
            path: dir.join(folder),
            default: *folder == last_used,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_profiles_ini_with_install_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Profiles/aaaa.Default (release)")).unwrap();
        std::fs::create_dir_all(dir.path().join("Profiles/bbbb.Work")).unwrap();
        let absolute = dir.path().join("elsewhere");
        std::fs::create_dir_all(&absolute).unwrap();
        std::fs::write(
            dir.path().join("profiles.ini"),
            format!(
                "[InstallABCDEF0123456789]\nDefault=Profiles/aaaa.Default (release)\nLocked=1\n\n[Profile1]\nName=Work\nIsRelative=1\nPath=Profiles/bbbb.Work\nDefault=1\n\n[Profile0]\nName=Default (release)\nIsRelative=1\nPath=Profiles/aaaa.Default (release)\n\n[Profile2]\nName=Old\nIsRelative=0\nPath={}\n\n[Profile3]\nName=Gone\nIsRelative=1\nPath=Profiles/missing\n\n[General]\nStartWithLastProfile=1\nVersion=2\n",
                absolute.display()
            ),
        )
        .unwrap();
        let mut profiles = firefox_profiles(browser("zen").unwrap(), dir.path());
        profiles.sort_by_key(|p| !p.default);
        let names: Vec<(&str, bool)> = profiles.iter().map(|p| (p.name.as_str(), p.default)).collect();
        // The install's default wins over the legacy `Default=1`.
        assert_eq!(names, [("Default (release)", true), ("Work", false), ("Old", false)]);
        assert_eq!(profiles[0].key(), "zen:aaaa.Default (release)");
        assert_eq!(profiles[2].path, absolute);
    }

    #[test]
    fn legacy_default_flag_without_installs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("x.default")).unwrap();
        std::fs::write(dir.path().join("profiles.ini"), "[Profile0]\nName=default\nIsRelative=1\nPath=x.default\nDefault=1\n").unwrap();
        let profiles = firefox_profiles(browser("firefox").unwrap(), dir.path());
        assert!(profiles[0].default);
    }

    #[test]
    fn reads_chromium_local_state() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["Default", "Profile 1"] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        std::fs::write(
            dir.path().join("Local State"),
            r#"{"profile":{"last_used":"Profile 1","info_cache":{"Default":{"name":"Person 1"},"Profile 1":{"name":"Work"},"Profile 9":{"name":"Deleted"}}}}"#,
        )
        .unwrap();
        let mut profiles = chromium_profiles(browser("chrome").unwrap(), dir.path());
        profiles.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<(&str, bool)> = profiles.iter().map(|p| (p.name.as_str(), p.default)).collect();
        assert_eq!(names, [("Person 1", false), ("Work", true)]);
    }

    #[test]
    fn discovers_under_a_home_folder() {
        let home = tempfile::tempdir().unwrap();
        let zen = if cfg!(target_os = "macos") { home.path().join("Library/Application Support/zen") } else { home.path().join(".zen") };
        std::fs::create_dir_all(zen.join("Profiles/p.Default")).unwrap();
        std::fs::write(zen.join("profiles.ini"), "[Profile0]\nName=Default\nIsRelative=1\nPath=Profiles/p.Default\nDefault=1\n").unwrap();
        if cfg!(windows) {
            return;
        }
        let found = discover(home.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].browser.id, "zen");
    }
}
