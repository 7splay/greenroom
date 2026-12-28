//! User settings (config.json, 0600).

use crate::xbox::storage::Store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

// Older builds rewrite config.json without preserving new fields.
pub const BACKUP_FOLDER_FILE: &str = "backup-folder.json";
pub const CONFIG_FILE: &str = "config.json";

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub width: f64,
    pub height: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

impl Default for WindowBounds {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 800.0,
            x: None,
            y: None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Where downloads go; the system Downloads folder when unset.
    pub download_directory: Option<String>,
    pub backup_directory: Option<String>,
    /// Closing the window keeps Greenroom running with a tray icon.
    pub background: bool,
    /// Last app version that ran; used to clear stale WebKit UI cache after upgrades.
    pub ui_version: Option<String>,
    /// Store / Game Pass market code (two-letter ISO code, e.g. "US", "GB", "DE").
    pub store_market: Option<String>,
    /// Default size/position remembered for Remote Play windows.
    pub stream_window: Option<WindowBounds>,
    /// Per-console size/position remembered for Remote Play windows.
    pub stream_windows: BTreeMap<String, WindowBounds>,
}

impl Config {
    pub fn load(store: &Store) -> Self {
        let mut config = match store.load::<Config>(CONFIG_FILE) {
            Ok(config) => config.unwrap_or_default(),
            Err(error) => {
                crate::xbox::log::write(format!("config: {error}; using defaults"));
                Self::default()
            }
        };
        match store.load::<Option<String>>(BACKUP_FOLDER_FILE) {
            Ok(Some(folder)) => config.backup_directory = folder,
            Ok(None) if config.backup_directory.is_some() => {
                if store.save(BACKUP_FOLDER_FILE, &config.backup_directory).is_err() {
                    crate::xbox::log::write("backup folder migration failed");
                }
            }
            Err(_) => crate::xbox::log::write("backup folder settings unreadable"),
            _ => {}
        }
        config
    }

    pub fn download_dir(&self, fallback: Option<PathBuf>) -> PathBuf {
        self.download_directory
            .as_ref()
            .map(PathBuf::from)
            .or(fallback)
            .unwrap_or_else(std::env::temp_dir)
    }

    pub fn capture_dir(&self, automatic: bool, fallback: Option<PathBuf>) -> PathBuf {
        if automatic {
            if let Some(path) = &self.backup_directory {
                return PathBuf::from(path);
            }
        }
        self.download_dir(fallback)
    }

    pub fn stream_bounds(&self, console_id: &str) -> WindowBounds {
        self.stream_windows
            .get(console_id)
            .copied()
            .or(self.stream_window)
            .filter(|b| b.width.is_finite() && b.height.is_finite() && b.width >= 480.0 && b.height >= 360.0)
            .map(|b| WindowBounds {
                width: b.width,
                height: b.height,
                x: b.x.filter(|v| v.is_finite()),
                y: b.y.filter(|v| v.is_finite()),
            })
            .unwrap_or_default()
    }

    pub fn set_stream_bounds(&mut self, console_id: &str, bounds: WindowBounds) {
        self.stream_window = Some(bounds);
        self.stream_windows.insert(console_id.to_string(), bounds);
    }

    pub fn store_market(&self) -> &'static str {
        self.store_market
            .as_deref()
            .and_then(crate::xbox::gamepass::valid_market)
            .unwrap_or(crate::xbox::gamepass::DEFAULT_MARKET)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_folder_survives_older_build_rewriting_config() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        store
            .save(CONFIG_FILE, &serde_json::json!({"backupDirectory":"archive"}))
            .unwrap();
        assert_eq!(Config::load(&store).backup_directory.as_deref(), Some("archive"));
        store
            .save(CONFIG_FILE, &serde_json::json!({"downloadDirectory":"manual"}))
            .unwrap();
        assert_eq!(
            Config::load(&store).capture_dir(true, None),
            PathBuf::from("archive")
        );
        store.save(BACKUP_FOLDER_FILE, &None::<String>).unwrap();
        assert_eq!(
            Config::load(&store).capture_dir(true, None),
            PathBuf::from("manual")
        );
    }

    #[test]
    fn backup_folder_follows_downloads_until_overridden() {
        let mut config: Config = serde_json::from_str(r#"{"downloadDirectory":"manual"}"#).unwrap();
        assert_eq!(config.capture_dir(true, None), PathBuf::from("manual"));
        config.backup_directory = Some("archive".into());
        assert_eq!(config.capture_dir(true, None), PathBuf::from("archive"));
        assert_eq!(config.capture_dir(false, None), PathBuf::from("manual"));
    }

    #[test]
    fn store_market_defaults_to_us_and_normalizes_valid_codes() {
        let mut cfg = Config::default();
        assert_eq!(cfg.store_market(), "US");
        cfg.store_market = Some("gb".into());
        assert_eq!(cfg.store_market(), "GB");
        cfg.store_market = Some("invalid".into());
        assert_eq!(cfg.store_market(), "US");
    }
}
