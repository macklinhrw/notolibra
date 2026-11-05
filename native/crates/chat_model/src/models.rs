//! Models and their traits (`electron/claude/models.ts`, the traits in
//! `src/chat/ChatPane.tsx` and `ModelControls.tsx`; after T3 Code's Claude
//! catalog and TraitsPicker, upstream 5cc99e1, MIT).
//!
//! Claude's list comes from the installed CLI (`initialize.models`), so new
//! models appear without an app update. What the CLI does not report follows
//! T3's catalog: which models offer a 1M context window and which is their
//! default, and each model's default effort.

use crate::types::*;
use serde_json::Value;

/// A model id without the 1M suffix.
fn base(id: &str) -> &str {
    let lower = id.to_ascii_lowercase();
    if lower.ends_with("[1m]") { &id[..id.len() - 4] } else { id }
}

/// `contextWindows`: 1M first where it is the default (Fable and Opus 5),
/// 200k first where 1M is opt-in (Sonnet 5, or a model listed with `[1m]`).
pub fn context_windows(id: &str, listed_1m: bool) -> Option<Vec<ContextWindow>> {
    if id.starts_with("claude-fable-5") || id.starts_with("claude-opus-5") {
        return Some(vec![ContextWindow::M1, ContextWindow::K200]);
    }
    if id.starts_with("claude-sonnet-5") || listed_1m {
        return Some(vec![ContextWindow::K200, ContextWindow::M1]);
    }
    None
}

fn default_effort(id: &str, efforts: &[String]) -> Option<String> {
    let preferred = if id == "claude-opus-5" || id.starts_with("claude-sonnet-5") { "high" } else { "medium" };
    if efforts.iter().any(|e| e == preferred) { Some(preferred.to_owned()) } else { efforts.first().cloned() }
}

/// `claudeModels`: one row per model; aliases (`opus`, `default`) fold into
/// the model they resolve to, and the `default` row marks the recommended one.
pub fn claude_models(list: &[Value]) -> Vec<ModelOption> {
    let text = |model: &Value, key: &str| model.get(key).and_then(Value::as_str).map(str::to_owned);
    let recommended = list.iter().find(|m| text(m, "value").as_deref() == Some("default")).and_then(|m| text(m, "resolvedModel"));
    let mut rows: Vec<ModelOption> = Vec::new();
    for model in list {
        let Some(value) = text(model, "value") else { continue };
        if value == "default" {
            continue;
        }
        let id = base(&text(model, "resolvedModel").unwrap_or_else(|| value.clone())).to_owned();
        if rows.iter().any(|row| row.id == id) {
            continue;
        }
        let efforts: Vec<String> = if model.get("supportsEffort") == Some(&Value::Bool(true)) {
            model.get("supportedEffortLevels").and_then(Value::as_array).map(|l| l.iter().filter_map(|e| e.as_str().map(str::to_owned)).collect()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let listed_1m = value.to_ascii_lowercase().ends_with("[1m]");
        rows.push(ModelOption {
            label: text(model, "displayName").unwrap_or_else(|| id.clone()),
            description: text(model, "description").unwrap_or_default(),
            default_effort: default_effort(&id, &efforts),
            is_default: recommended.as_deref().map(base) == Some(id.as_str()),
            fast_mode: model.get("supportsFastMode") == Some(&Value::Bool(true)),
            context_windows: context_windows(&id, listed_1m),
            // Models without effort levels (Haiku 4.5) get T3's thinking switch instead.
            thinking: efforts.is_empty(),
            efforts,
            id,
        });
    }
    if !rows.iter().any(|m| m.is_default)
        && let Some(first) = rows.first_mut()
    {
        first.is_default = true;
    }
    rows
}

/// The model a chat's settings name in `models`, else the provider's default.
pub fn chosen<'a>(settings: &ChatSettings, models: &'a [ModelOption]) -> Option<&'a ModelOption> {
    settings.model.as_ref().and_then(|id| models.iter().find(|m| &m.id == id)).or_else(|| models.iter().find(|m| m.is_default)).or_else(|| models.first())
}

