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
            model
                .get("supportedEffortLevels")
                .and_then(Value::as_array)
                .map(|l| l.iter().filter_map(|e| e.as_str().map(str::to_owned)).collect())
                .unwrap_or_default()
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

/// `inferDefaultVariant` (T3 Code's OpenCode status, upstream d897d3f3f):
/// the variant a model runs at when none is chosen; else medium, then high,
/// so the effort column names what is sent.
pub fn opencode_default_variant(provider: &str, variants: &[String]) -> Option<String> {
    let has = |v: &str| variants.iter().any(|x| x == v);
    if variants.len() == 1 {
        return variants.first().cloned();
    }
    let pick = if provider == "anthropic" || provider.starts_with("google") { has("high").then_some("high") } else { None };
    pick.or_else(|| ["medium", "high"].into_iter().find(|v| has(v)))
        .map(str::to_owned)
        .or_else(|| variants.iter().find(|v| !["none", "minimal"].contains(&v.as_str())).cloned())
}

/// OpenCode's models (OpenCode 2's `/api/model`, after T3 Code's
/// `flattenOpenCodeModels`, d897d3f3f; behaviour only): every chat model of
/// the providers OpenCode is signed in to, as `provider/model`, with the
/// provider beside its name. Models that can't use tools (a chat needs
/// them), deprecated or switched-off models, and releases a newer one of
/// their family replaced are left out, as T3 marks them legacy; the
/// `preferred` model (OpenCode's configured one) always stays and is the
/// default, else the first model.
pub fn opencode_models(models: &Value, providers: &Value, preferred: Option<&str>) -> Vec<ModelOption> {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    let provider_name = |pid: &str| {
        providers
            .as_array()
            .and_then(|list| list.iter().find(|p| text(p, "id").as_deref() == Some(pid)))
            .and_then(|p| text(p, "name"))
            .unwrap_or_else(|| pid.to_owned())
    };
    struct Entry {
        option: ModelOption,
        family: Option<String>,
        released: Option<i64>,
        usable: bool,
    }
    let mut entries: Vec<Entry> = Vec::new();
    for model in models.as_array().into_iter().flatten() {
        let (Some(pid), Some(mid)) = (text(model, "providerID"), text(model, "id")) else { continue };
        let Some(name) = text(model, "name").filter(|n| !n.trim().is_empty()) else { continue };
        let efforts = order_efforts(
            model.get("variants").and_then(Value::as_array).map(|v| v.iter().filter_map(|x| text(x, "id")).collect()).unwrap_or_default(),
        );
        let context = model.get("limit").and_then(|l| l.get("context")).and_then(Value::as_i64);
        let pname = provider_name(&pid);
        let description = match context {
            Some(n) if n >= 1_000_000 => format!("{pname} · {}M context", n / 1_000_000),
            Some(n) if n >= 1000 => format!("{pname} · {}k context", n / 1000),
            _ => pname,
        };
        let usable = text(model, "status").as_deref() != Some("deprecated")
            && model.get("enabled") != Some(&Value::Bool(false))
            && text(model, "type").is_none_or(|t| t == "chat")
            && model.get("capabilities").and_then(|c| c.get("tools")) != Some(&Value::Bool(false));
        entries.push(Entry {
            option: ModelOption {
                id: format!("{pid}/{mid}"),
                label: name,
                description,
                default_effort: opencode_default_variant(&pid, &efforts),
                efforts,
                ..Default::default()
            },
            family: text(model, "family").filter(|f| !f.is_empty()).map(|f| format!("{pid}/{f}")),
            released: model.get("time").and_then(|t| t.get("released")).and_then(Value::as_i64),
            usable,
        });
    }
    let newest = |family: &str| entries.iter().filter(|e| e.usable && e.family.as_deref() == Some(family)).filter_map(|e| e.released).max();
    let current: Vec<bool> = entries
        .iter()
        .map(|e| e.usable && e.family.as_deref().is_none_or(|f| newest(f).is_none_or(|latest| e.released.is_none_or(|r| r >= latest))))
        .collect();
    let mut rows: Vec<ModelOption> = entries
        .into_iter()
        .zip(current)
        .filter(|(e, current)| *current || preferred == Some(e.option.id.as_str()))
        .map(|(e, _)| e.option)
        .collect();
    rows.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    let default = preferred.filter(|id| rows.iter().any(|r| r.id == *id)).map(str::to_owned).or_else(|| rows.first().map(|r| r.id.clone()));
    for row in &mut rows {
        row.is_default = default.as_deref() == Some(row.id.as_str());
    }
    rows
}

/// Effort levels from the lowest up (OpenCode's variants are an unordered map).
fn order_efforts(mut efforts: Vec<String>) -> Vec<String> {
    const ORDER: [&str; 8] = ["none", "off", "minimal", "low", "medium", "high", "xhigh", "max"];
    efforts.sort_by_key(|e| ORDER.iter().position(|o| o == e).unwrap_or(ORDER.len()));
    efforts
}

