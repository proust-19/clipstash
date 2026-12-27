use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// User preferences, stored separately from clipboard history.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub always_on_top: bool,
    pub window_pos: Option<[f32; 2]>,
    pub window_size: Option<[f32; 2]>,
    /// Overrides the history file's stored limit when set.
    pub max_entries: Option<usize>,
    pub poll_interval_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            always_on_top: true,
            window_pos: None,
            window_size: Some([500.0, 680.0]),
            max_entries: None,
            poll_interval_ms: 500,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("clipstash").join("config.json"))
    }

    /// Loads preferences, falling back to defaults when absent or unreadable.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(data) = fs::read_to_string(&path) else {
            return Self::default();
        };
        match serde_json::from_str(&data) {
            Ok(config) => config,
            Err(err) => {
                eprintln!("Warning: ignoring invalid config {}: {err}", path.display());
                Self::default()
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        let data =
            serde_json::to_string_pretty(self).with_context(|| "Failed to serialize config")?;
        crate::util::write_private_file(&path, data.as_bytes())
    }
}
