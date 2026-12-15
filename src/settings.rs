//! Preferences remembered between launches: `%APPDATA%\WindowsTweakerPlus\settings.json`.
use serde_json::{Map, Value};
use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| {
        PathBuf::from(a)
            .join("WindowsTweakerPlus")
            .join("settings.json")
    })
}

fn read() -> Map<String, Value> {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// A saved string setting, if present.
pub fn get(key: &str) -> Option<String> {
    read().get(key)?.as_str().map(str::to_string)
}

/// Saves one setting, keeping the others.
pub fn set(key: &str, value: &str) {
    let Some(path) = path() else { return };
    let mut map = read();
    map.insert(key.to_string(), Value::String(value.to_string()));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&Value::Object(map)) {
        let _ = std::fs::write(path, text + "\n");
    }
}
