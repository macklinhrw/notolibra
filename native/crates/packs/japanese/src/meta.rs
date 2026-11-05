//! The pack's own description: its sources (version, SHA-256, licence),
//! counts and the pitch merge's statistics and audit.

use serde::{Deserialize, Serialize};

use crate::pitch::{Audit, ImportStats};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub format: u32,
    /// The day it was built (YYYY-MM-DD, UTC).
    pub built: String,
    pub builder: String,
    pub sources: Vec<SourceInfo>,
    pub counts: Counts,
    pub pitch: PitchReport,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub name: String,
    /// The file (or folder) read.
    pub file: String,
    pub version: Option<String>,
    /// The source's own date, when it has one (JMdict's `dictDate`).
    pub date: Option<String>,
    /// SHA-256 of the file; for a folder of SVGs, of its "name\tsha256\n" lines.
    pub sha256: String,
    pub url: String,
    pub license: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub entries: u32,
    pub keys: u32,
    pub entries_with_pitch: u32,
    pub entries_with_frequency: u32,
    pub sense_examples: u32,
    pub pool_examples: u32,
    pub characters: u32,
    pub characters_with_strokes: u32,
    pub kanjidic_characters: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitchReport {
    pub unidic: ImportStats,
    pub kanjium: ImportStats,
    pub audit: Audit,
}
