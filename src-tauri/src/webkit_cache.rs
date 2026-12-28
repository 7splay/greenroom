//! On Linux, WebKitGTK can keep a disk cache of the UI under the app data/cache dirs.
//! After an upgrade that serves new hashed assets, that cache can show a broken or stale UI.
//! We wipe only known WebKit cache folder names when the app version changes.

use crate::config::{Config, CONFIG_FILE};
use crate::xbox::log;
use crate::xbox::storage::Store;
use std::fs;
use std::path::Path;

/// Directory names WebKitGTK / Wry have been seen to use for HTTP disk cache.
const CACHE_DIR_NAMES: &[&str] = &[
    "WebKitCache",
    "webkitgtk",
    "WebKitNetworkCache",
    "GPUCache",
    "Code Cache",
];

/// If `version` differs from the last run, delete known webview cache folders under each root.
/// Tokens, device key and config are never touched (they live as files, not these dirs).
/// Returns whether this is the first run of `version`.
pub fn clear_on_upgrade(store: &Store, version: &str, extra_roots: &[&Path]) -> bool {
    let mut config = Config::load(store);
    if config.ui_version.as_deref() == Some(version) {
        return false;
    }
    let mut roots: Vec<&Path> = vec![store.dir()];
    roots.extend(extra_roots.iter().copied());
    let mut removed = 0usize;
    for root in roots {
        removed += clear_under(root);
    }
    if removed > 0 {
        log::write(format!(
            "webview cache: cleared {removed} folder(s) after upgrade to {version}"
        ));
    }
    config.ui_version = Some(version.to_string());
    if let Err(error) = store.save(CONFIG_FILE, &config) {
        log::write(format!("webview cache: could not save uiVersion ({error})"));
    }
    true
}

fn clear_under(root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !path.is_dir() || !CACHE_DIR_NAMES.iter().any(|n| name.eq_ignore_ascii_case(n)) {
            continue;
        }
        match fs::remove_dir_all(&path) {
            Ok(()) => removed += 1,
            Err(error) => log::write(format!("webview cache: failed to remove {name}: {error}")),
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clears_only_named_cache_dirs_and_records_version() {
        let dir = crate::xbox::storage::temp_dir("webkit-cache");
        let store = Store::new(&dir);
        fs::create_dir_all(dir.join("WebKitCache")).unwrap();
        fs::create_dir_all(dir.join("webkitgtk")).unwrap();
        fs::write(dir.join("tokens.json"), b"{}").unwrap();
        fs::create_dir_all(dir.join("keep-me")).unwrap();

        assert!(clear_on_upgrade(&store, "0.1.0", &[]));
        assert!(!dir.join("WebKitCache").exists());
        assert!(!dir.join("webkitgtk").exists());
        assert!(dir.join("tokens.json").exists());
        assert!(dir.join("keep-me").exists());

        let config = Config::load(&store);
        assert_eq!(config.ui_version.as_deref(), Some("0.1.0"));

        fs::create_dir_all(dir.join("WebKitCache")).unwrap();
        assert!(!clear_on_upgrade(&store, "0.1.0", &[]));
        // Same version: leave the new cache alone.
        assert!(dir.join("WebKitCache").exists());
    }
}
