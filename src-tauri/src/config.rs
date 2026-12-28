//! User settings (config.json, 0600).

use crate::drives::Drives;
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
    /// The settings couldn't be read, so nobody knows where backups belong until the user chooses.
    pub folders_lost: bool,
    /// Closing the window keeps Greenroom running with a tray icon.
    pub background: bool,
    /// Someone signed out, so their cookies have to be gone before anyone signs in.
    pub browsing_data_left: bool,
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
                Self {
                    folders_lost: true,
                    ..Self::default()
                }
            }
        };
        match store.load::<Option<String>>(BACKUP_FOLDER_FILE) {
            Ok(Some(folder)) => config.backup_directory = folder,
            Ok(None) if config.backup_directory.is_some() => {
                if store.save(BACKUP_FOLDER_FILE, &config.backup_directory).is_err() {
                    log::write("backup folder migration failed");
                }
            }
            // An unreadable choice must not send backups somewhere else.
            Err(_) => {
                log::write("backup folder settings unreadable");
                config.backup_directory = None;
                config.folders_lost = true;
            }
            _ => {}
        }
        config
    }

    /// The folder that the user chose for backups, or for their own downloads.
    fn chosen(&self, backup: bool) -> Option<&String> {
        let own = self.backup_directory.as_ref().filter(|_| backup);
        own.or(self.download_directory.as_ref())
    }

    /// Where backups, or the user's own downloads, are saved. `downloads` is the default.
    fn capture_dir(&self, backup: bool, downloads: &Path) -> PathBuf {
        self.chosen(backup)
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
    drives: Drives,
}

impl SharedConfig {
    pub fn load(store: Store, downloads: PathBuf) -> Self {
        let config = Mutex::new(Config::load(&store));
        Self {
            drives: Drives::load(store.clone()),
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
        let config = self.lock();
        if backup && config.folders_lost && config.backup_directory.is_none() {
            return Err(Error::msg(
                "Choose a backup folder again before resuming backups.",
            ));
        }
        Ok(config.capture_dir(backup, &self.downloads))
    }

    /// Saves the folder for backups or for the user's own downloads. None goes back to the default.
    /// Returns whether backups are affected.
    pub fn choose_folder(&self, backup: bool, folder: Option<&Path>) -> Result<bool> {
        // The drive may take a while to answer, so nothing else waits for this.
        match folder {
            Some(folder) => self.drives.accept(folder)?,
            None if !backup || self.get().chosen(false).is_none() => self.accept_default()?,
            None => {}
        }
        let name = folder.map(|folder| folder.to_string_lossy().into_owned());
        let mut slot = self.lock();
        let mut config = slot.clone();
        if backup {
            // This file decides, so the choice is made as soon as it is written.
            self.store.save(BACKUP_FOLDER_FILE, &name)?;
            config.backup_directory = name;
            config.folders_lost = false;
            if self.store.save(CONFIG_FILE, &config).is_err() {
                log::write("backup folder: could not update config.json");
            }
        } else {
            config.download_directory = name;
            // This doesn't answer where backups belong. That may be readable again, though.
            if let Ok(saved) = self.store.load::<Option<String>>(BACKUP_FOLDER_FILE) {
                config.backup_directory = saved.unwrap_or(config.backup_directory);
                config.folders_lost = false;
            }
            self.store.save(CONFIG_FILE, &config)?;
        }
        let affected = backup || slot.folders_lost || config.backup_directory.is_none();
        *slot = config;
        Ok(affected)
    }

    /// The user turns on backups, right below the folder that Settings shows. If they never chose
    /// one, that is the system's own folder, and its drive has to be recognized from now on.
    pub fn confirm_backup_folder(&self) -> Result<()> {
        if self.get().chosen(true).is_some() {
            return Ok(());
        }
        self.accept_default()
    }

    /// The user wants the system's own folder. The first time, its drive is the right one.
    fn accept_default(&self) -> Result<()> {
        if self.drives.knows(&self.downloads) {
            return Ok(());
        }
        self.drives.accept(&self.downloads)
    }

    /// Whether backups, or the user's own downloads, can be saved in this folder now. Its drive may
    /// take a while to answer.
    pub fn available(&self, folder: &Path, backup: bool) -> bool {
        // What the user downloads goes to the system's own folder on any drive, like in other
        // programs. Backups go on without them, so they need the right one.
        let default = folder == self.downloads && self.get().chosen(false).is_none();
        self.drives.available(folder, default && !backup)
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

    #[test]
    fn a_folder_is_chosen_completely_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("data"));
        let config = SharedConfig::load(store.clone(), dir.path().join("downloads"));
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        let saved = |config: &SharedConfig| (config.folder(true).unwrap(), config.folder(false).unwrap());
        config.choose_folder(false, Some(&old)).unwrap();
        config.choose_folder(true, Some(&old)).unwrap();
        // Neither file can be written any more, one after the other.
        let block = |file| {
            let _ = std::fs::remove_file(store.path(file));
            std::fs::create_dir(store.path(file)).unwrap();
        };
        block(CONFIG_FILE);
        assert!(config.choose_folder(false, Some(&new)).is_err());
        assert_eq!(saved(&config), (old.clone(), old.clone()));
        config.choose_folder(true, Some(&new)).unwrap();
        assert_eq!(saved(&config), (new.clone(), old.clone()));
        assert_eq!(config.get().backup_directory, Some(new.to_string_lossy().into()));
        let restarted = SharedConfig::load(store.clone(), dir.path().join("downloads"));
        assert_eq!(restarted.folder(true).unwrap(), new);
        block(BACKUP_FOLDER_FILE);
        assert!(config.choose_folder(true, None).is_err());
        assert_eq!(saved(&config), (new, old));
    }