/// `claudeApiModel`: the id Claude is called with, with `[1m]` when the 1M
/// window is chosen (or is the model's default). Without a catalog the
/// windows follow the id alone (the same rule).
pub fn claude_api_model(settings: &ChatSettings, models: &[ModelOption]) -> Option<String> {
    let model = settings.model.as_ref().and_then(|id| models.iter().find(|m| &m.id == id)).or_else(|| models.iter().find(|m| m.is_default));
    let id = model.map(|m| m.id.clone()).or_else(|| settings.model.clone())?;
    let windows = model.and_then(|m| m.context_windows.clone()).or_else(|| if model.is_none() { context_windows(base(&id), false) } else { None }).unwrap_or_default();
    let window = settings.context_window.filter(|w| windows.contains(w)).or_else(|| windows.first().copied());
    Some(if window == Some(ContextWindow::M1) { format!("{}[1m]", base(&id)) } else { id })
}

/// Claude Code's permission modes for ours (`permissionModes`).
pub fn claude_permission_mode(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::ApprovalRequired => "default",
        RuntimeMode::AutoAcceptEdits => "acceptEdits",
        RuntimeMode::Auto => "auto",
        RuntimeMode::FullAccess => "bypassPermissions",
    }
}

/// The oldest CLIs that take Auto. Claude Code's `--permission-mode auto`
/// stopped needing `--enable-auto-mode` in 2.1.111 (its changelog); Codex's
/// `approvalsReviewer: "auto_review"` was checked in codex-cli 0.164.0's
/// generated app-server schema (October 28, 2026), the oldest version
/// checked, so older ones aren't offered it.
pub const AUTO_SINCE: [(ProviderId, &str); 2] = [(ProviderId::Claude, "2.1.111"), (ProviderId::Codex, "0.164.0")];

fn version_numbers(version: &str) -> Option<Vec<u32>> {
    version.split_whitespace().next()?.split(['.', '-', '+']).take(3).map(|p| p.parse().ok()).collect()
}

/// Whether a CLI reported `version` or later; an unknown version doesn't.
pub fn version_at_least(version: Option<&str>, since: &str) -> bool {
    match (version.and_then(version_numbers), version_numbers(since)) {
        (Some(found), Some(since)) => found >= since,
        _ => false,
    }
}

/// Whether `provider`'s CLI at `version` takes Auto. An unknown version
/// (not probed yet) counts as yes: the provider is asked and reports.
pub fn auto_supported(provider: ProviderId, version: Option<&str>) -> bool {
    let Some(found) = version.and_then(version_numbers) else { return true };
    let since = AUTO_SINCE.iter().find(|(p, _)| *p == provider).and_then(|(_, v)| version_numbers(v)).unwrap_or_default();
    found >= since
}

/// The mode a session really runs in: Auto falls back to Edit vault (the
/// same freedom without the reviewer) where the CLI lacks it.
pub fn effective_mode(mode: RuntimeMode, provider: ProviderId, version: Option<&str>) -> RuntimeMode {
    if mode == RuntimeMode::Auto && !auto_supported(provider, version) { RuntimeMode::AutoAcceptEdits } else { mode }
}