/// An OpenCode model id split into its provider and model (`openrouter`,
/// `z-ai/glm-5.2`).
pub fn opencode_model_parts(id: &str) -> Option<(&str, &str)> {
    id.split_once('/').filter(|(p, m)| !p.is_empty() && !m.is_empty())
}

/// The oldest Antigravity CLI the chat runs (T3 Code refuses older ones,
/// `90a86d5cb`): 1.5 steers a running turn with the next prompt and has
/// its own Auto mode.
pub const ANTIGRAVITY_OLDEST: &str = "1.5.0";

/// The thinking levels Antigravity's models are listed with, lowest first.
const ANTIGRAVITY_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Antigravity's models (`agy acp`'s `session/new`, after T3 Code's
/// `buildAntigravityModelsFromSession`, upstream f10e1eb; behaviour only):
/// one row per value of the `model` config option, in agy's order, with
/// the one a new session is on as the default. agy names a model's
/// thinking levels only while it is selected (`thought_level`), but its
/// older model list (`models.availableModels`) still has one id per level
/// (`gemini-4-neon-high`), so each row's levels come from there. A model
/// runs at High unless told otherwise (agy's default, seen for every model
/// on 1.5.13).
pub fn antigravity_models(config_options: &[Value], available: &[Value]) -> Vec<ModelOption> {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    let Some(config) = config_options.iter().find(|o| text(o, "id").as_deref() == Some("model") || text(o, "category").as_deref() == Some("model"))
    else {
        // An agy with no config options: its older list as it is.
        let current = available.first().and_then(|m| text(m, "modelId"));
        return available
            .iter()
            .filter_map(|m| {
                let id = text(m, "modelId")?;
                Some(ModelOption {
                    label: text(m, "name").unwrap_or_else(|| id.clone()),
                    description: antigravity_maker(&id).into(),
                    is_default: current.as_deref() == Some(id.as_str()),
                    id,
                    ..Default::default()
                })
            })
            .collect();
    };
    let current = text(config, "currentValue");
    let mut values: Vec<(String, String)> = Vec::new();
    for entry in config.get("options").and_then(Value::as_array).into_iter().flatten() {
        // Options may come grouped (`{ group, options }`).
        let group: Vec<&Value> = match entry.get("options").and_then(Value::as_array) {
            Some(inner) => inner.iter().collect(),
            None => vec![entry],
        };
        for option in group {
            let Some(value) = text(option, "value").filter(|v| !v.trim().is_empty()) else { continue };
            if values.iter().any(|(v, _)| *v == value) {
                continue;
            }
            let name = text(option, "name").filter(|n| !n.trim().is_empty()).unwrap_or_else(|| value.clone());
            values.push((value, name));
        }
    }
    let ids: Vec<String> = available.iter().filter_map(|m| text(m, "modelId")).collect();
    let mut rows: Vec<ModelOption> = values
        .into_iter()
        .map(|(id, label)| {
            let efforts: Vec<String> = ANTIGRAVITY_LEVELS
                .iter()
                .filter(|level| ids.iter().any(|m| m.strip_prefix(id.as_str()).and_then(|rest| rest.strip_prefix('-')) == Some(**level)))
                .map(|level| (*level).to_owned())
                .collect();
            let default_effort = if efforts.iter().any(|e| e == "high") { Some("high".to_owned()) } else { efforts.last().cloned() };
            ModelOption {
                is_default: current.as_deref() == Some(id.as_str()),
                description: antigravity_maker(&id).into(),
                default_effort,
                efforts,
                label,
                id,
                ..Default::default()
            }
        })
        .collect();
    if !rows.iter().any(|r| r.is_default)
        && let Some(first) = rows.first_mut()
    {
        first.is_default = true;
    }
    rows
}

/// Who makes an Antigravity model, for its row's description.
fn antigravity_maker(id: &str) -> &'static str {
    if id.starts_with("claude") {
        "Anthropic, through Antigravity"
    } else if id.starts_with("gpt") {
        "OpenAI, through Antigravity"
    } else {
        "Google"
    }
}

/// The model value and thinking level a chat's choice is sent as: agy 1.3's
/// ids carried the level (`gemini-3.8-flash-low`), which 1.4 split into
/// its own option; an old id is read as its family and level.
pub fn antigravity_model_parts<'a>(id: &'a str, families: &[&str]) -> (&'a str, Option<&'a str>) {
    if families.contains(&id) {
        return (id, None);
    }
    for level in ANTIGRAVITY_LEVELS {
        if let Some(family) = id.strip_suffix(level).and_then(|f| f.strip_suffix('-'))
            && families.contains(&family)
        {
            return (family, Some(level));
        }
    }
    (id, None)
}

