//! User settings (config.json, 0600).

use crate::downloads;
use crate::xbox::storage::Store;
use crate::xbox::{log, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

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
    /// Mount points of the drives that hold capture folders, by folder. Without its drive, a mount
    /// point can look like an ordinary, empty folder.
    pub drives: BTreeMap<String, String>,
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
                log::write(format!("config: {error}; using defaults"));
                Self::default()
            }
        };
        match store.load::<Option<String>>(BACKUP_FOLDER_FILE) {
            Ok(Some(folder)) => config.backup_directory = folder,
            Ok(None) if config.backup_directory.is_some() => {
                if store.save(BACKUP_FOLDER_FILE, &config.backup_directory).is_err() {
                    log::write("backup folder migration failed");
                }
            }
            Err(_) => log::write("backup folder settings unreadable"),
            _ => {}
        }
        config
    }

    /// Where backups, or the user's own downloads, are saved. `downloads` is the default.
    fn capture_dir(&self, backup: bool, downloads: &Path) -> PathBuf {
        let chosen = self.backup_directory.as_ref().filter(|_| backup);
        chosen
            .or(self.download_directory.as_ref())
            .map_or_else(|| downloads.to_owned(), PathBuf::from)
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

/// The settings in use, shared by the window's commands and the download worker.
pub struct SharedConfig {
    store: Store,
    /// Where captures go until the user chooses a folder.
    downloads: PathBuf,
    config: Mutex<Config>,
}

impl SharedConfig {
    pub fn load(store: Store, downloads: PathBuf) -> Self {
        let config = Mutex::new(Config::load(&store));
        Self {
            store,
            downloads,
            config,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Config> {
        self.config.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self) -> Config {
        self.lock().clone()
    }

    /// Changes settings in place, so nothing else that changes at the same time is lost.
    pub fn update(&self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let mut slot = self.lock();
        let mut config = slot.clone();
        change(&mut config);
        self.store.save(CONFIG_FILE, &config)?;
        *slot = config;
        Ok(())
    }

    /// Where backups, or the user's own downloads, are saved.
    pub fn folder(&self, backup: bool) -> Result<PathBuf> {
        let mut config = self.get();
        if backup {
            // An unreadable choice must not send backups somewhere else.
            let chosen = self
                .store
                .load::<Option<String>>(BACKUP_FOLDER_FILE)
                .map_err(|_| Error::msg("Choose a backup folder again before resuming backups."))?;
            if let Some(folder) = chosen {
                config.backup_directory = folder;
            }
        }
        Ok(config.capture_dir(backup, &self.downloads))
    }

    /// Saves the folder for backups or for the user's own downloads. None goes back to the default.
    pub fn choose_folder(&self, backup: bool, folder: Option<&Path>) -> Result<()> {
        let name = folder.map(|folder| folder.to_string_lossy().into_owned());
        if backup {
            let mut slot = self.lock();
            self.store.save(BACKUP_FOLDER_FILE, &name)?;
            slot.backup_directory = name;
        } else {
            self.update(|config| config.download_directory = name)?;
        }
        if let Some(folder) = folder {
            // Its drive is connected, or it couldn't have been chosen.
            self.remember_drive(folder, self.other_drive(folder).as_deref());
        }
        Ok(())
    }

    /// Whether captures can be saved in this folder now. Its drive may take a while to answer.
    pub fn available(&self, folder: &Path) -> bool {
        let drive = self.other_drive(folder);
        let expected = self.lock().drives.get(folder.to_string_lossy().as_ref()).cloned();
        // Captures saved in an empty mount point would be out of reach once its drive is back.
        let connected = expected.as_ref().is_none_or(|expected| {
            let drive = drive.as_ref();
            drive.is_some_and(|drive| drive.starts_with(expected))
        });
        let available = connected && downloads::folder_available(folder);
        if available && expected.is_none() {
            self.remember_drive(folder, drive.as_deref());
        }
        available
    }

    /// Where the drive of this folder is mounted, unless these settings are on the same one.
    fn other_drive(&self, folder: &Path) -> Option<PathBuf> {
        let drive = downloads::mount_point(folder)?;
        let own = downloads::mount_point(self.store.dir());
        (own.as_ref() != Some(&drive)).then_some(drive)
    }

    fn remember_drive(&self, folder: &Path, drive: Option<&Path>) {
        let folder = folder.to_string_lossy().into_owned();
        let drive = drive.and_then(Path::to_str).map(str::to_owned);
        if self.lock().drives.get(&folder) == drive.as_ref() {
            return;
        }
        let saved = self.update(|config| {
            match drive {
                Some(drive) => config.drives.insert(folder, drive),
                None => config.drives.remove(&folder),
            };
        });
        if let Err(error) = saved {
            log::write(format!("settings: could not remember a drive ({error})"));
        }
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
        let folder = || Config::load(&store).capture_dir(true, Path::new("downloads"));
        assert_eq!(folder(), PathBuf::from("archive"));
        store.save(BACKUP_FOLDER_FILE, &None::<String>).unwrap();
        assert_eq!(folder(), PathBuf::from("manual"));
    }

    #[test]
    fn backup_folder_follows_downloads_until_overridden() {
        let mut config = Config::default();
        let folder = |config: &Config, backup| config.capture_dir(backup, Path::new("downloads"));
        assert_eq!(folder(&config, true), PathBuf::from("downloads"));
        config.download_directory = Some("manual".into());
        assert_eq!(folder(&config, true), PathBuf::from("manual"));
        config.backup_directory = Some("archive".into());
        assert_eq!(folder(&config, true), PathBuf::from("archive"));
        assert_eq!(folder(&config, false), PathBuf::from("manual"));
    }

    #[test]
    fn folders_are_shared_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("data"));
        let load = || SharedConfig::load(store.clone(), dir.path().join("downloads"));
        let config = load();
        config
            .choose_folder(true, Some(&dir.path().join("backup")))
            .unwrap();
        config.update(|config| config.background = true).unwrap();
        for config in [config, load()] {
            assert_eq!(config.folder(true).unwrap(), dir.path().join("backup"));
            assert_eq!(config.folder(false).unwrap(), dir.path().join("downloads"));
            assert!(config.get().background);
        }
        std::fs::write(store.path(BACKUP_FOLDER_FILE), b"{broken").unwrap();
        assert!(load().folder(true).is_err(), "never guess where backups go");
        assert!(load().folder(false).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_mount_point_without_its_drive_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("data"));
        store.ensure_dir().unwrap();
        let config = SharedConfig::load(store, dir.path().join("downloads"));
        // Like a drive that is mounted in the home folder. Here, only its empty mount point exists.
        let mount = dir.path().join("mount");
        std::fs::create_dir(&mount).unwrap();
        let folder = mount.join("clips");
        assert!(config.available(&folder), "an ordinary folder");
        assert!(config.get().drives.is_empty());
        config.remember_drive(&folder, Some(&mount));
        assert!(!config.available(&folder));
        // Choosing it again means that it is right as it is.
        config.choose_folder(true, Some(&folder)).unwrap();
        assert!(config.available(&folder));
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
