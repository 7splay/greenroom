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

type Marks = BTreeMap<String, Uuid>;

pub struct Drives {
    store: Store,
    /// The marks of capture folders on other drives than the app data. None if they can't be read:
    /// then nobody knows which drive belongs where until the user chooses a folder.
    marks: Mutex<Option<Marks>>,
    /// Held while the marks change, so parallel downloads don't replace each other's.
    marking: Mutex<()>,
}

impl Drives {
    pub fn load(store: Store) -> Self {
        let marks = match store.load(DRIVES_FILE) {
            Ok(marks) => Some(marks.unwrap_or_default()),
            Err(error) => {
                log::write(format!("drives: {error}"));
                None
            }
        };
        Self {
            marks: Mutex::new(marks),
            marking: Mutex::default(),
            store,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Marks>> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn marking(&self) -> MutexGuard<'_, ()> {
        self.marking.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether captures can be saved in this folder now. Its drive may take a while to answer.
    pub fn available(&self, folder: &Path) -> bool {
        let Some(marks) = self.lock().clone() else {
            return false;
        };
        if let Some(mark) = marks.get(&name(folder)) {
            return read_mark(folder) == Some(*mark);
        }
        match drive_of(folder, self.store.dir()) {
            Drive::Own => folder_available(folder),
            Drive::Other => folder_available(folder) && self.mark(folder),
            Drive::Missing => false,
        }
    }

    /// The user chose this folder, so the drive that is there now is the right one. None means the
    /// default folder.
    pub fn accept(&self, folder: Option<&Path>) {
        let marking = self.marking();
        let mut marks = self.lock().clone().unwrap_or_default();
        if let Some(folder) = folder {
            marks.remove(&name(folder));
        }
        self.save(marks);
        drop(marking);
        if let Some(folder) = folder.filter(|folder| drive_of(folder, self.store.dir()) != Drive::Own) {
            self.mark(folder);
        }
    }

    /// Makes sure that this folder can be recognized later, also after a restart.
    fn mark(&self, folder: &Path) -> bool {
        let _marking = self.marking();
        let Some(mut marks) = self.lock().clone() else {
            return false;
        };
        if let Some(mark) = marks.get(&name(folder)) {
            return read_mark(folder) == Some(*mark);
        }
        match read_mark(folder).map_or_else(|| write_mark(folder), Ok) {
            Ok(mark) => {
                marks.insert(name(folder), mark);
                self.save(marks)
            }
            Err(error) => {
                log::write(format!("drives: could not mark a folder ({error})"));
                false
            }
        }
    }

    /// Nothing changes unless it can be saved.
    fn save(&self, marks: Marks) -> bool {
        let mut slot = self.lock();
        if slot.as_ref() != Some(&marks) {
            if let Err(error) = self.store.save(DRIVES_FILE, &marks) {
                log::write(format!("drives: could not save ({error})"));
                return false;
            }
            *slot = Some(marks);
        }
        true
    }
}

fn name(folder: &Path) -> String {
    folder.to_string_lossy().into_owned()
}

fn read_mark(folder: &Path) -> Option<Uuid> {
    let text = std::fs::read_to_string(folder.join(MARK)).ok()?;
    text.trim().parse().ok()
}

fn write_mark(folder: &Path) -> std::io::Result<Uuid> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(MARK);
    if is_blank(&path) {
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

/// A drive that was pulled out too early can leave a mark without content. Anything else in its
/// place belongs to another program.
fn is_blank(path: &Path) -> bool {
    let small = path
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() < 100);
    small && std::fs::read(path).is_ok_and(|bytes| bytes.iter().all(|byte| matches!(byte, 0 | b'\n')))
}

/// Whether a folder exists or can be created. Its parent has to be there already: without the
/// drive it is missing too or, like `/Volumes`, can't be changed.
pub fn folder_available(folder: &Path) -> bool {
    let creatable = |parent| tempfile::tempdir_in(parent).is_ok();
    folder.is_dir() || folder.parent().is_some_and(creatable)
}

#[derive(Debug, PartialEq)]
enum Drive {
    /// The one with the app data.
    Own,
    Other,
    /// This is a place for other drives, but there isn't one.
    Missing,
}

/// Which drive a folder is on, or would be created on.
fn drive_of(folder: &Path, app_data: &Path) -> Drive {
    let for_drives = |path: &Path| {
        let places = ["/Volumes", "/media", "/mnt", "/run/media"];
        places.iter().any(|place| path.starts_with(place))
    };
    if !same_drive(folder, app_data) {
        Drive::Other
    } else if for_drives(folder) && !for_drives(app_data) {
        Drive::Missing
    } else {
        Drive::Own
    }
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
        assert_eq!(*drives.lock(), Some(Marks::new()));
        assert!(!folder.exists());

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
        drives.accept(Some(&folder));
        assert!(drives.available(&folder));
        assert!(drives.mark(&folder), "a blank mark is replaced");
        let mark = read_mark(&folder);
        assert!(mark.is_some());
        drives.accept(Some(&folder));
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
            let marks = drives.lock().clone().unwrap();
            assert_eq!(marks.get(&name(&folder)).copied(), read_mark(&folder));
        }
    }

    #[test]
    fn a_file_of_another_program_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let drives = Drives::load(Store::new(dir.path().join("data")));
        for (left, replaced) in [("", true), ("\0\0\0", true), ("someone else's", false)] {
            let folder = tempfile::tempdir_in(dir.path()).unwrap();
            let path = folder.path().join(MARK);
            std::fs::write(&path, left).unwrap();
            assert_eq!(drives.mark(folder.path()), replaced, "{left:?}");
            assert_eq!(read_mark(folder.path()).is_some(), replaced);
            assert!(replaced || std::fs::read_to_string(&path).unwrap() == left);
        }
    }

    #[test]
    fn nothing_is_saved_while_nobody_knows_which_drive_belongs_where() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, store) = (dir.path().join("clips"), Store::new(dir.path().join("data")));
        store.ensure_dir().unwrap();
        // A mark that can't be remembered would be unknown after a restart.
        std::fs::create_dir(store.path(DRIVES_FILE)).unwrap();
        let drives = Drives::load(store.clone());
        assert!(!drives.available(&folder) && !drives.mark(&folder));
        drives.accept(Some(&folder));
        assert!(!drives.available(&folder));
        std::fs::remove_dir(store.path(DRIVES_FILE)).unwrap();
        std::fs::write(store.path(DRIVES_FILE), "{broken").unwrap();
        let load = || Drives::load(store.clone());
        assert!(!load().available(&folder));
        // Going back to the default is a choice, too.
        for chosen in [Some(folder.as_path()), None] {
            std::fs::write(store.path(DRIVES_FILE), "{broken").unwrap();
            let drives = load();
            drives.accept(chosen);
            assert!(drives.available(&folder) && load().available(&folder));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_place_for_drives_is_not_used_without_one() {
        let drive = |folder, app_data| drive_of(Path::new(folder), Path::new(app_data));
        assert_eq!(drive("/media/not/there/clips", "/"), Drive::Missing);
        // Someone keeps everything on such a drive.
        assert_eq!(drive("/media/not/there/clips", "/media/not"), Drive::Own);
        assert_eq!(drive("/not/there/clips", "/"), Drive::Own);
        assert_eq!(drive("/dev/not/there", "/"), Drive::Other);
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