/// The model a chat's settings name in `models`, else the provider's default.
pub fn chosen<'a>(settings: &ChatSettings, models: &'a [ModelOption]) -> Option<&'a ModelOption> {
    settings
        .model
        .as_ref()
        .and_then(|id| models.iter().find(|m| &m.id == id))
        .or_else(|| models.iter().find(|m| m.is_default))
        .or_else(|| models.first())
}

/// `claudeApiModel`: the id Claude is called with, with `[1m]` when the 1M
/// window is chosen (or is the model's default). Without a catalog the
/// windows follow the id alone (the same rule).
pub fn claude_api_model(settings: &ChatSettings, models: &[ModelOption]) -> Option<String> {
    let model = settings.model.as_ref().and_then(|id| models.iter().find(|m| &m.id == id)).or_else(|| models.iter().find(|m| m.is_default));
    let id = model.map(|m| m.id.clone()).or_else(|| settings.model.clone())?;
    let windows = model
        .and_then(|m| m.context_windows.clone())
        .or_else(|| if model.is_none() { context_windows(base(&id), false) } else { None })
        .unwrap_or_default();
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
pub const AUTO_SINCE: [(ProviderId, &str); 3] =
    [(ProviderId::Claude, "2.1.111"), (ProviderId::Codex, "0.164.0"), (ProviderId::Antigravity, ANTIGRAVITY_OLDEST)];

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
    // OpenCode has no reviewer of its own: Auto runs as Edit vault.
    if provider == ProviderId::OpenCode {
        return false;
    }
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
            TraitKind::ContextWindow => SettingsPatch {
                context_window: Some(Some(if option == "1m" { ContextWindow::M1 } else { ContextWindow::K200 })),
                ..Default::default()
            },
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
            label: match provider {
                ProviderId::Claude => "Effort",
                // agy's own name for it ("Thinking Level").
                ProviderId::Antigravity => "Thinking",
                _ => "Reasoning",
            },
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
                .map(|w| {
                    if *w == ContextWindow::M1 {
                        option("1m", "1M", Some("Room for long conversations and big notes"))
                    } else {
                        option("200k", "200k", Some("The standard window"))
                    }
                })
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
        Trait {
            kind: TraitKind::Effort,
            label: "Effort",
            value: value.into(),
            options: levels.iter().map(|l| option(l, &effort_label(l), None)).collect(),
            default: None,
        }
    }

    /// OpenCode 2's `/api/model` rows (shape as 2.2.5 reports them).
    /// `agy acp` 1.5.13's `session/new` (November 22, 2026), shortened.
    #[test]
    fn antigravity_lists_its_config_models_with_their_levels() {
        let config = serde_json::json!([
            { "id": "model", "category": "model", "type": "select", "currentValue": "gemini-4-neon", "options": [
                { "value": "gemini-4-neon", "name": "Gemini 4 Neon" },
                { "value": "gemini-4-hydrogen", "name": "Gemini 4 Hydrogen" },
                { "value": "gemini-pro-orchestrator", "name": "Orchestrator (Carbon)" },
                { "value": "claude-opus-5-5", "name": "Claude Opus 5.5" },
                { "value": "gpt-oss-120b-medium", "name": "GPT-OSS 120B (Medium)" }
            ] },
            { "id": "thought_level", "category": "thought_level", "type": "select", "currentValue": "high", "options": [] }
        ]);
        let available: Vec<Value> = [
            "gemini-4-neon-high", "gemini-4-neon-xhigh", "gemini-4-neon-medium", "gemini-4-neon-low",
            "gemini-4-hydrogen-high", "gemini-4-hydrogen-medium", "gemini-4-hydrogen-low",
            "gemini-pro-orchestrator", "claude-opus-5-5-low", "claude-opus-5-5-medium", "claude-opus-5-5-high", "gpt-oss-120b-medium",
        ]
        .iter()
        .map(|id| serde_json::json!({ "modelId": id, "name": id }))
        .collect();
        let rows = antigravity_models(config.as_array().unwrap(), &available);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["gemini-4-neon", "gemini-4-hydrogen", "gemini-pro-orchestrator", "claude-opus-5-5", "gpt-oss-120b-medium"]);
        assert!(rows[0].is_default && !rows[1].is_default);
        assert_eq!(rows[0].efforts, ["low", "medium", "high", "xhigh"]);
        assert_eq!(rows[0].default_effort.as_deref(), Some("high"));
        assert_eq!(rows[3].efforts, ["low", "medium", "high"]);
        assert_eq!(rows[3].description, "Anthropic, through Antigravity");
        // The orchestrator and GPT-OSS have no levels of their own.
        assert!(rows[2].efforts.is_empty() && rows[4].efforts.is_empty());
        let families = ["gemini-3.8-flash", "gpt-oss-120b-medium"];
        assert_eq!(antigravity_model_parts("gemini-3.8-flash-low", &families), ("gemini-3.8-flash", Some("low")));
        assert_eq!(antigravity_model_parts("gpt-oss-120b-medium", &families), ("gpt-oss-120b-medium", None));
        assert_eq!(antigravity_model_parts("gemini-9", &families), ("gemini-9", None));
    }

    #[test]
    fn opencode_lists_current_tool_using_models_with_the_configured_one_first_choice() {
        let model = |provider: &str, id: &str, name: &str, family: &str, released: i64, extra: Value| {
            let mut m = json!({ "providerID": provider, "id": id, "name": name, "family": family, "type": "chat", "status": "active", "enabled": true, "time": { "released": released }, "limit": { "context": 1_048_576 }, "variants": [{ "id": "high" }, { "id": "none" }, { "id": "xhigh" }], "capabilities": { "tools": true } });
            m.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
            m
        };
        let models = json!([
            model("openrouter", "z-ai/glm-5.3", "GLM-5.3", "glm", 20, json!({})),
            model("openrouter", "z-ai/glm-5.2", "GLM-5.2", "glm", 10, json!({})),
            model("openrouter", "z-ai/glm-4.7", "GLM-4.7", "glm", 5, json!({})),
            model("openrouter", "google/omni", "Omni", "gemini", 30, json!({ "capabilities": { "tools": false } })),
            model("openrouter", "old/thing", "Old", "old", 1, json!({ "status": "deprecated" })),
            model("opencode", "big-pickle", "Big Pickle", "pickle", 3, json!({ "variants": [] })),
        ]);
        let providers = json!([{ "id": "openrouter", "name": "OpenRouter" }, { "id": "opencode", "name": "OpenCode" }]);
        let rows = opencode_models(&models, &providers, Some("openrouter/z-ai/glm-5.2"));
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        // Sorted by name; GLM-4.7 is superseded, Omni can't use tools, Old is deprecated; GLM-5.2 is configured, so it stays.
        assert_eq!(ids, ["opencode/big-pickle", "openrouter/z-ai/glm-5.2", "openrouter/z-ai/glm-5.3"]);
        assert!(rows[1].is_default && !rows[2].is_default);
        assert_eq!(rows[1].efforts, ["none", "high", "xhigh"]);
        assert_eq!(rows[1].default_effort.as_deref(), Some("high"));
        assert_eq!(rows[1].description, "OpenRouter · 1M context");
        assert!(rows[0].efforts.is_empty() && rows[0].default_effort.is_none());
        assert_eq!(opencode_model_parts("openrouter/z-ai/glm-5.2"), Some(("openrouter", "z-ai/glm-5.2")));
        assert!(!auto_supported(ProviderId::OpenCode, Some("2.2.5")));
        assert!(auto_supported(ProviderId::Antigravity, Some("1.5.13")));
        assert!(!auto_supported(ProviderId::Antigravity, Some("1.4.2")));
    }

    /// T3's `resolveEffortGlyph`: Max is named, not drawn; an off level fills none.
    #[test]
    fn effort_glyph_names_max_and_counts_the_rest() {
        let claude = ["low", "medium", "high", "xhigh", "max"];
        assert_eq!(effort_glyph(&effort(&claude, "high")), Some(EffortGlyph { count: 4, filled: 3, special: None, label: "High".into() }));
        assert_eq!(
            effort_glyph(&effort(&claude, "max")),
            Some(EffortGlyph { count: 4, filled: 4, special: Some("Max".into()), label: "Max".into() })
        );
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
        let settings = |model: Option<&str>, window: Option<ContextWindow>| ChatSettings {
            model: model.map(str::to_owned),
            context_window: window,
            ..Default::default()
        };
        assert_eq!(claude_api_model(&settings(None, None), &models).as_deref(), Some("claude-opus-5-5[1m]"));
        assert_eq!(
            claude_api_model(&settings(Some("claude-opus-5-5"), Some(ContextWindow::K200)), &models).as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(claude_api_model(&settings(Some("claude-sonnet-5-5"), None), &models).as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(
            claude_api_model(&settings(Some("claude-sonnet-5-5"), Some(ContextWindow::M1)), &models).as_deref(),
            Some("claude-sonnet-5-5[1m]")
        );
        assert_eq!(
            claude_api_model(&settings(Some("claude-haiku-4-5"), Some(ContextWindow::M1)), &models).as_deref(),
            Some("claude-haiku-4-5")
        );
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
        let codex = ModelOption {
            id: "gpt".into(),
            efforts: vec!["low".into(), "xhigh".into()],
            default_effort: Some("low".into()),
            ..Default::default()
        };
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
