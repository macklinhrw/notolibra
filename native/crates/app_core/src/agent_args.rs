//! A call's arguments, read with the errors the agent can act on.

use serde_json::{Map, Value};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args(pub Map<String, Value>);

impl Args {
    pub fn from_value(value: &Value) -> Args {
        Args(value.as_object().cloned().unwrap_or_default())
    }

    pub fn value(&self) -> Value {
        Value::Object(self.0.clone())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// A non-empty string, trimmed.
    pub fn text(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned)
    }

    pub fn required(&self, key: &str) -> Result<String, String> {
        self.text(key).ok_or_else(|| format!("Give `{key}`."))
    }

    /// A whole number (also from a numeric string), at least `minimum`.
    pub fn int(&self, key: &str, minimum: i64) -> Result<Option<i64>, String> {
        let value = match self.0.get(key) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Number(n)) => n.as_f64().map(|n| n.round() as i64),
            Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
            _ => None,
        };
        match value {
            Some(n) if n >= minimum => Ok(Some(n)),
            _ => Err(format!("`{key}` must be a whole number from {minimum}.")),
        }
    }

    pub fn flag(&self, key: &str) -> bool {
        self.0.get(key) == Some(&Value::Bool(true))
    }

    /// For titles: a string argument as given, or "".
    pub fn show(&self, key: &str) -> String {
        self.text(key).unwrap_or_default()
    }
}

/// A note argument as the work log names it: its last part, without
/// brackets, alias or `.md`.
pub fn short_note(raw: &str) -> String {
    let raw = raw.trim().trim_start_matches("[[").trim_end_matches("]]");
    let name = raw.split('|').next().unwrap_or(raw);
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = name.strip_suffix(".md").unwrap_or(name);
    if name.is_empty() { "a note".into() } else { name.to_owned() }
}