/// `effortLabel`.
pub fn effort_label(effort: &str) -> String {
    match effort {
        "minimal" => "Minimal".into(),
        "low" => "Low".into(),
        "medium" => "Medium".into(),
        "high" => "High".into(),
        "xhigh" => "Extra high".into(),
        "max" => "Max".into(),
        other => {
            let mut chars = other.chars();
            chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraitKind {
    Effort,
    Thinking,
    ContextWindow,
    Fast,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TraitOption {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
}

/// One trait of the chosen model: a heading and its choices.
#[derive(Clone, Debug, PartialEq)]
pub struct Trait {
    pub kind: TraitKind,
    pub label: &'static str,
    pub value: String,
    pub options: Vec<TraitOption>,
    /// The option a new chat starts on (marked "Default" in the picker).
    pub default: Option<String>,
}

impl Trait {
    /// The settings change choosing `option` makes.
    pub fn patch(&self, option: &str) -> SettingsPatch {
        match self.kind {
            TraitKind::Effort => SettingsPatch { effort: Some(Some(option.to_owned())), ..Default::default() },
            TraitKind::Thinking => SettingsPatch { thinking: Some(Some(option == "on")), ..Default::default() },
            TraitKind::ContextWindow => SettingsPatch { context_window: Some(Some(if option == "1m" { ContextWindow::M1 } else { ContextWindow::K200 })), ..Default::default() },
            TraitKind::Fast => SettingsPatch { fast: Some(Some(option == "on")), ..Default::default() },
        }
    }

    pub fn value_label(&self) -> String {
        self.options.iter().find(|o| o.id == self.value).map(|o| o.label.clone()).unwrap_or_else(|| self.value.clone())
    }
}

fn option(id: &str, label: &str, description: Option<&str>) -> TraitOption {
    TraitOption { id: id.into(), label: label.into(), description: description.map(str::to_owned) }
}

/// The chosen model's traits: Codex has reasoning effort; Claude adds
/// thinking, the context window and fast mode.
pub fn traits(provider: ProviderId, settings: &ChatSettings, model: Option<&ModelOption>) -> Vec<Trait> {
    let mut out = Vec::new();
    let Some(model) = model else { return out };
    if !model.efforts.is_empty() {
        let default = model.default_effort.clone().filter(|e| model.efforts.contains(e)).unwrap_or_else(|| model.efforts[0].clone());
        let value = settings.effort.clone().filter(|e| model.efforts.contains(e)).unwrap_or_else(|| default.clone());
        out.push(Trait {
            kind: TraitKind::Effort,
            label: if provider == ProviderId::Claude { "Effort" } else { "Reasoning" },
            value,
            options: model.efforts.iter().map(|e| option(e, &effort_label(e), None)).collect(),
            default: Some(default),
        });
    }
    if model.thinking {
        out.push(Trait {
            kind: TraitKind::Thinking,
            label: "Thinking",
            value: if settings.thinking == Some(false) { "off" } else { "on" }.into(),
            options: vec![option("on", "On", Some("Think before answering")), option("off", "Off", Some("Answer straight away"))],
            default: Some("on".into()),
        });
    }
    if let Some(windows) = model.context_windows.as_ref().filter(|w| w.len() > 1) {
        let window = settings.context_window.filter(|w| windows.contains(w)).unwrap_or(windows[0]);
        let id = |w: ContextWindow| if w == ContextWindow::M1 { "1m" } else { "200k" };
        out.push(Trait {
            kind: TraitKind::ContextWindow,
            label: "Context window",
            value: id(window).into(),
            options: windows
                .iter()
                .map(|w| if *w == ContextWindow::M1 { option("1m", "1M", Some("Room for long conversations and big notes")) } else { option("200k", "200k", Some("The standard window")) })
                .collect(),
            default: Some(id(windows[0]).into()),
        });
    }
    if model.fast_mode {
        out.push(Trait {
            kind: TraitKind::Fast,
            label: "Fast mode",
            value: if settings.fast == Some(true) { "on" } else { "off" }.into(),
            options: vec![option("off", "Off", None), option("on", "On", Some("Faster replies, at a higher usage rate"))],
            default: Some("off".into()),
        });
    }
    out
}

/// The traits trigger's label: the chosen values joined by dots (fast mode
/// shows as a bolt instead).
pub fn traits_label(traits: &[Trait]) -> String {
    traits.iter().filter(|t| t.kind != TraitKind::Fast).map(Trait::value_label).collect::<Vec<_>>().join(" · ")
}

/// An effort as T3 Code's `EffortGlyph` draws it (`resolveEffortGlyph`,
/// upstream 67eebaca2): one bar per ordinary level, filled up to the chosen
/// one, an off level as none filled. Max and workflow levels are named
/// instead (`special`), so the bars stop short of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffortGlyph {
    pub count: usize,
    pub filled: usize,
    /// The chosen level's name when it is named rather than drawn (Max).
    pub special: Option<String>,
    /// The chosen level's name.
    pub label: String,
}

/// Levels that keep their name in the trigger (T3's `NAMED_LEVELS`).
const NAMED_LEVELS: [&str; 2] = ["ultracode", "max"];
const OFF_LEVELS: [&str; 2] = ["off", "none"];
/// More bars than this no longer fit the glyph's height in whole pixels.
const MAX_BARS: usize = 7;

pub fn effort_glyph(effort: &Trait) -> Option<EffortGlyph> {
    let levels: Vec<&TraitOption> = effort.options.iter().filter(|o| !NAMED_LEVELS.contains(&o.id.as_str())).collect();
    if levels.len() < 2 || levels.len() > MAX_BARS {
        return None;
    }
    let starts_at_off = OFF_LEVELS.contains(&levels[0].id.as_str());
    let count = if starts_at_off { levels.len() - 1 } else { levels.len() };
    if NAMED_LEVELS.contains(&effort.value.as_str()) {
        let label = effort.value_label();
        return Some(EffortGlyph { count, filled: count, special: Some(label.clone()), label });
    }
    let index = levels.iter().position(|o| o.id == effort.value)?;
    Some(EffortGlyph { count, filled: if starts_at_off { index } else { index + 1 }, special: None, label: levels[index].label.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn effort(levels: &[&str], value: &str) -> Trait {
        Trait { kind: TraitKind::Effort, label: "Effort", value: value.into(), options: levels.iter().map(|l| option(l, &effort_label(l), None)).collect(), default: None }
    }

    /// T3's `resolveEffortGlyph`: Max is named, not drawn; an off level fills none.
    #[test]
    fn effort_glyph_names_max_and_counts_the_rest() {
        let claude = ["low", "medium", "high", "xhigh", "max"];
        assert_eq!(effort_glyph(&effort(&claude, "high")), Some(EffortGlyph { count: 4, filled: 3, special: None, label: "High".into() }));
        assert_eq!(effort_glyph(&effort(&claude, "max")), Some(EffortGlyph { count: 4, filled: 4, special: Some("Max".into()), label: "Max".into() }));
        assert_eq!(effort_glyph(&effort(&["none", "low", "medium", "high"], "none")).map(|g| (g.count, g.filled)), Some((3, 0)));
        assert_eq!(effort_glyph(&effort(&["high"], "high")), None);
    }

    /// The CLI's list as Claude Code 2.1.302 reports it (`initialize.models`, observed).
    fn cli() -> Vec<Value> {
        let efforts = json!(["low", "medium", "high", "xhigh", "max"]);
        vec![
            json!({ "value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)", "description": "Use the default model", "supportsEffort": true, "supportedEffortLevels": efforts, "supportsFastMode": true }),
            json!({ "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus", "description": "Opus 5.5", "supportsEffort": true, "supportedEffortLevels": efforts, "supportsFastMode": true }),
            json!({ "value": "fable", "resolvedModel": "claude-fable-5-1", "displayName": "Fable", "description": "Fable 5.1", "supportsEffort": true, "supportedEffortLevels": efforts }),
            json!({ "value": "sonnet", "resolvedModel": "claude-sonnet-5-5", "displayName": "Sonnet", "description": "Sonnet 5.5", "supportsEffort": true, "supportedEffortLevels": efforts }),
            json!({ "value": "haiku", "resolvedModel": "claude-haiku-4-5", "displayName": "Haiku 4.5", "description": "Fastest" }),
        ]
    }

    #[test]
    fn aliases_fold_into_one_row_per_model() {
        let models = claude_models(&cli());
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["claude-opus-5-5", "claude-fable-5-1", "claude-sonnet-5-5", "claude-haiku-4-5"]);
        assert!(models[0].is_default && models[0].fast_mode && !models[0].thinking);
        assert_eq!(models[0].context_windows, Some(vec![ContextWindow::M1, ContextWindow::K200]));
        assert_eq!(models[2].context_windows, Some(vec![ContextWindow::K200, ContextWindow::M1]));
        assert_eq!(models[2].default_effort.as_deref(), Some("high"));
        assert_eq!(models[0].default_effort.as_deref(), Some("medium"));
        assert!(models[3].thinking && models[3].efforts.is_empty() && models[3].context_windows.is_none());
    }

    #[test]
    fn the_api_model_adds_1m_where_chosen_or_default() {
        let models = claude_models(&cli());
        let settings = |model: Option<&str>, window: Option<ContextWindow>| ChatSettings { model: model.map(str::to_owned), context_window: window, ..Default::default() };
        assert_eq!(claude_api_model(&settings(None, None), &models).as_deref(), Some("claude-opus-5-5[1m]"));
        assert_eq!(claude_api_model(&settings(Some("claude-opus-5-5"), Some(ContextWindow::K200)), &models).as_deref(), Some("claude-opus-5-5"));
        assert_eq!(claude_api_model(&settings(Some("claude-sonnet-5-5"), None), &models).as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(claude_api_model(&settings(Some("claude-sonnet-5-5"), Some(ContextWindow::M1)), &models).as_deref(), Some("claude-sonnet-5-5[1m]"));
        assert_eq!(claude_api_model(&settings(Some("claude-haiku-4-5"), Some(ContextWindow::M1)), &models).as_deref(), Some("claude-haiku-4-5"));
        // Without a catalog: the same rule by id, and nothing for the default.
        assert_eq!(claude_api_model(&settings(Some("claude-fable-5-1"), None), &[]).as_deref(), Some("claude-fable-5-1[1m]"));
        assert_eq!(claude_api_model(&settings(None, None), &[]), None);
    }

    #[test]
    fn traits_follow_the_model() {
        let models = claude_models(&cli());
        let settings = ChatSettings { provider: Some(ProviderId::Claude), fast: Some(true), ..Default::default() };
        let opus = traits(ProviderId::Claude, &settings, Some(&models[0]));
        assert_eq!(opus.iter().map(|t| t.label).collect::<Vec<_>>(), ["Effort", "Context window", "Fast mode"]);
        assert_eq!(traits_label(&opus), "Medium · 1M");
        assert_eq!(opus[1].patch("200k").context_window, Some(Some(ContextWindow::K200)));
        let haiku = traits(ProviderId::Claude, &settings, Some(&models[3]));
        assert_eq!(haiku.iter().map(|t| t.label).collect::<Vec<_>>(), ["Thinking"]);
        assert_eq!(haiku[0].patch("off").thinking, Some(Some(false)));
        let codex = ModelOption { id: "gpt".into(), efforts: vec!["low".into(), "xhigh".into()], default_effort: Some("low".into()), ..Default::default() };
        let codex = traits(ProviderId::Codex, &ChatSettings { effort: Some("xhigh".into()), ..Default::default() }, Some(&codex));
        assert_eq!((codex[0].label, traits_label(&codex)), ("Reasoning", "Extra high".to_owned()));
    }
}

#[cfg(test)]
mod auto_tests {
    use super::*;

    #[test]
    fn auto_is_offered_where_the_cli_has_it() {
        assert_eq!(claude_permission_mode(RuntimeMode::Auto), "auto");
        assert!(auto_supported(ProviderId::Claude, Some("2.1.311 (Claude Code)")));
        assert!(auto_supported(ProviderId::Claude, Some("2.1.111")));
        assert!(!auto_supported(ProviderId::Claude, Some("2.1.110")));
        assert!(auto_supported(ProviderId::Codex, Some("0.164.0")));
        assert!(auto_supported(ProviderId::Codex, Some("0.170.2")));
        assert!(!auto_supported(ProviderId::Codex, Some("0.163.0")));
        assert!(auto_supported(ProviderId::Codex, None));
        assert_eq!(effective_mode(RuntimeMode::Auto, ProviderId::Codex, Some("0.160.0")), RuntimeMode::AutoAcceptEdits);
        assert_eq!(effective_mode(RuntimeMode::Auto, ProviderId::Codex, Some("0.164.0")), RuntimeMode::Auto);
        assert_eq!(effective_mode(RuntimeMode::FullAccess, ProviderId::Codex, Some("0.1.0")), RuntimeMode::FullAccess);
        // Stored as T3 stores it.
        assert_eq!(serde_json::to_value(RuntimeMode::Auto).unwrap(), serde_json::json!("auto"));
    }
}
