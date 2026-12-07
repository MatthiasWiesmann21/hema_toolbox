//! Persisted settings in %APPDATA%\hema_scriptCenter\settings.json.

use hema_ui::storage;
use hema_ui::{Lang, ThemeMode};
use serde::{Deserialize, Serialize};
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
    /// Sign out after this many idle minutes; 0 = never.
    pub idle_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            language: Lang::default(),
            theme: ThemeMode::default(),
            renderer: None,
            idle_minutes: hema_ui::auth::IDLE_DEFAULT_MINUTES,
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    storage::data_dir("hema_scriptCenter")
}

pub fn scripts_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("scripts"))
}

pub fn settings_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("settings.json"))
}

pub fn log_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("scriptcenter.log"))
}

pub fn load() -> Settings {
    settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| serde_json::from_str(&s).unwrap_or_default())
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
