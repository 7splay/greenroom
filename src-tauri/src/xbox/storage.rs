//! Private files (tokens, device key, config, pictures) in the app-data directory.
//!
//! Plain files with 0600 permissions inside a 0700 directory. No OS keychain or keyring is used.

use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn ensure_dir(&self) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        restrict(&self.dir, 0o700)
    }

    /// A private folder in this one.
    pub fn folder(&self, name: &str) -> Self {
        Self::new(self.dir.join(name))
    }

    pub fn save<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
        self.write(name, &bytes)
    }

    /// Atomic write: private temporary file, then rename over the target.
    pub fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.ensure_dir()?;
        let temporary = self.dir.join(format!(".{name}.{}.tmp", std::process::id()));
        {
            let mut file = private_file(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        let target = self.path(name);
        fs::rename(&temporary, &target).inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })?;
        restrict(&target, 0o600)
    }

    /// `Ok(None)` when the file doesn't exist; `Err` when it exists but can't be read or parsed.
    pub fn load<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, String> {
        let target = self.path(name);
        let meta = match fs::symlink_metadata(&target) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if !meta.is_file() {
            return Err(format!("{name} is not a regular file"));
        }
        let _ = restrict(&target, 0o600);
        let bytes = fs::read(&target).map_err(|e| e.to_string())?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{name} is unreadable ({})", e.classify_name()))
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        match fs::remove_file(self.path(name)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

trait ClassifyName {
    fn classify_name(&self) -> &'static str;
}

impl ClassifyName for serde_json::Error {
    fn classify_name(&self) -> &'static str {
        match self.classify() {
            serde_json::error::Category::Io => "io",
            serde_json::error::Category::Syntax => "syntax",
            serde_json::error::Category::Data => "data",
            serde_json::error::Category::Eof => "eof",
        }
    }
}

/// Create (or truncate) a file readable only by the current user.
pub fn private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    restrict(path, 0o600)?;
    Ok(file)
}

#[cfg(unix)]
pub fn restrict(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
pub fn restrict(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
pub(crate) fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "greenroom-test-{label}-{}",
        super::signing::random_token(6)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Sample {
        value: String,
    }

    #[test]
    fn save_load_remove_round_trip() {
        let store = Store::new(temp_dir("store").join("nested"));
        assert_eq!(store.load::<Sample>("x.json").unwrap(), None);
        store.save("x.json", &Sample { value: "a".into() }).unwrap();
        assert_eq!(
            store.load::<Sample>("x.json").unwrap(),
            Some(Sample { value: "a".into() })
        );
        store.save("x.json", &Sample { value: "b".into() }).unwrap();
        assert_eq!(store.load::<Sample>("x.json").unwrap().unwrap().value, "b");
        store.remove("x.json").unwrap();
        store.remove("x.json").unwrap();
        assert_eq!(store.load::<Sample>("x.json").unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let store = Store::new(temp_dir("perm"));
        store.save("t.json", &Sample { value: "s".into() }).unwrap();
        let mode = fs::metadata(store.path("t.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = fs::metadata(store.dir()).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let store = Store::new(temp_dir("bad"));
        fs::write(store.path("t.json"), b"{not json").unwrap();
        assert!(store.load::<Sample>("t.json").is_err());
    }
}
