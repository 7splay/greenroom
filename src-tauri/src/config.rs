//! User settings (config.json, 0600).

use crate::xbox::storage::Store;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const CONFIG_FILE: &str = "config.json";

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Where downloads go; the system Downloads folder when unset.
    pub download_directory: Option<String>,
    /// Last app version that ran; used to clear stale WebKit UI cache after upgrades.
    pub ui_version: Option<String>,
}

impl Config {
    pub fn load(store: &Store) -> Self {
        match store.load::<Config>(CONFIG_FILE) {
            Ok(config) => config.unwrap_or_default(),
            Err(error) => {
                crate::xbox::log::write(format!("config: {error}; using defaults"));
                Self::default()
            }
        }
    }

    pub fn download_dir(&self, fallback: Option<PathBuf>) -> PathBuf {
        self.download_directory
            .as_ref()
            .map(PathBuf::from)
            .or(fallback)
            .unwrap_or_else(std::env::temp_dir)
    }
}