    #[test]
    fn the_download_folder_only_matters_to_backups_without_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let config = SharedConfig::load(Store::new(dir.path().join("data")), dir.path().into());
        let folder = dir.path().join("folder");
        assert_eq!(config.choose_folder(false, Some(&folder)), Ok(true));
        assert_eq!(config.choose_folder(true, Some(&folder)), Ok(true));
        assert_eq!(config.choose_folder(false, None), Ok(false));
        assert_eq!(config.choose_folder(true, None), Ok(true));
        assert_eq!(config.choose_folder(false, Some(&folder)), Ok(true));
    }

    #[test]
    fn lost_settings_do_not_send_backups_somewhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("data"));
        store.ensure_dir().unwrap();
        let load = || SharedConfig::load(store.clone(), dir.path().join("downloads"));
        std::fs::write(store.path(CONFIG_FILE), b"{broken").unwrap();
        // Other settings can still be changed, which writes a readable file again.
        load().update(|config| config.background = true).unwrap();
        for config in [load(), load()] {
            assert!(config.folder(true).is_err() && config.folder(false).is_ok());
        }
        // Going back to the download folder is a choice, too.
        load().choose_folder(true, None).unwrap();
        assert_eq!(load().folder(true).unwrap(), dir.path().join("downloads"));
        // A backup folder of its own was saved separately.
        load()
            .choose_folder(true, Some(&dir.path().join("backup")))
            .unwrap();
        std::fs::write(store.path(CONFIG_FILE), b"{broken").unwrap();
        assert_eq!(load().folder(true).unwrap(), dir.path().join("backup"));
        // If that is what can't be read, another download folder doesn't replace it.
        std::fs::write(store.path(BACKUP_FOLDER_FILE), b"{broken").unwrap();
        let config = load();
        config.choose_folder(false, Some(dir.path())).unwrap();
        assert!(config.folder(true).is_err() && load().folder(true).is_err());
        config.choose_folder(true, None).unwrap();
        assert_eq!(load().folder(true).unwrap(), dir.path());
    }

    #[test]
    fn a_backup_folder_that_can_be_read_again_is_used_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("data"));
        let load = || SharedConfig::load(store.clone(), dir.path().join("downloads"));
        let [backup, manual] = ["backup", "manual"].map(|name| dir.path().join(name));
        load().choose_folder(true, Some(&backup)).unwrap();
        let saved = std::fs::read(store.path(BACKUP_FOLDER_FILE)).unwrap();
        std::fs::write(store.path(BACKUP_FOLDER_FILE), b"{broken").unwrap();
        let config = load();
        assert!(config.folder(true).is_err());
        std::fs::write(store.path(BACKUP_FOLDER_FILE), saved).unwrap();
        assert_eq!(config.choose_folder(false, Some(&manual)), Ok(true));
        for config in [config, load()] {
            assert_eq!(config.folder(true).unwrap(), backup);
            assert_eq!(config.folder(false).unwrap(), manual);
        }
    }

    /// Every folder is on another drive than the app data.
    fn on_other_drives(store: &Store, downloads: &Path) -> SharedConfig {
        SharedConfig {
            drives: Drives::elsewhere(store.clone()),
            ..SharedConfig::load(store.clone(), downloads.into())
        }
    }

    #[test]
    fn a_folder_that_cannot_be_used_is_not_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let [old, downloads, new] = ["old", "downloads", "new"].map(|name| dir.path().join(name));
        let config = on_other_drives(&Store::new(dir.path().join("data")), &downloads);
        std::fs::create_dir(&old).unwrap();
        config.choose_folder(true, Some(&old)).unwrap();
        // Their drives just disappeared.
        for backup in [true, false] {
            assert!(config.choose_folder(backup, Some(&new)).is_err());
            assert!(config.choose_folder(backup, None).is_err());
        }
        assert_eq!(config.folder(true).unwrap(), old);
        assert_eq!(config.folder(false).unwrap(), downloads);
    }

    #[test]
    fn backups_need_a_drive_that_can_be_recognized() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("downloads");
        let swap = || {
            let _ = std::fs::remove_dir_all(&downloads);
            std::fs::create_dir(&downloads).unwrap();
        };
        swap();
        let config = on_other_drives(&Store::new(dir.path().join("data")), &downloads);
        let available = |backup| config.available(&downloads, backup);
        assert!(
            available(false),
            "the system's own folder is fine for the user's downloads"
        );
        assert!(!available(true));
        config.confirm_backup_folder().unwrap();
        assert!(available(true));
        swap();
        config.confirm_backup_folder().unwrap();
        config.choose_folder(true, None).unwrap();
        assert!(
            !available(true) && !available(false),
            "another drive in its place"
        );
        config.choose_folder(false, Some(&downloads)).unwrap();
        assert!(available(true) && available(false));
        // Now it is the user's choice, even though it is the same folder.
        swap();
        config.confirm_backup_folder().unwrap();
        assert!(!available(true) && !available(false));
    }

    #[test]
    fn a_folder_that_an_older_version_used_on_another_drive_is_chosen_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("data"));
        let downloads = dir.path().join("downloads");
        std::fs::create_dir(&downloads).unwrap();
        // Also if it is the system's own folder.
        store
            .save(CONFIG_FILE, &serde_json::json!({"downloadDirectory": downloads}))
            .unwrap();
        let config = on_other_drives(&store, &downloads);
        config.confirm_backup_folder().unwrap();
        for backup in [true, false] {
            assert!(!config.available(&downloads, backup));
        }
        config.choose_folder(false, None).unwrap();
        for backup in [true, false] {
            assert!(config.available(&downloads, backup));
        }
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
