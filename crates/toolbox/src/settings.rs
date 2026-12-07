//! Persisted settings in %APPDATA%\hema_toolbox\settings.json.
//!
//! Every field has a serde default, so files written by older (or newer)
//! versions always load. `schema_version` allows explicit migrations later.

use hema_ui::storage;
use hema_ui::{Lang, ThemeMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub language: Lang,
    pub theme: ThemeMode,
    /// Renderer that worked last time ("wgpu" or "glow"); tried first.
    pub renderer: Option<String>,
    /// Manually chosen exe per tool id (overrides auto-detection).
    pub tool_paths: BTreeMap<String, PathBuf>,
    /// Supporter session: sign out after this many idle minutes; 0 = never.
    pub idle_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            language: Lang::default(),
            theme: ThemeMode::default(),
            renderer: None,
            tool_paths: BTreeMap::new(),
            idle_minutes: hema_ui::auth::IDLE_DEFAULT_MINUTES,
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    storage::data_dir("hema_toolbox")
}

pub fn settings_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("settings.json"))
}

pub fn log_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("launcher.log"))
}

pub fn parse(json: &str) -> Settings {
    let mut s: Settings = serde_json::from_str(json).unwrap_or_default();
    s.schema_version = SCHEMA_VERSION;
    s
}

pub fn load() -> Settings {
    settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| parse(&s))
        .unwrap_or_default()
}

pub fn save(settings: &Settings) {
    if let Some(p) = settings_path()
        && let Err(e) = storage::write_json(&p, settings)
    {
        log(&format!("saving settings failed: {e:#}"));
    }
}

pub fn log(msg: &str) {
    if let Some(p) = log_path() {
        storage::log_line(&p, msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_broken_json_gives_defaults() {
        assert_eq!(parse("{}"), Settings::default());
        assert_eq!(parse("not json"), Settings::default());
    }

    #[test]
    fn partial_and_unknown_fields_are_tolerated() {
        let s = parse(r#"{"theme":"Dark","future_field":42}"#);
        assert_eq!(s.theme, ThemeMode::Dark);
        assert_eq!(s.language, Lang::De);
        assert_eq!(s.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("settings.json");
        let mut s = Settings {
            language: Lang::En,
            ..Default::default()
        };
        s.tool_paths.insert("x".into(), PathBuf::from(r"C:\x.exe"));
        storage::write_json(&path, &s).unwrap();
        assert_eq!(parse(&std::fs::read_to_string(&path).unwrap()), s);
    }
}
