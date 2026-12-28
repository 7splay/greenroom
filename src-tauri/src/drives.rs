//! Keeps captures on the right drive.
//!
//! When a drive is disconnected, the path of a folder on it can suddenly mean something else: an
//! empty mount point, or another drive that got the same name or letter. Captures saved there would
//! be out of reach once the drive is back, or in someone else's hands. So Greenroom leaves a small
//! hidden file in such a folder and from then on only saves there while that file is present.

use crate::xbox::log;
use crate::xbox::storage::Store;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

/// Not part of config.json, because older builds drop settings they don't know.
const DRIVES_FILE: &str = "drives.json";
const MARK: &str = ".greenroom";

pub struct Drives {
    store: Store,
    /// The marks of capture folders on other drives than the app data.
    marks: Mutex<BTreeMap<String, Uuid>>,
    /// Held while a folder gets its mark, so parallel downloads don't replace each other's.
    marking: Mutex<()>,
}

impl Drives {
    pub fn load(store: Store) -> Self {
        let marks = store.load(DRIVES_FILE).unwrap_or_else(|error| {
            log::write(format!("drives: {error}"));
            None
        });
        Self {
            marks: Mutex::new(marks.unwrap_or_default()),
            marking: Mutex::default(),
            store,
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Uuid>> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn known(&self, folder: &Path) -> Option<Uuid> {
        self.lock().get(folder.to_string_lossy().as_ref()).copied()
    }

    /// Whether captures can be saved in this folder now. Its drive may take a while to answer.
    pub fn available(&self, folder: &Path) -> bool {
        match self.known(folder) {
            Some(mark) => read_mark(folder) == Some(mark),
            None if same_drive(folder, self.store.dir()) => folder_available(folder),
            None => folder_available(folder) && self.mark(folder),
        }
    }

    /// The user chose this folder, so the drive that is there now is the right one.
    pub fn accept(&self, folder: &Path) {
        self.remember(folder, None);
        self.available(folder);
    }

    /// Makes sure that this folder can be recognized later.
    fn mark(&self, folder: &Path) -> bool {
        let _marking = self.marking.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mark) = self.known(folder) {
            return read_mark(folder) == Some(mark);
        }
        match read_mark(folder).map_or_else(|| write_mark(folder), Ok) {
            Ok(mark) => {
                self.remember(folder, Some(mark));
                true
            }
            Err(error) => {
                log::write(format!("drives: could not mark a folder ({error})"));
                false
            }
        }
    }

    fn remember(&self, folder: &Path, mark: Option<Uuid>) {
        let folder = folder.to_string_lossy().into_owned();
        let mut marks = self.lock();
        let old = match mark {
            Some(mark) => marks.insert(folder, mark),
            None => marks.remove(&folder),
        };
        if old != mark {
            if let Err(error) = self.store.save(DRIVES_FILE, &*marks) {
                log::write(format!("drives: could not save ({error})"));
            }
        }
    }
}

fn read_mark(folder: &Path) -> Option<Uuid> {
    let text = std::fs::read_to_string(folder.join(MARK)).ok()?;
    text.trim().parse().ok()
}

fn write_mark(folder: &Path) -> std::io::Result<Uuid> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(MARK);
    // Left over from a drive that was pulled out too early. Never write through a link.
    if path.symlink_metadata().is_ok() {
        std::fs::remove_file(&path)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 2;
        options.attributes(FILE_ATTRIBUTE_HIDDEN);
    }
    let mark = Uuid::new_v4();
    writeln!(options.open(path)?, "{mark}")?;
    Ok(mark)
}

/// Whether a folder exists or can be created. Its parent has to be there already: without the
/// drive it is missing too or, like `/Volumes`, can't be changed.
pub fn folder_available(folder: &Path) -> bool {
    let creatable = |parent| tempfile::tempdir_in(parent).is_ok();
    folder.is_dir() || folder.parent().is_some_and(creatable)
}

/// Compares where the folders are, or would be created.
fn same_drive(one: &Path, other: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let drive = |path: &Path| {
            path.ancestors()
                .find_map(|path| Some(path.metadata().ok()?.dev()))
        };
        drive(one) == drive(other)
    }
    // On Windows, a path begins with the drive's letter or the name of the network share.
    #[cfg(not(unix))]
    {
        one.components().next() == other.components().next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_is_created_but_a_missing_drive_is_not() {
        let dir = tempfile::tempdir().unwrap();
        assert!(folder_available(dir.path()));
        assert!(folder_available(&dir.path().join("new")));
        assert!(!folder_available(&dir.path().join("drive/captures")));
    }

    #[test]
    fn recognizes_the_drive_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let load = || Drives::load(Store::new(dir.path().join("data")));
        let (drive, unplugged) = (dir.path().join("drive"), dir.path().join("unplugged"));
        let folder = drive.join("clips");
        std::fs::create_dir(&drive).unwrap();
        let drives = load();
        assert!(drives.available(&folder), "it can be created");
        assert!(drives.lock().is_empty() && !folder.exists());

        // From now on it counts as a folder on another drive.
        assert!(drives.mark(&folder));
        assert!(drives.available(&folder) && load().available(&folder));
        std::fs::rename(&drive, &unplugged).unwrap();
        assert!(!drives.available(&folder));
        std::fs::create_dir(&drive).unwrap();
        assert!(!drives.available(&folder), "an empty mount point");
        std::fs::create_dir(&folder).unwrap();
        assert!(!drives.available(&folder), "another drive");
        write_mark(&folder).unwrap();
        assert!(!drives.available(&folder), "another drive that was used, too");
        std::fs::remove_dir_all(&drive).unwrap();
        std::fs::rename(&unplugged, &drive).unwrap();
        assert!(drives.available(&folder));

        // Without its mark, only the user can tell that it is the right folder.
        std::fs::write(folder.join(MARK), "").unwrap();
        assert!(!drives.available(&folder));
        drives.accept(&folder);
        assert!(drives.available(&folder));
        assert!(drives.mark(&folder), "a broken mark is replaced");
        let mark = read_mark(&folder);
        assert!(mark.is_some());
        drives.accept(&folder);
        assert!(
            drives.mark(&folder) && read_mark(&folder) == mark,
            "a good one stays"
        );
    }

    #[test]
    fn parallel_downloads_agree_on_one_mark() {
        let dir = tempfile::tempdir().unwrap();
        for round in 0..20 {
            let drives = Drives::load(Store::new(dir.path().join("data")));
            let folder = dir.path().join(round.to_string());
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| assert!(drives.mark(&folder)));
                }
            });
            assert_eq!(drives.known(&folder), read_mark(&folder));
        }
    }

    #[cfg(unix)]
    #[test]
    fn knows_other_drives() {
        let dir = tempfile::tempdir().unwrap();
        assert!(same_drive(&dir.path().join("not/created/yet"), dir.path()));
        assert!(!same_drive(Path::new("/dev/not/created/yet"), dir.path()));
    }

    #[cfg(windows)]
    #[test]
    fn knows_other_drives() {
        let same = |one, other| same_drive(Path::new(one), Path::new(other));
        assert!(same(r"C:\Users\me\Videos", r"c:\Users\me\AppData"));
        assert!(!same(r"E:\Clips", r"C:\Users\me\AppData"));
        assert!(!same(r"\\server\share\clips", r"C:\Users\me\AppData"));
    }
}
