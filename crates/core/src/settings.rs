use crate::paths::settings_file;
use crate::types::Settings;
use serde_json::Value;
use std::fs;

pub fn load() -> Settings {
    fs::read_to_string(settings_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(s: &Settings) {
    if let Ok(text) = serde_json::to_string_pretty(s) { let _ = fs::write(settings_file(), text); }
}

/// Apply a partial update (as sent by the interface) and persist it.
pub fn patch(patch: &Value) -> Settings {
    let mut current = serde_json::to_value(load()).unwrap_or(Value::Null);
    if let (Some(obj), Some(p)) = (current.as_object_mut(), patch.as_object()) {
        for (k, v) in p { obj.insert(k.clone(), v.clone()); }
    }
    let next: Settings = serde_json::from_value(current).unwrap_or_default();
    save(&next);
    next
}
