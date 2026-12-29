//! Saves captures with or without a window: the download queue, backup checks and their schedule.
//!
//! All state sits behind one mutex. It is never held across an await or while looking at the user's
//! files, because a drive can take minutes to answer. Events are reported while it is held, so they
//! arrive in order; `report` must return quickly and never call back in here.

use crate::config::SharedConfig;
use crate::downloads::{self, blocking, Archive, Look, PendingFile, PlacedFile, Preferences};
use crate::pictures::{self, Album};
use crate::queue::{backoff, Job, Queue, Status};
use crate::saved::{self, Part};
use crate::xbox::captures::{Capture, CaptureChunk, CaptureKind, PageCursor};
use crate::xbox::service::XboxService;
use crate::xbox::storage::Store;
use crate::xbox::{log, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;

/// A check that keeps failing is only worth telling the user about after this many attempts, which
/// take about a quarter of an hour.
const QUIET_CHECKS: u32 = 5;
/// Async timers stand still while the computer sleeps, so the schedule looks at the clock this often.
const CLOCK_STEP: Duration = Duration::from_secs(30);
/// Checks normally stop at the first page without news. This often they look at every page.
const FULL_CHECK: Duration = Duration::from_secs(3600);
/// A picture is nice to have, but nobody should wait longer than this for one.
const PICTURE_WAIT: Duration = Duration::from_secs(5);

/// A wait measured by the wall clock, so it also passes while the computer sleeps.
#[derive(Clone, Copy, Debug)]
struct Timer {
    set: SystemTime,
    wait: Duration,
}

impl Timer {
    fn new(set: SystemTime, wait: Duration) -> Self {
        Self { set, wait }
    }

    fn left(self, now: SystemTime) -> Duration {
        match now.duration_since(self.set) {
            Ok(passed) => self.wait.saturating_sub(passed),
            // The clock was set back. Better early than hours late.
            Err(_) => Duration::ZERO,
        }
    }
}

/// How long downloads pause after losing the connection: 5, 10, 20… seconds, at most 5 minutes.
fn pause(drops: u32) -> Duration {
    Duration::from_secs((5 << drops.saturating_sub(1).min(6)).min(300))
}

/// What transfers need from the outside world. Tests use a fake.
pub trait Backend: Send + Sync + 'static {
    /// Session number and archive file name of the signed-in account.
    fn account(&self) -> impl Future<Output = Result<(u64, String)>> + Send;
    fn store(&self) -> &Store;
    /// Where backups, or the user's own downloads, are saved.
    fn folder(&self, automatic: bool) -> Result<PathBuf>;
    /// Whether they can be saved in this folder now. Its drive may take a while to answer.
    fn available(&self, folder: &Path, automatic: bool) -> bool;
    /// The user turns on backups, so the drive they go to has to be recognized from now on. It may
    /// take a while to answer, too.
    fn confirm_backup_folder(&self) -> Result<()>;
    /// Only answers as long as `session` is signed in.
    fn page(
        &self,
        session: u64,
        kind: CaptureKind,
        cursor: &PageCursor,
    ) -> impl Future<Output = Result<CaptureChunk>> + Send;
    /// The capture as Xbox describes it, with a link that hasn't expired.
    fn fresh(&self, item: &Capture) -> impl Future<Output = Result<Capture>> + Send;
    /// `target` says where and how to save. It is asked right before the first file is created.
    fn download(
        &self,
        item: &Capture,
        target: impl Fn() -> Result<(PathBuf, Preferences)> + Send,
        progress: impl Fn(u64, Option<u64>) + Send,
    ) -> impl Future<Output = Result<PendingFile>> + Send;
    /// The small picture that Xbox shows for a capture.
    fn thumbnail(&self, item: &Capture) -> impl Future<Output = Result<Vec<u8>>> + Send;
    /// Runs `record` unless the account changed since `session`.
    fn commit(
        &self,
        session: u64,
        record: impl FnOnce() -> Result<()> + Send,
    ) -> impl Future<Output = Result<()>> + Send;
}

/// Capture backup and history, as the UI shows them.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    /// The account's download history is loaded.
    pub ready: bool,
    /// The history can't be read: downloads work, backups don't.
    pub manual_only: bool,
    pub preferences: Preferences,
    pub checking: bool,
    /// Looking through older pages for "Download selected".
    pub collecting: bool,
    /// Downloads wait for the connection to come back.
    pub offline: bool,
    /// Unix milliseconds of the last successful check.
    pub last_check: Option<i64>,
    /// Why the last check failed.
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    Saved,
    Failed,
    SignInRequired,
}

/// A saved file and what is in it, no matter whether Xbox still has the capture.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCapture {
    pub path: PathBuf,
    /// Its links lead to the file and its small picture.
    pub item: Capture,
}

/// What changed. A new listener starts from a `Snapshot`.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    Snapshot {
        jobs: Vec<Job>,
        files: BTreeMap<String, SavedCapture>,
        status: BackupStatus,
    },
    /// Added or changed jobs.
    Jobs {
        jobs: Vec<Job>,
    },
    Progress {
        id: String,
        bytes: u64,
        total: Option<u64>,
        rate: u64,
    },
    /// Jobs that are no longer listed.
    Removed {
        ids: Vec<String>,
    },
    /// Saved files by capture; None when a file is gone.
    Files {
        files: BTreeMap<String, Option<SavedCapture>>,
    },
    Status {
        status: BackupStatus,
    },
    /// Something worth telling the user.
    Notice {
        kind: NoticeKind,
        text: String,
    },
}

/// One line about what is going on, for the tray.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    pub text: String,
    pub percent: Option<u64>,
    pub backing_up: bool,
}

/// "Download selected" across all pages.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub kind: Option<CaptureKind>,
    pub game: Option<String>,
    pub title_id: Option<String>,
    #[serde(default)]
    pub excluded: HashSet<String>,
}

impl Selection {
    fn matches(&self, item: &Capture) -> bool {
        item.state.is_none()
            && !self.excluded.contains(&item.id)
            && self.game.as_ref().is_none_or(|game| {
                *game == item.title_name || (self.title_id.is_some() && self.title_id == item.title_id)
            })
    }
}

#[derive(Default)]
struct State {
    /// Changes on sign-out, so a slow start can't bring the old account back.
    epoch: u64,
    /// Capture session of the loaded account; None while signed out.
    session: Option<u64>,
    /// Archive file of that account.
    name: String,
    archive: Arc<Archive>,
    queue: Queue,
    /// Saved files that are still on disk, as last seen.
    files: BTreeMap<String, PathBuf>,
    /// Captures whose files disappeared from the backup folder, as last seen.
    deleted: HashSet<String>,
    /// Saved captures that have a small picture.
    pictures: HashSet<String>,
    /// Those that still need one, and all that were ever in this line.
    unseen: VecDeque<Capture>,
    lined_up: HashSet<String>,
    status: BackupStatus,
    /// When the next backup check runs.
    due: Option<Timer>,
    /// When a check looks at every page again.
    full: Option<Timer>,
    /// Failed checks in a row.
    failures: u32,
    /// How many of them were Xbox's doing, and not a missing connection or drive.
    refusals: u32,
    /// Pauses downloads after a lost connection.
    hold: Option<Timer>,
    /// Pauses in a row.
    drops: u32,
    /// Xbox wants the user to sign in again. Until then nothing starts by itself.
    expired: bool,
    /// The user asked for the next check and wants to hear if it fails.
    asked: bool,
    /// What the user was told since the last successful check, so they aren't told twice.
    told: HashSet<String>,
    /// Identifies the running "Download selected" search.
    search: u64,
}

impl State {
    fn backing_up(&self) -> bool {
        self.status.ready && !self.status.manual_only && self.status.preferences.since.is_some()
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(60 * u64::from(self.status.preferences.minutes))
    }

    /// Looks at every page as soon as possible.
    fn check_soon(&mut self) {
        self.due = self
            .backing_up()
            .then(|| Timer::new(SystemTime::now(), Duration::ZERO));
        self.full = None;
        self.failures = 0;
        self.refusals = 0;
    }

    /// Brings the next check forward if it is further away than `wait`.
    fn check_within(&mut self, wait: Duration, now: SystemTime) {
        if self.due.is_some_and(|due| due.left(now) > wait) {
            self.due = Some(Timer::new(now, wait));
        }
    }

    /// Whether capture backup still has to save this capture. One that was saved before is left
    /// alone, unless the user wants files back that disappear from the backup folder.
    fn needs(&self, item: &Capture) -> bool {
        let prefs = &self.status.preferences;
        prefs.covers(item)
            && (!self.archive.files.contains_key(&item.id)
                || (prefs.restore_deleted && self.deleted.contains(&item.id)))
    }

    /// Whether a stopped backup should go on when the user asks for it, even if it can't be told
    /// right now what became of its file. Otherwise it is an ordinary download.
    fn stays_a_backup(&self, item: &Capture, folder: &Path) -> bool {
        let (prefs, archive) = (&self.status.preferences, &self.archive);
        prefs.covers(item)
            && (!archive.files.contains_key(&item.id)
                || (prefs.restore_deleted && archive.saved_in(&item.id, folder)))
    }

    fn is_new(&self, item: &Capture) -> bool {
        !self.queue.blocks(&item.id) && self.needs(item)
    }

    fn snapshot(&self) -> Event {
        let files = self.files.keys();
        Event::Snapshot {
            jobs: self.queue.jobs().to_vec(),
            files: files
                .filter_map(|id| Some((id.clone(), self.saved(id)?)))
                .collect(),
            status: self.status.clone(),
        }
    }

    /// A saved capture the way the window shows it, unless its file is gone.
    fn saved(&self, id: &str) -> Option<SavedCapture> {
        let path = self.files.get(id)?.clone();
        let mut item = self.archive.capture(id)?;
        item.media = Some(saved::address(Part::File, id));
        let picture = || saved::address(Part::Picture, id);
        item.thumbnail = self.pictures.contains(id).then(picture);
        Some(SavedCapture { path, item })
    }

    /// Puts a saved capture without a picture in line for one. Each gets one chance, because Xbox
    /// lists the same captures again and again.
    fn picture_later(&mut self, item: &Capture) {
        let possible = item.thumbnail.is_some() || item.kind == CaptureKind::Screenshot;
        if possible
            && self.files.contains_key(&item.id)
            && !self.pictures.contains(&item.id)
            && self.lined_up.insert(item.id.clone())
        {
            self.unseen.push_back(item.clone());
        }
    }

    fn overview(&self) -> Overview {
        let count = |matching: fn(&Job) -> bool| self.queue.jobs().iter().filter(|job| matching(job)).count();
        let active = count(Job::active);
        let failed = count(|job| job.status == Status::Failed);
        let text = if self.session.is_none() {
            "Signed out".into()
        } else if self.expired {
            "Sign in again to continue".into()
        } else if active > 0 && self.hold.is_some() {
            "Connection lost, trying again soon".into()
        } else if active > 0 {
            format!("Saving {}", captures(active))
        } else if self.status.manual_only {
            "Couldn't read the download history".into()
        } else if !self.backing_up() {
            "Capture backup is off".into()
        } else if self.status.problem.is_some() {
            "Last check failed, trying again soon".into()
        } else if failed > 0 {
            format!("Couldn't save {}", captures(failed))
        } else if let Some(time) = self
            .status
            .last_check
            .and_then(chrono::DateTime::from_timestamp_millis)
        {
            let time = time.with_timezone(&chrono::Local).format("%H:%M");
            format!("Checked for new captures at {time}")
        } else {
            "Checking for new captures".into()
        };
        Overview {
            text,
            percent: self
                .queue
                .percent()
                .filter(|_| self.hold.is_none() && !self.expired),
            backing_up: self.backing_up(),
        }
    }
}

fn captures(count: usize) -> String {
    format!("{count} capture{}", if count == 1 { "" } else { "s" })
}

fn millis(time: SystemTime) -> Option<i64> {
    i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

fn ids(items: &[Capture]) -> Vec<String> {
    items.iter().map(|item| item.id.clone()).collect()
}

/// Goes through all captures of one kind, newest first.
struct Pages {
    kind: CaptureKind,
    next: Option<PageCursor>,
    visited: HashSet<String>,
}

impl Pages {
    fn new(kind: CaptureKind) -> Self {
        Self {
            kind,
            next: Some(PageCursor::default()),
            visited: HashSet::new(),
        }
    }

    /// Where the next page starts, or None after the last one.
    fn advance(&mut self) -> Result<Option<PageCursor>> {
        let Some(cursor) = self.next.take() else {
            return Ok(None);
        };
        // Pages can overlap completely while captures upload; only a repeated cursor is stuck.
        let key = cursor
            .continuation
            .clone()
            .unwrap_or(format!("skip:{}", cursor.skip));
        if self.visited.len() >= 1000 || !self.visited.insert(key) {
            return Err(Error::msg("Xbox paging stalled. Try again later."));
        }
        Ok(Some(cursor))
    }
}

pub struct Transfers<B: Backend> {
    backend: B,
    state: Mutex<State>,
    /// Held while looking for all saved files, which can take a while.
    looking: tokio::sync::Mutex<()>,
    wake: Notify,
    /// The user chose another backup folder.
    moved: Notify,
    /// Some captures wait for a picture.
    unseen: Notify,
    report: Box<dyn Fn(Event) + Send + Sync>,
}

impl<B: Backend> Transfers<B> {
    pub fn new(backend: B, report: impl Fn(Event) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            backend,
            state: Mutex::default(),
            looking: tokio::sync::Mutex::default(),
            wake: Notify::new(),
            moved: Notify::new(),
            unseen: Notify::new(),
            report: Box::new(report),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Like `lock`, but fails when that account signed out meanwhile.
    fn lock_for(&self, session: Option<u64>) -> Result<MutexGuard<'_, State>> {
        let state = self.lock();
        if state.session == session {
            Ok(state)
        } else {
            Err(Error::Canceled)
        }
    }

    fn report_status(&self, state: &State) {
        (self.report)(Event::Status {
            status: state.status.clone(),
        });
    }

    fn report_removed(&self, ids: Vec<String>) {
        if !ids.is_empty() {
            (self.report)(Event::Removed { ids });
        }
    }

    /// Reports saved captures as they are now.
    fn report_files(&self, state: &State, ids: impl IntoIterator<Item = String>) {
        let files: BTreeMap<_, _> = ids
            .into_iter()
            .map(|id| {
                let saved = state.saved(&id);
                (id, saved)
            })
            .collect();
        if !files.is_empty() {
            (self.report)(Event::Files { files });
        }
    }

    pub fn overview(&self) -> Overview {
        self.lock().overview()
    }

    /// Hands `attach` everything known so far. Nothing else is reported until it returns.
    pub fn watch(&self, attach: impl FnOnce(Event)) {
        attach(self.lock().snapshot());
    }

    /// Loads the signed-in account's history and starts backing up. Goes on with that when it
    /// already happened, so it is safe to call whenever a window opens.
    pub async fn start(self: &Arc<Self>) -> Result<()> {
        // Starts over when someone signs in or out meanwhile.
        loop {
            let epoch = self.lock().epoch;
            let (session, name) = self.backend.account().await?;
            {
                let mut state = self.lock();
                if state.epoch != epoch {
                    continue;
                }
                if state.session == Some(session) {
                    // Someone opened the window, so see whether Xbox accepts the sign-in again.
                    if state.expired {
                        self.resume(&mut state);
                    }
                    if !state.status.manual_only {
                        return Ok(());
                    }
                }
            }
            let loaded = blocking(|| Archive::read(self.backend.store(), &name));
            let mut state = self.lock();
            if state.epoch == epoch {
                return self.load(&mut state, session, name, loaded);
            }
        }
    }

    fn load(
        self: &Arc<Self>,
        state: &mut State,
        session: u64,
        name: String,
        loaded: Result<Archive>,
    ) -> Result<()> {
        if state.session != Some(session) {
            // Whoever signs in again keeps the downloads that were waiting for that.
            let saved = if state.name == name {
                state.queue.restart();
                state.archive.clone()
            } else {
                state.queue.stop();
                Arc::default()
            };
            Self::reset(state);
            state.session = Some(session);
            state.name = name;
            state.archive = saved;
        }
        state.status.ready = true;
        state.status.manual_only = loaded.is_err();
        state.status.problem = loaded.as_ref().err().map(ToString::to_string);
        let result = loaded.map(|mut archive| {
            state.status.preferences = archive.preferences.clone().unwrap_or_default().sanitize();
            // Downloads from the time when the history couldn't be read.
            let missed = !state.archive.files.is_empty();
            archive.absorb(&state.archive);
            // Without the settings, nobody knows which folders were in use.
            let folders = [true, false].map(|automatic| self.backend.folder(automatic));
            let folders: Result<Vec<_>> = folders.into_iter().collect();
            if archive.learn_folders(&folders.unwrap_or_default()) || missed {
                if let Err(error) = self.backend.store().save(&state.name, &archive) {
                    log::write(format!("capture: archive write failed ({error})"));
                }
            }
            state.pictures = self.album().having(archive.files.keys());
            if archive.has_gaps() {
                tokio::spawn(self.clone().fill_gaps(session));
            }
            state.archive = Arc::new(archive);
        });
        state.check_soon();
        (self.report)(state.snapshot());
        self.pump(state);
        self.wake.notify_one();
        result
    }

    fn album(&self) -> Album {
        Album::new(self.backend.store())
    }

    /// An older version didn't write down what it saved. Xbox knows most of it, so this looks at
    /// every page once.
    async fn fill_gaps(self: Arc<Self>, session: u64) {
        let result = async {
            // Only files that are still there need a picture.
            self.refresh_files().await;
            for kind in CaptureKind::ALL {
                let mut pages = Pages::new(kind);
                let wanted = |state: &State| state.session == Some(session);
                while self.next_page(&mut pages, wanted).await?.is_some() {}
            }
            let mut state = self.lock_for(Some(session))?;
            self.learn(&mut state, Archive::close_gaps);
            Ok::<_, Error>(())
        };
        if let Err(error) = result.await {
            log::write(format!("capture: older files stay unknown for now ({error})"));
        }
    }

    /// Adds to the history what saved captures are, and tells the window.
    fn learn(&self, state: &mut State, learn: impl FnOnce(&mut Archive) -> Vec<String>) {
        let mut archive = (*state.archive).clone();
        let mut learned = learn(&mut archive);
        if learned.is_empty() {
            return;
        }
        if !state.status.manual_only {
            if let Err(error) = self.backend.store().save(&state.name, &archive) {
                // It is learned again after the next start.
                log::write(format!("capture: archive write failed ({error})"));
            }
        }
        state.archive = Arc::new(archive);
        learned.retain(|id| state.files.contains_key(id));
        self.report_files(state, learned);
    }

    /// Xbox just described these captures. That and their pictures are worth keeping for the saved
    /// ones, because Xbox may delete them any day.
    fn remember(&self, state: &mut State, items: &[Capture]) {
        if state.archive.has_gaps() {
            self.learn(state, |archive| archive.learn(items));
        }
        for item in items {
            state.picture_later(item);
        }
        self.unseen.notify_one();
    }

    /// Signed out: stops all work and forgets the account.
    pub fn stop(&self) {
        let mut state = self.lock();
        state.queue.stop();
        Self::reset(&mut state);
        (self.report)(state.snapshot());
    }

    /// Stops all work before the app exits and waits until partial downloads are removed.
    pub async fn shutdown(&self) {
        let tasks = {
            let mut state = self.lock();
            let tasks = state.queue.stop();
            Self::reset(&mut state);
            tasks
        };
        while tasks.iter().any(|task| !task.is_finished()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Forgets everything except the queue.
    fn reset(state: &mut State) {
        *state = State {
            epoch: state.epoch + 1,
            queue: std::mem::take(&mut state.queue),
            ..Default::default()
        };
    }

    /// Gets pictures of saved captures that have none, until the app exits.
    pub async fn run_pictures(self: Arc<Self>) {
        loop {
            self.get_pictures().await;
            self.unseen.notified().await;
        }
    }

    /// Gets the missing pictures one by one, so they aren't in the way of anything else.
    async fn get_pictures(&self) {
        loop {
            let (session, item, file) = {
                let mut state = self.lock();
                let Some(item) = state.unseen.pop_front() else {
                    return;
                };
                let file = state.files.get(&item.id).cloned();
                (state.session, item, file)
            };
            let picture = self.picture(&item, file.as_deref()).await;
            let saved = picture.map(|picture| blocking(|| self.album().save(&item.id, &picture)));
            let Ok(mut state) = self.lock_for(session) else {
                continue;
            };
            match saved {
                Ok(true) => {
                    state.pictures.insert(item.id.clone());
                    self.report_files(&state, [item.id]);
                }
                // Not the picture's fault. It gets another chance when Xbox lists it again.
                Err(Error::Network(_)) => {
                    state.lined_up.remove(&item.id);
                }
                _ => {}
            }
        }
    }

    /// The small picture of a capture from Xbox, or else of the screenshot in this file.
    async fn picture(&self, item: &Capture, file: Option<&Path>) -> Result<Vec<u8>> {
        let bytes = if item.thumbnail.is_some() {
            let answer = tokio::time::timeout(PICTURE_WAIT, self.backend.thumbnail(item)).await;
            answer.map_err(|_| Error::Network("Xbox took too long.".into()))??
        } else {
            let file = file.ok_or(Error::Canceled)?;
            blocking(|| downloads::read_screenshot(file))?
        };
        blocking(|| pictures::for_card(&bytes))
    }

    /// Runs the backup schedule until the app exits.
    pub async fn run(self: Arc<Self>) {
        loop {
            let now = SystemTime::now();
            let wait = self.next_wait(now);
            if wait == Some(Duration::ZERO) {
                self.check(now).await;
                continue;
            }
            let nap = async {
                match wait {
                    Some(wait) => tokio::time::sleep(wait.min(CLOCK_STEP)).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! { () = self.wake.notified() => {} () = nap => {} }
        }
    }

    /// Resumes paused downloads when it is time. Returns how long until something is due; zero
    /// means a backup check.
    fn next_wait(self: &Arc<Self>, now: SystemTime) -> Option<Duration> {
        let mut state = self.lock();
        if state.hold.is_some_and(|hold| hold.left(now).is_zero()) {
            self.reconnect(&mut state);
        }
        let timers = [state.due, state.hold];
        timers.iter().flatten().map(|timer| timer.left(now)).min()
    }

    /// Ends a pause after a lost connection.
    fn reconnect(self: &Arc<Self>, state: &mut State) {
        if state.hold.take().is_some() {
            state.status.offline = false;
            self.report_status(state);
            self.pump(state);
        }
    }

    /// Xbox answers again, or the user wants to know. Nothing has to wait any more.
    fn resume(self: &Arc<Self>, state: &mut State) {
        if std::mem::take(&mut state.expired) {
            state.status.problem = None;
            state.check_soon();
            self.wake.notify_one();
            self.report_status(state);
            self.pump(state);
        }
        self.reconnect(state);
    }

    /// "Back up now": checks every page right away and reports problems.
    pub fn back_up_now(&self) {
        let mut state = self.lock();
        self.report_removed(state.queue.forgive());
        state.check_soon();
        state.asked = true;
        self.wake.notify_one();
    }

    async fn check(self: &Arc<Self>, now: SystemTime) {
        let (session, full, asked, moved) = {
            let mut state = self.lock();
            let Some(session) = state.session.filter(|_| state.backing_up()) else {
                state.due = None;
                return;
            };
            // Settings that change during the check make the next one due earlier.
            state.due = Some(Timer::new(now, state.interval()));
            state.status.checking = true;
            self.report_status(&state);
            let asked = std::mem::take(&mut state.asked);
            let full = state.full.is_none_or(|full| full.left(now).is_zero());
            if full {
                state.full = Some(Timer::new(now, FULL_CHECK));
            }
            (session, full, asked, self.moved.notified())
        };
        let mut folder_missing = false;
        let find_new = async {
            let folder = self.on_drive(|this| this.require_folder(true)).await?;
            folder_missing = folder.is_err();
            let folder = folder?;
            self.retry_due(now);
            self.find_new(session, full, folder).await
        };
        let result = tokio::select! {
            result = find_new => result,
            // The old drive may never answer, but the next check doesn't need it.
            () = moved => Err(Error::Canceled),
        };
        let Ok(mut state) = self.lock_for(Some(session)) else {
            return;
        };
        state.status.checking = false;
        match result {
            Ok(()) => {
                state.failures = 0;
                state.refusals = 0;
                state.drops = 0;
                state.told.clear();
                state.status.problem = None;
                state.status.last_check = millis(SystemTime::now());
                // Xbox answers again, so there is no reason to keep waiting.
                self.resume(&mut state);
            }
            // Backup was turned off or got another folder meanwhile.
            Err(Error::Canceled) => {}
            Err(error) => {
                log::write(format!("backup: check failed ({error})"));
                if full {
                    state.full = None;
                }
                state.failures += 1;
                let retry = backoff(state.failures);
                state.check_within(retry, SystemTime::now());
                if let Error::SignInRequired(text) = error {
                    self.sign_in_required(&mut state, text, asked);
                } else {
                    // Usually this is retried quietly: brief trouble isn't news, and neither is
                    // being offline.
                    let offline = matches!(error, Error::Network(_));
                    state.refusals += u32::from(!offline && !folder_missing);
                    let lasting = state.refusals >= QUIET_CHECKS && !offline;
                    let text = if offline {
                        "Can't reach Xbox. Check your connection.".into()
                    } else {
                        error.to_string()
                    };
                    state.status.problem = Some(text.clone());
                    if asked || folder_missing || lasting {
                        self.tell(&mut state, NoticeKind::Failed, text, asked);
                    }
                }
            }
        }
        // Backups whose wait wasn't over yet would otherwise wait for a whole interval. Without the
        // folder they can't be tried anyway.
        if let Some(at) = state.queue.next_retry().filter(|_| !folder_missing) {
            let now = SystemTime::now();
            state.check_within(at.duration_since(now).unwrap_or_default(), now);
        }
        self.report_status(&state);
        self.settle(&mut state);
    }

    /// Everything waits until the user signs in again.
    fn sign_in_required(&self, state: &mut State, text: String, asked: bool) {
        state.expired = true;
        state.due = None;
        state.status.problem = Some(text.clone());
        self.report_status(state);
        self.tell(state, NoticeKind::SignInRequired, text, asked);
    }

    /// Reports a lasting problem: once, unless the user asks again.
    fn tell(&self, state: &mut State, kind: NoticeKind, text: String, asked: bool) {
        if state.told.insert(text.clone()) || asked {
            (self.report)(Event::Notice { kind, text });
        }
    }

    /// Runs work that waits for a drive. Unlike with `blocking`, the caller can give up on it.
    async fn on_drive<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Self) -> T + Send + 'static,
    ) -> Result<T> {
        let this = self.clone();
        let done = tokio::task::spawn_blocking(move || work(&this)).await;
        done.map_err(|_| Error::Canceled)
    }

    /// Where to save, unless that drive isn't connected.
    fn require_folder(&self, automatic: bool) -> Result<PathBuf> {
        loop {
            let folder = self.backend.folder(automatic)?;
            let available = self.require(&folder, automatic);
            // A missing drive can take long enough to answer for the user to choose another folder.
            if available.is_ok() || self.backend.folder(automatic)? == folder {
                return available.map(|()| folder);
            }
        }
    }

    fn require(&self, folder: &Path, automatic: bool) -> Result<()> {
        if blocking(|| self.backend.available(folder, automatic)) {
            return Ok(());
        }
        let name = if automatic { "backup" } else { "download" };
        Err(Error::Message(format!(
            "The {name} folder isn't available. Reconnect its drive, or choose a folder in Settings."
        )))
    }

    fn retry_due(self: &Arc<Self>, now: SystemTime) {
        let mut state = self.lock();
        let jobs = state.queue.retry_due(now);
        if !jobs.is_empty() {
            (self.report)(Event::Jobs { jobs });
            self.pump(&mut state);
        }
    }

    /// Loads the next page unless it isn't `wanted` any more. None after the last one.
    async fn next_page(
        self: &Arc<Self>,
        pages: &mut Pages,
        wanted: impl Fn(&State) -> bool + Send,
    ) -> Result<Option<Vec<Capture>>> {
        let Some(cursor) = pages.advance()? else {
            return Ok(None);
        };
        // Someone else may have signed in, and their captures are none of our business.
        let session = {
            let state = self.lock();
            state.session.filter(|_| wanted(&state)).ok_or(Error::Canceled)?
        };
        let page = self.backend.page(session, pages.kind, &cursor).await?;
        let mut state = self.lock();
        if !wanted(&state) {
            return Err(Error::Canceled);
        }
        self.answered(&mut state);
        self.remember(&mut state, &page.items);
        pages.next = page.next;
        Ok(Some(page.items))
    }

    /// The connection works and Xbox accepts the sign-in.
    fn answered(self: &Arc<Self>, state: &mut State) {
        state.queue.answered();
        if state.expired {
            self.resume(state);
        }
    }

    async fn find_new(self: &Arc<Self>, session: u64, full: bool, folder: PathBuf) -> Result<()> {
        let prefs = self.lock().status.preferences.clone();
        let wanted = |state: &State| state.session == Some(session) && state.backing_up();
        for kind in CaptureKind::ALL {
            if prefs.kind.is_some_and(|only| only != kind) {
                continue;
            }
            let mut pages = Pages::new(kind);
            while let Some(items) = self.next_page(&mut pages, wanted).await? {
                if prefs.restore_deleted {
                    let archive = self.lock().archive.clone();
                    let mut saved_here = ids(&items);
                    saved_here.retain(|id| archive.saved_in(id, &folder));
                    self.on_drive(move |this| this.look(Some(&saved_here))).await?;
                }
                let mut state = self.lock();
                if !wanted(&state) {
                    return Err(Error::Canceled);
                }
                if self.queue_new(&mut state, &items) == 0 && !full {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The window just loaded these captures. If one of them is new, check now instead of later.
    pub fn observe(self: &Arc<Self>, session: u64, items: &[Capture]) {
        let Ok(mut state) = self.lock_for(Some(session)) else {
            return;
        };
        self.answered(&mut state);
        self.remember(&mut state, items);
        if items.iter().any(|item| state.is_new(item)) {
            state.check_within(Duration::ZERO, SystemTime::now());
            self.wake.notify_one();
        }
    }

    fn queue_new(self: &Arc<Self>, state: &mut State, items: &[Capture]) -> usize {
        let new: Vec<_> = items.iter().filter(|item| state.is_new(item)).collect();
        self.queue(state, new.into_iter().cloned(), true)
    }

    fn queue(
        self: &Arc<Self>,
        state: &mut State,
        items: impl Iterator<Item = Capture>,
        automatic: bool,
    ) -> usize {
        let jobs: Vec<Job> = items
            .filter_map(|item| state.queue.add(item, automatic).cloned())
            .collect();
        let count = jobs.len();
        if count > 0 {
            (self.report)(Event::Jobs { jobs });
            self.pump(state);
        }
        count
    }

    /// Queues captures the user chose. Files that are still there aren't downloaded again.
    pub async fn save(self: &Arc<Self>, items: Vec<Capture>) -> Result<()> {
        let session = {
            let state = self.lock();
            if !state.status.ready {
                return Err(Error::msg("Capture history isn't ready. Try again shortly."));
            }
            state.session
        };
        self.look(Some(&ids(&items)));
        self.queue_chosen(&mut *self.lock_for(session)?, items);
        Ok(())
    }

    fn queue_chosen(self: &Arc<Self>, state: &mut State, items: Vec<Capture>) {
        // Someone is waiting, so try now even after a lost connection.
        self.resume(state);
        let (saved, missing): (Vec<_>, Vec<_>) = items
            .into_iter()
            .partition(|item| state.files.contains_key(&item.id));
        let jobs: Vec<Job> = saved
            .into_iter()
            .filter_map(|item| state.queue.already_saved(item))
            .collect();
        if !jobs.is_empty() {
            (self.report)(Event::Jobs { jobs });
        }
        self.queue(state, missing.into_iter(), false);
    }

    /// Queues every capture that matches a selection, across all pages. Returns how many.
    pub async fn save_matching(self: &Arc<Self>, selection: Selection) -> Result<usize> {
        let (session, search) = {
            let mut state = self.lock();
            if !state.status.ready || state.status.collecting {
                return Err(Error::msg(
                    "Greenroom is still checking your captures. Try again shortly.",
                ));
            }
            state.search += 1;
            state.status.collecting = true;
            self.report_status(&state);
            (state.session, state.search)
        };
        self.refresh_files().await;
        let result = self.collect(session, search, &selection).await;
        let mut state = self.lock();
        if state.session == session && state.search == search {
            state.status.collecting = false;
            self.report_status(&state);
            if let Err(Error::SignInRequired(text)) = &result {
                self.sign_in_required(&mut state, text.clone(), false);
            }
            self.settle(&mut state);
        }
        result
    }

    async fn collect(
        self: &Arc<Self>,
        session: Option<u64>,
        search: u64,
        selection: &Selection,
    ) -> Result<usize> {
        let wanted = |state: &State| state.session == session && state.search == search;
        let mut seen = HashSet::new();
        let mut count = 0;
        for kind in CaptureKind::ALL {
            if selection.kind.is_some_and(|only| only != kind) {
                continue;
            }
            let mut pages = Pages::new(kind);
            while let Some(items) = self.next_page(&mut pages, wanted).await? {
                let mut state = self.lock();
                if !wanted(&state) {
                    return Err(Error::Canceled);
                }
                let chosen: Vec<_> = items
                    .into_iter()
                    .filter(|item| selection.matches(item) && !state.files.contains_key(&item.id))
                    .filter(|item| seen.insert(item.id.clone()))
                    .collect();
                count += self.queue(&mut state, chosen.into_iter(), false);
            }
        }
        Ok(count)
    }

    /// Tries a failed download again.
    pub async fn retry(self: &Arc<Self>, id: &str) {
        let session = self.lock().session;
        self.look(Some(&[id.to_owned()]));
        let folder = self.backend.folder(true);
        let Ok(mut state) = self.lock_for(session) else {
            return;
        };
        let Some(job) = state.queue.failed(id).cloned() else {
            return;
        };
        // Without its drive, a backup has to fail again instead of ending up somewhere else.
        let backup = job.automatic
            && !state.files.contains_key(id)
            && folder.map_or(true, |folder| state.stays_a_backup(&job.item, &folder));
        if !backup {
            self.queue_chosen(&mut state, vec![job.item]);
        } else if let Some(job) = state.queue.retry(id).cloned() {
            (self.report)(Event::Jobs { jobs: vec![job] });
            self.resume(&mut state);
            self.pump(&mut state);
        }
    }

    /// Stops one download, or everything the user can see running.
    pub async fn cancel(self: &Arc<Self>, id: Option<String>) {
        let mut state = self.lock();
        let ids = match id {
            Some(id) => vec![id],
            None => {
                state.search += 1;
                if std::mem::take(&mut state.status.collecting) {
                    self.report_status(&state);
                }
                state.queue.jobs().iter().map(|job| job.item.id.clone()).collect()
            }
        };
        let jobs: Vec<Job> = ids.iter().filter_map(|id| state.queue.cancel(id)).collect();
        if !jobs.is_empty() {
            (self.report)(Event::Jobs { jobs });
        }
        self.settle(&mut state);
    }

    /// These captures were deleted from Xbox, so there is nothing left to download.
    pub async fn forget(self: &Arc<Self>, ids: &[String]) {
        let mut state = self.lock();
        self.report_removed(state.queue.discard(|job| ids.contains(&job.item.id)));
        self.settle(&mut state);
    }

    /// Removes failed downloads from the list.
    pub async fn dismiss_failed(&self) {
        let mut state = self.lock();
        // Backups among them lose their place in line, so the next check has to find them again.
        if let Some(at) = state.queue.next_retry() {
            let now = SystemTime::now();
            state.full = None;
            state.check_within(at.duration_since(now).unwrap_or_default(), now);
            self.wake.notify_one();
        }
        self.report_removed(state.queue.discard(|job| !job.active()));
    }

    pub async fn configure(self: &Arc<Self>, preferences: Preferences) -> Result<()> {
        let preferences = preferences.sanitize();
        let readable = |state: &State| {
            let readable = state.status.ready && !state.status.manual_only;
            let unready = || Error::msg("Capture history isn't ready. Try again shortly.");
            readable.then_some(()).ok_or_else(unready)
        };
        let mut state = self.lock();
        readable(&state)?;
        if preferences.since.is_some() && !state.backing_up() {
            let session = state.session;
            drop(state);
            blocking(|| self.backend.confirm_backup_folder())?;
            // Before the drive answered, someone else may have signed in, or the history may have
            // become unreadable.
            state = self.lock_for(session)?;
            readable(&state)?;
        }
        let mut archive = (*state.archive).clone();
        archive.preferences = Some(preferences.clone());
        self.backend.store().save(&state.name, &archive)?;
        state.archive = Arc::new(archive);
        let old = std::mem::replace(&mut state.status.preferences, preferences.clone());
        let schedule = |prefs: &Preferences| (prefs.since, prefs.kind, prefs.minutes, prefs.restore_deleted);
        if schedule(&old) != schedule(&preferences) {
            state.check_soon();
            if preferences.since.is_none() {
                state.status.problem = None;
            }
        }
        let unwanted: Vec<_> = state
            .queue
            .jobs()
            .iter()
            .filter(|job| job.unsaved_backup() && !state.needs(&job.item))
            .map(|job| job.item.id.clone())
            .collect();
        self.report_removed(state.queue.discard(|job| unwanted.contains(&job.item.id)));
        self.report_status(&state);
        self.settle(&mut state);
        self.wake.notify_one();
        Ok(())
    }

    /// The backup folder changed, so backups start over there.
    pub fn folder_changed(self: &Arc<Self>) {
        let mut state = self.lock();
        self.report_removed(state.queue.discard(Job::unsaved_backup));
        state.told.clear();
        state.deleted.clear();
        state.check_soon();
        self.moved.notify_waiters();
        self.wake.notify_one();
        self.settle(&mut state);
    }

    /// Like `refresh_files`, unless a slow drive is still busy with the last look.
    pub async fn refresh_files_if_idle(&self) {
        if self.looking.try_lock().is_ok() {
            self.refresh_files().await;
        }
    }

    /// Looks for saved files that were deleted or came back since the last look.
    pub async fn refresh_files(&self) {
        let _looking = self.looking.lock().await;
        self.look(None);
    }

    /// Where captures were saved, unless one of the files is gone. Their drives may take a while to
    /// answer.
    pub fn files(&self, ids: &[String]) -> Option<Vec<PathBuf>> {
        self.look(Some(ids));
        let state = self.lock();
        ids.iter().map(|id| state.files.get(id).cloned()).collect()
    }

    /// The small picture of a saved capture.
    pub fn picture_of(&self, id: &str) -> Option<Vec<u8>> {
        let ours = self.lock().pictures.contains(id);
        ours.then(|| self.album().load(id))?
    }

    /// Looks for the files of some captures, or of all.
    fn look(&self, ids: Option<&[String]>) {
        let (session, archive, restore) = {
            let state = self.lock();
            let restore = state.status.preferences.restore_deleted;
            (state.session, state.archive.clone(), restore)
        };
        let looked: Vec<_> = match ids {
            Some(ids) => ids.iter().filter(|id| archive.files.contains_key(*id)).collect(),
            None => archive.files.keys().collect(),
        };
        if looked.is_empty() {
            return;
        }
        let mut found = blocking(|| archive.look(ids));
        // Only the backup folder is kept complete.
        let folder = self.backend.folder(true).ok().filter(|_| restore);
        found
            .missing
            .retain(|id| folder.as_ref().is_some_and(|folder| archive.saved_in(id, folder)));
        // Without its drive, all of it looks deleted.
        if !found.missing.is_empty() && self.require_folder(true).ok() != folder {
            found.missing.clear();
        }
        if let Ok(mut state) = self.lock_for(session) {
            self.update_files(&mut state, &archive, &looked, &found);
        }
    }

    /// Takes over what a look at the files of an older `archive` found.
    fn update_files(&self, state: &mut State, archive: &Archive, looked: &[&String], found: &Look) {
        let mut changed = Vec::new();
        for &id in looked {
            // Leave out what was saved again while we looked.
            if !state.archive.agrees(archive, id) {
                continue;
            }
            if found.missing.contains(id) {
                state.deleted.insert(id.clone());
            } else {
                state.deleted.remove(id);
            }
            let now = found.present.get(id);
            if state.files.get(id) != now {
                changed.push(id.clone());
                match now {
                    Some(path) => state.files.insert(id.clone(), path.clone()),
                    None => state.files.remove(id),
                };
            }
        }
        for id in &changed {
            if let Some(item) = state.archive.capture(id) {
                state.picture_later(&item);
            }
        }
        self.unseen.notify_one();
        self.report_files(state, changed);
    }

    /// Starts waiting downloads while there is room.
    fn pump(self: &Arc<Self>, state: &mut State) {
        let Some(session) = state.session.filter(|_| state.hold.is_none() && !state.expired) else {
            return;
        };
        let limit = usize::from(state.status.preferences.parallel);
        let mut jobs = Vec::new();
        while let Some((run, job)) = state.queue.start(limit) {
            jobs.push(job.clone());
            let task = self
                .clone()
                .transfer(session, run, job.item.clone(), job.automatic);
            state.queue.attach(run, tokio::spawn(task).abort_handle());
        }
        if !jobs.is_empty() {
            (self.report)(Event::Jobs { jobs });
        }
    }

    /// Keeps the queue moving and, once everything is done, tells how it went.
    fn settle(self: &Arc<Self>, state: &mut State) {
        self.pump(state);
        if state.status.checking || state.status.collecting {
            return;
        }
        let Some((saved, failed)) = state.queue.take_report() else {
            return;
        };
        if failed > 0 {
            let them = if failed == 1 { "it" } else { "them" };
            (self.report)(Event::Notice {
                kind: NoticeKind::Failed,
                text: format!("Couldn't save {}. Retry {them} in Captures.", captures(failed)),
            });
        } else if state.status.preferences.notify {
            (self.report)(Event::Notice {
                kind: NoticeKind::Saved,
                text: format!("Saved {}.", captures(saved)),
            });
        }
    }

    async fn transfer(self: Arc<Self>, session: u64, run: u64, item: Capture, automatic: bool) {
        let result = self.save_one(session, run, &item, automatic).await;
        let Ok(mut state) = self.lock_for(Some(session)) else {
            return;
        };
        let now = SystemTime::now();
        match result {
            Ok(()) => {
                state.drops = 0;
                self.reconnect(&mut state);
            }
            // The settings changed or the file came back. The next check decides again.
            Err(Error::Canceled) if automatic => self.report_removed(state.queue.discard_run(run)),
            // The user's own download was stopped, or `load` starts it over after another sign-in.
            Err(Error::Canceled) => {}
            // Nothing is left to back up.
            Err(Error::Gone(_)) if automatic => self.report_removed(state.queue.discard_run(run)),
            Err(Error::Network(text)) => {
                if state.hold.is_none() {
                    state.drops += 1;
                    state.hold = Some(Timer::new(now, pause(state.drops)));
                    state.status.offline = true;
                    self.report_status(&state);
                    self.wake.notify_one();
                }
                let job = state.queue.interrupt(run, text, now).cloned();
                self.report_ended(&mut state, job, now);
            }
            Err(Error::SignInRequired(text)) => {
                // The download isn't to blame. It goes on once the user signed in.
                let job = state.queue.postpone(run).cloned();
                self.report_ended(&mut state, job, now);
                // Several downloads can find out at the same time.
                let asked = !automatic && !state.expired;
                self.sign_in_required(&mut state, text, asked);
            }
            Err(error) => {
                let job = state.queue.fail(run, error.to_string(), now).cloned();
                self.report_ended(&mut state, job, now);
            }
        }
        self.settle(&mut state);
    }

    /// Reports how an attempt ended. A failed backup makes the next check come sooner.
    fn report_ended(&self, state: &mut State, job: Option<Job>, now: SystemTime) {
        let Some(job) = job else { return };
        if let Some(wait) = job.retry_at.and_then(|at| at.duration_since(now).ok()) {
            state.check_within(wait, now);
            self.wake.notify_one();
        }
        (self.report)(Event::Jobs { jobs: vec![job] });
    }

    async fn save_one(
        self: &Arc<Self>,
        session: u64,
        run: u64,
        item: &Capture,
        automatic: bool,
    ) -> Result<()> {
        let target = |item: &Capture| {
            let folder = self.require_folder(automatic)?;
            let prefs = self.wanted(run, item, automatic, &folder)?;
            Ok((folder, prefs))
        };
        // Don't ask Xbox for a file that is there already or has nowhere to go.
        target(item)?;
        if self.lock().queue.dropped(run) {
            // If Xbox answers now, it is this download's own fault when the connection gets lost again.
            let first = PageCursor::default();
            match self.backend.page(session, item.kind, &first).await {
                Err(error @ (Error::Network(_) | Error::SignInRequired(_) | Error::Canceled)) => {
                    return Err(error)
                }
                _ => self.lock().queue.answered(),
            }
        }
        // The UI only names a capture. Its link and dates come from Xbox.
        let item = self.backend.fresh(item).await?;
        let this = self.clone();
        let progress = move |bytes, total| {
            if let Some(job) = this.lock().queue.progress(run, bytes, total) {
                (this.report)(Event::Progress {
                    id: job.item.id.clone(),
                    bytes,
                    total,
                    rate: job.rate,
                });
            }
        };
        let answered = || {
            self.lock().queue.answered();
            target(&item)
        };
        // The picture has to be there in time for a drag that waits for this download.
        let picture = async { Ok::<_, Error>(self.picture(&item, None).await.ok()) };
        let file = self.backend.download(&item, answered, progress);
        let (file, picture) = tokio::try_join!(file, picture)?;
        // Downloads can take long enough for the user to change their mind or unplug the drive.
        let folder = file.root.clone();
        self.require(&folder, automatic)?;
        self.wanted(run, &item, automatic, &folder)?;
        // Files of other captures may be gone, but could be restored under their old names.
        let history = self.lock().archive.clone();
        let reserved = |path: &Path| {
            let mut others = history.files.iter().filter(|(id, _)| **id != item.id);
            others.any(|(_, saved)| saved == path)
        };
        let placed = blocking(|| file.place(reserved))?;
        self.backend
            .commit(session, || self.record(run, &item, automatic, &placed, picture))
            .await?;
        placed.keep();
        Ok(())
    }

    /// Fails when a download was canceled or isn't needed any more: its deleted file came back, or
    /// the settings for backups changed. Returns the current settings otherwise.
    fn wanted(&self, run: u64, item: &Capture, automatic: bool, folder: &Path) -> Result<Preferences> {
        self.look(Some(std::slice::from_ref(&item.id)));
        let mut state = self.lock();
        let needed = if automatic {
            state.needs(item) && self.backend.folder(true)? == folder
        } else if state.files.contains_key(&item.id) {
            // The user has what they asked for.
            let job = state.queue.finish(run);
            self.report_ended(&mut state, job, SystemTime::now());
            false
        } else {
            true
        };
        if needed && state.queue.is_running(run) {
            Ok(state.status.preferences.clone())
        } else {
            Err(Error::Canceled)
        }
    }

    /// Adds a saved file to the history, unless the download was stopped. Other settings do that,
    /// too. It's too late to ask whether a deleted file came back: this one may have its name.
    fn record(
        &self,
        run: u64,
        item: &Capture,
        automatic: bool,
        file: &PlacedFile,
        picture: Option<Vec<u8>>,
    ) -> Result<()> {
        let mut state = self.lock();
        // Another backup folder counts from the moment it is chosen, even before this is stopped.
        let moved = automatic && self.backend.folder(true)? != file.root;
        if moved || !state.queue.is_running(run) {
            return Err(Error::Canceled);
        }
        let mut archive = (*state.archive).clone();
        archive.record(item, file);
        if state.status.manual_only {
            log::write("capture: archive unavailable, saved without recording");
        } else {
            self.backend.store().save(&state.name, &archive)?;
        }
        let path = archive.files[&item.id].clone();
        state.archive = Arc::new(archive);
        state.deleted.remove(&item.id);
        state.files.insert(item.id.clone(), path);
        if picture.is_some_and(|picture| self.album().save(&item.id, &picture)) {
            state.pictures.insert(item.id.clone());
        }
        self.report_files(&state, [item.id.clone()]);
        if let Some(job) = state.queue.finish(run) {
            (self.report)(Event::Jobs { jobs: vec![job] });
        }
        Ok(())
    }
}

/// Xbox Live and the folders chosen in Settings.
pub struct Live {
    pub service: Arc<XboxService>,
    pub config: Arc<SharedConfig>,
}

impl Backend for Live {
    async fn account(&self) -> Result<(u64, String)> {
        let (session, xuid) = self.service.capture_account().await?;
        if xuid.is_empty() || !xuid.bytes().all(|c| c.is_ascii_digit()) {
            return Err(Error::Canceled);
        }
        Ok((session, format!("captures-{xuid}.json")))
    }

    fn store(&self) -> &Store {
        self.service.store()
    }

    fn folder(&self, automatic: bool) -> Result<PathBuf> {
        self.config.folder(automatic)
    }

    fn available(&self, folder: &Path, automatic: bool) -> bool {
        self.config.available(folder, automatic)
    }

    fn confirm_backup_folder(&self) -> Result<()> {
        self.config.confirm_backup_folder()
    }

    async fn page(&self, session: u64, kind: CaptureKind, cursor: &PageCursor) -> Result<CaptureChunk> {
        self.service.capture_page(session, kind, cursor).await
    }

    async fn fresh(&self, item: &Capture) -> Result<Capture> {
        self.service.fresh_capture(item).await
    }

    async fn download(
        &self,
        item: &Capture,
        target: impl Fn() -> Result<(PathBuf, Preferences)> + Send,
        progress: impl Fn(u64, Option<u64>) + Send,
    ) -> Result<PendingFile> {
        downloads::download(self.service.http().client(), item, target, progress).await
    }

    async fn thumbnail(&self, item: &Capture) -> Result<Vec<u8>> {
        downloads::thumbnail(self.service.http().client(), item).await
    }

    async fn commit(&self, session: u64, record: impl FnOnce() -> Result<()> + Send) -> Result<()> {
        self.service.in_capture_session(session, record).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::staged_as;
    use crate::drives::folder_available;
    use crate::xbox::captures::RawCapture;
    use serde_json::json;
    use std::collections::HashMap;
    use tokio::sync::Semaphore;

    /// What the fake Xbox and disk look like right now.
    #[derive(Default)]
    struct World {
        account: Option<(u64, String)>,
        clips: Vec<Vec<Capture>>,
        screenshots: Vec<Vec<Capture>>,
        /// Every listing fails with this.
        listing: Option<Error>,
        /// The user chooses this one while a missing drive doesn't answer.
        next_folder: Option<PathBuf>,
        /// Downloads fail with these, last one first.
        failures: HashMap<String, Vec<Error>>,
        /// What Xbox shows for a capture, and how often it was asked for that.
        thumbnails: HashMap<String, Result<Vec<u8>>>,
        shown: usize,
        backup_folder: PathBuf,
        /// How often it was confirmed.
        confirmed: usize,
        listed: Vec<(CaptureKind, usize)>,
        downloaded: Vec<String>,
    }

    struct Fake {
        dir: tempfile::TempDir,
        store: Store,
        world: Arc<Mutex<World>>,
        /// Each download waits for a permit, and so does each question who is signed in.
        gate: Semaphore,
        accounts: Semaphore,
        /// The drive with this folder doesn't answer, and someone waits for it.
        stuck: Mutex<Option<PathBuf>>,
        waiting: Notify,
    }

    impl Fake {
        fn world(&self) -> MutexGuard<'_, World> {
            self.world.lock().unwrap()
        }

        fn wait_for_drive(&self, folder: &Path) {
            while self.stuck.lock().unwrap().as_deref() == Some(folder) {
                self.waiting.notify_one();
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    impl Backend for Fake {
        async fn account(&self) -> Result<(u64, String)> {
            let account = self.world().account.clone();
            self.accounts.acquire().await.unwrap().forget();
            account.ok_or(Error::Canceled)
        }
        fn store(&self) -> &Store {
            &self.store
        }
        fn folder(&self, automatic: bool) -> Result<PathBuf> {
            Ok(if automatic {
                self.world().backup_folder.clone()
            } else {
                self.dir.path().join("downloads")
            })
        }
        fn available(&self, folder: &Path, _: bool) -> bool {
            self.wait_for_drive(folder);
            let mut world = self.world();
            if let Some(next) = world.next_folder.take() {
                world.backup_folder = next;
            }
            folder_available(folder)
        }
        fn confirm_backup_folder(&self) -> Result<()> {
            let folder = self.folder(true)?;
            self.wait_for_drive(&folder);
            self.world().confirmed += 1;
            let missing = || Error::msg("No drive is connected in this place.");
            folder_available(&folder).then_some(()).ok_or_else(missing)
        }
        async fn page(&self, session: u64, kind: CaptureKind, cursor: &PageCursor) -> Result<CaptureChunk> {
            let mut world = self.world();
            if world.account.as_ref().is_none_or(|account| account.0 != session) {
                return Err(Error::Canceled);
            }
            world.listed.push((kind, cursor.skip));
            if let Some(error) = &world.listing {
                return Err(error.clone());
            }
            let pages = match kind {
                CaptureKind::Clip => &world.clips,
                CaptureKind::Screenshot => &world.screenshots,
            };
            let next = cursor.skip + 1;
            Ok(CaptureChunk {
                items: pages.get(cursor.skip).cloned().unwrap_or_default(),
                next: (next < pages.len()).then_some(PageCursor {
                    continuation: None,
                    skip: next,
                }),
            })
        }
        async fn fresh(&self, item: &Capture) -> Result<Capture> {
            Ok(item.clone())
        }
        async fn download(
            &self,
            item: &Capture,
            target: impl Fn() -> Result<(PathBuf, Preferences)> + Send,
            progress: impl Fn(u64, Option<u64>) + Send,
        ) -> Result<PendingFile> {
            progress(1, Some(4));
            self.gate.acquire().await.unwrap().forget();
            if let Some(error) = self.world().failures.get_mut(&item.id).and_then(Vec::pop) {
                return Err(error);
            }
            let (root, _) = target()?;
            std::fs::create_dir_all(&root)?;
            self.world().downloaded.push(item.id.clone());
            Ok(match item.kind {
                CaptureKind::Clip => staged_as(&root, "", "mp4", b"capture"),
                CaptureKind::Screenshot => staged_as(&root, "", "png", &pictures::sample(64, 36)),
            })
        }
        async fn thumbnail(&self, item: &Capture) -> Result<Vec<u8>> {
            let mut world = self.world();
            world.shown += 1;
            let gone = || Err(Error::msg("Xbox has no picture of this capture."));
            world.thumbnails.get(&item.id).cloned().unwrap_or_else(gone)
        }
        async fn commit(&self, session: u64, record: impl FnOnce() -> Result<()> + Send) -> Result<()> {
            if self.account().await?.0 != session {
                return Err(Error::Canceled);
            }
            record()
        }
    }

    type Fixture = (Arc<Transfers<Fake>>, Arc<Mutex<Vec<Event>>>);

    /// Signed in, with an empty history. Downloads finish at once.
    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let world = World {
            account: Some((1, "captures-1.json".into())),
            backup_folder: dir.path().join("backup"),
            ..Default::default()
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let backend = Fake {
            store: Store::new(dir.path().join("data")),
            dir,
            world: Arc::new(Mutex::new(world)),
            gate: Semaphore::new(1000),
            accounts: Semaphore::new(1000),
            stuck: Mutex::default(),
            waiting: Notify::new(),
        };
        let transfers = Transfers::new(backend, move |event| seen.lock().unwrap().push(event));
        (transfers, events)
    }

    /// Signed in with capture backup turned on. Nothing was checked yet.
    async fn backing_up(clips: Vec<Vec<Capture>>, preferences: Preferences) -> Fixture {
        let (transfers, events) = fixture();
        transfers.backend.world().clips = clips;
        transfers.start().await.unwrap();
        transfers.configure(preferences).await.unwrap();
        (transfers, events)
    }

    fn on() -> Preferences {
        Preferences {
            since: Some(1),
            ..Default::default()
        }
    }

    fn restore() -> Preferences {
        Preferences {
            restore_deleted: true,
            ..on()
        }
    }

    fn capture(id: &str) -> Capture {
        let raw = json!({"contentId": id, "titleName": "Halo", "uploadDate": "2026-05-01T10:00:00Z"});
        let raw: RawCapture = serde_json::from_value(raw).unwrap();
        let mut item = raw.into_capture(CaptureKind::Clip);
        item.id = id.into();
        item
    }

    fn screenshot(id: &str) -> Capture {
        Capture {
            kind: CaptureKind::Screenshot,
            ..capture(id)
        }
    }

    /// Lets spawned downloads get as far as they can.
    async fn settle() {
        for _ in 0..200 {
            tokio::task::yield_now().await;
        }
    }

    async fn check(transfers: &Arc<Transfers<Fake>>) {
        transfers.check(SystemTime::now()).await;
        settle().await;
    }

    fn jobs(transfers: &Transfers<Fake>) -> Vec<(String, Status)> {
        let state = transfers.lock();
        let jobs = state.queue.jobs().iter();
        jobs.map(|job| (job.item.id.clone(), job.status)).collect()
    }

    fn downloaded(transfers: &Transfers<Fake>) -> Vec<String> {
        std::mem::take(&mut transfers.backend.world().downloaded)
    }

    fn notices(events: &Mutex<Vec<Event>>) -> Vec<(NoticeKind, String)> {
        std::mem::take(&mut *events.lock().unwrap())
            .into_iter()
            .filter_map(|event| match event {
                Event::Notice { kind, text } => Some((kind, text)),
                _ => None,
            })
            .collect()
    }

    /// The saved captures that the window shows after all these updates.
    fn shown(events: &Mutex<Vec<Event>>) -> BTreeMap<String, Capture> {
        let mut shown = BTreeMap::new();
        for event in events.lock().unwrap().iter() {
            let files = match event.clone() {
                Event::Snapshot { files, .. } => {
                    shown.clear();
                    files.into_iter().map(|(id, saved)| (id, Some(saved))).collect()
                }
                Event::Files { files } => files,
                _ => BTreeMap::new(),
            };
            for (id, saved) in files {
                match saved {
                    Some(saved) => shown.insert(id, saved.item),
                    None => shown.remove(&id),
                };
            }
        }
        shown
    }

    /// The downloads that the window lists after all these updates, and how the others ended.
    fn told(events: &Mutex<Vec<Event>>) -> (BTreeMap<String, Status>, BTreeMap<String, Status>) {
        let (mut open, mut ended) = (BTreeMap::new(), BTreeMap::new());
        for event in events.lock().unwrap().iter() {
            let jobs = match event {
                Event::Snapshot { jobs, .. } => {
                    open.clear();
                    jobs
                }
                Event::Jobs { jobs } => jobs,
                Event::Removed { ids } => {
                    open.retain(|id, _| !ids.contains(id));
                    continue;
                }
                _ => continue,
            };
            for Job { item, status, .. } in jobs {
                open.remove(&item.id);
                let over = matches!(status, Status::Saved | Status::Canceled);
                let list = if over { &mut ended } else { &mut open };
                list.insert(item.id.clone(), *status);
            }
        }
        (open, ended)
    }

    /// A capture the way Xbox lists it.
    fn listed(id: &str) -> Capture {
        Capture {
            media: Some(format!("https://xbox.test/{id}.mp4?sig=secret")),
            thumbnail: Some(format!("https://xbox.test/{id}.png?sig=secret")),
            ..capture(id)
        }
    }

    fn set_thumbnail(transfers: &Transfers<Fake>, id: &str, answer: Result<Vec<u8>>) {
        transfers.backend.world().thumbnails.insert(id.into(), answer);
    }

    fn files_in(folder: &Path) -> usize {
        std::fs::read_dir(folder).map_or(0, Iterator::count)
    }

    fn path_of(transfers: &Transfers<Fake>, id: &str) -> PathBuf {
        transfers.lock().files[id].clone()
    }

    fn fail_next(transfers: &Transfers<Fake>, id: &str, error: Error) {
        let failures = &mut transfers.backend.world().failures;
        failures.entry(id.into()).or_default().push(error);
    }

    #[tokio::test]
    async fn backs_up_new_captures_and_leaves_deleted_files_alone() {
        let mut old = capture("old");
        old.uploaded_at = Some("1969-01-01T00:00:00Z".into());
        let mut processing = capture("processing");
        processing.state = Some("PendingUpload".into());
        let clips = vec![vec![capture("a"), capture("b"), old, processing]];
        let (transfers, events) = backing_up(clips, on()).await;
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a", "b"]);
        assert_eq!(files_in(&transfers.backend.folder(true).unwrap()), 2);
        let saved = ["a", "b"].map(|id| (id.to_string(), Status::Saved));
        assert!(jobs(&transfers).is_empty(), "nothing left to show");
        assert_eq!(told(&events), (BTreeMap::new(), saved.into()));
        assert_eq!(
            notices(&events),
            [(NoticeKind::Saved, "Saved 2 captures.".into())]
        );

        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());
        transfers.refresh_files().await;
        assert!(!transfers.lock().files.contains_key("a"));
        // The same after a restart.
        transfers.stop();
        transfers.start().await.unwrap();
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());

        transfers.configure(restore()).await.unwrap();
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn the_users_downloads_use_their_own_folder_and_existing_files() {
        let (transfers, events) = fixture();
        assert!(
            transfers.save(vec![capture("a")]).await.is_err(),
            "history not loaded"
        );
        transfers.start().await.unwrap();
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(path_of(&transfers, "a").starts_with(transfers.backend.folder(false).unwrap()));
        events.lock().unwrap().clear();
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert!(downloaded(&transfers).is_empty());
        assert_eq!(told(&events).1["a"], Status::Saved, "the window waits for this");
        // Asking for a deleted file is different from finding it missing.
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn captures_can_only_be_dragged_as_long_as_all_their_files_are_there() {
        let (transfers, _) = fixture();
        transfers.start().await.unwrap();
        transfers.save(["a", "b"].map(capture).to_vec()).await.unwrap();
        settle().await;
        let (a, b) = (path_of(&transfers, "a"), path_of(&transfers, "b"));
        let files = |ids: &[&str]| {
            let ids: Vec<_> = ids.iter().map(ToString::to_string).collect();
            transfers.files(&ids)
        };
        assert_eq!(files(&["b", "a"]), Some(vec![b.clone(), a.clone()]));
        assert_eq!(files(&["a", "never saved"]), None);
        // Deleted since the last look.
        std::fs::remove_file(&a).unwrap();
        assert_eq!(files(&["b", "a"]), None);
        assert_eq!(files(&["b"]), Some(vec![b]));
        assert!(!transfers.lock().files.contains_key("a"));
    }

    #[tokio::test]
    async fn the_window_shows_saved_captures_that_xbox_has_deleted() {
        let (transfers, events) = fixture();
        set_thumbnail(&transfers, "a", Ok(pictures::sample(1920, 1080)));
        transfers.start().await.unwrap();
        transfers.save(vec![listed("a")]).await.unwrap();
        settle().await;
        let first = shown(&events);
        let saved = Capture {
            media: Some(saved::address(Part::File, "a")),
            thumbnail: Some(saved::address(Part::Picture, "a")),
            ..capture("a")
        };
        assert_eq!(first["a"], saved);
        // Nothing of an account is left after signing out.
        transfers.stop();
        assert!(shown(&events).is_empty() && transfers.picture_of("a").is_none());
        // Xbox lists nothing any more.
        transfers.start().await.unwrap();
        transfers.refresh_files().await;
        assert_eq!(shown(&events), first);
        assert!(transfers.picture_of("a").is_some());
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        transfers.refresh_files().await;
        assert!(shown(&events).is_empty());
    }

    #[tokio::test]
    async fn a_missing_picture_does_not_stop_a_download_and_gets_another_chance() {
        let (transfers, events) = fixture();
        transfers.start().await.unwrap();
        set_thumbnail(&transfers, "a", Err(Error::msg("Not found.")));
        set_thumbnail(&transfers, "b", Err(Error::Network("Offline.".into())));
        transfers.save(vec![listed("a"), listed("b")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a", "b"]);
        assert!(shown(&events).values().all(|item| item.thumbnail.is_none()));
        // The window loads a page. Returns how many pictures Xbox was asked for.
        let refresh = async || {
            transfers.backend.world().shown = 0;
            transfers.observe(1, &["a", "b", "never saved"].map(listed));
            transfers.get_pictures().await;
            transfers.backend.world().shown
        };
        assert_eq!(refresh().await, 2);
        assert_eq!(refresh().await, 1, "one of them isn't there");
        set_thumbnail(&transfers, "b", Ok(pictures::sample(64, 36)));
        assert_eq!(refresh().await, 1);
        assert_eq!(refresh().await, 0);
        let shown = shown(&events);
        assert!(shown["a"].thumbnail.is_none() && shown["b"].thumbnail.is_some());
    }

    #[tokio::test]
    async fn a_screenshot_can_be_its_own_picture() {
        let (transfers, events) = fixture();
        transfers.start().await.unwrap();
        transfers.save(vec![screenshot("a"), capture("b")]).await.unwrap();
        settle().await;
        transfers.stop();
        transfers.start().await.unwrap();
        transfers.refresh_files().await;
        transfers.get_pictures().await;
        let shown = shown(&events);
        assert!(shown["a"].thumbnail.is_some() && shown["b"].thumbnail.is_none());
        assert_eq!(transfers.backend.world().shown, 0, "Xbox isn't needed for that");
    }

    #[tokio::test]
    async fn xbox_is_asked_once_what_an_older_version_saved() {
        let (transfers, events) = fixture();
        transfers.start().await.unwrap();
        transfers
            .save(["a", "b", "deleted"].map(capture).to_vec())
            .await
            .unwrap();
        settle().await;
        transfers.stop();
        let store = &transfers.backend.store;
        let mut old: serde_json::Value = store.load("captures-1.json").unwrap().unwrap();
        old.as_object_mut().unwrap().remove("captures");
        store.save("captures-1.json", &old).unwrap();
        transfers.backend.world().clips = vec![vec![listed("a")], vec![listed("b")]];
        set_thumbnail(&transfers, "b", Ok(pictures::sample(64, 36)));
        let start = async || {
            transfers.start().await.unwrap();
            settle().await;
            transfers.get_pictures().await;
            transfers.stop();
            std::mem::take(&mut transfers.backend.world().listed)
        };
        let titles = |shown: BTreeMap<String, Capture>| -> Vec<String> {
            shown.into_values().map(|item| item.title_name).collect()
        };
        // Nobody knows more than the names of the files, which are "a.mp4", "a (2).mp4" and so on.
        let last = |events: &Mutex<Vec<Event>>| {
            // Without the update for signing out.
            events.lock().unwrap().pop();
            shown(events)
        };
        transfers.backend.world().listing = Some(Error::Network("Offline.".into()));
        assert_eq!(start().await.len(), 1);
        assert_eq!(titles(last(&events)), ["a", "a", "a"]);
        transfers.backend.world().listing = None;
        let (clips, screenshots) = (CaptureKind::Clip, CaptureKind::Screenshot);
        assert_eq!(start().await, [(clips, 0), (clips, 1), (screenshots, 0)]);
        let found = last(&events);
        assert!(found["a"].thumbnail.is_none() && found["b"].thumbnail.is_some());
        assert_eq!(titles(found), ["Halo", "Halo", "a"]);
        assert!(start().await.is_empty());
    }

    #[tokio::test]
    async fn runs_a_few_at_a_time_and_a_canceled_download_makes_room() {
        let (transfers, events) = fixture();
        transfers.backend.gate.forget_permits(1000);
        transfers.start().await.unwrap();
        let items = ["a", "b", "c"].map(capture).to_vec();
        transfers.save(items.clone()).await.unwrap();
        transfers.save(items).await.unwrap();
        settle().await;
        let running = |id: &str| (id.to_string(), Status::Running);
        assert_eq!(
            jobs(&transfers),
            [running("a"), running("b"), ("c".into(), Status::Queued)]
        );
        assert_eq!(transfers.overview().text, "Saving 3 captures");
        transfers.cancel(Some("a".into())).await;
        settle().await;
        assert_eq!(jobs(&transfers), [running("b"), running("c")]);
        assert_eq!(told(&events).1["a"], Status::Canceled);
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(downloaded(&transfers), ["b", "c"]);
        assert_eq!(
            notices(&events),
            [(NoticeKind::Saved, "Saved 2 captures.".into())]
        );
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn a_canceled_backup_waits_until_it_is_asked_for() {
        let (transfers, _) = backing_up(vec![vec![capture("a"), capture("b")]], on()).await;
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        transfers.cancel(None).await;
        // Other settings don't bring it back.
        let screenshots = Preferences {
            kind: Some(CaptureKind::Screenshot),
            ..on()
        };
        transfers.configure(screenshots).await.unwrap();
        transfers.configure(on()).await.unwrap();
        assert!(jobs(&transfers).is_empty());
        transfers.backend.gate.add_permits(1000);
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());
        transfers.back_up_now();
        assert_eq!(transfers.next_wait(SystemTime::now()), Some(Duration::ZERO));
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a", "b"]);
    }

    #[tokio::test]
    async fn looks_at_older_pages_only_when_needed() {
        let page = |id: &str| vec![capture(id)];
        let clips = vec![page("a"), page("b"), page("c")];
        let (transfers, _) = backing_up(clips, on()).await;
        let listed = |transfers: &Transfers<Fake>| {
            let all = std::mem::take(&mut transfers.backend.world().listed).into_iter();
            all.filter(|(kind, _)| *kind == CaptureKind::Clip)
                .map(|(_, page)| page)
                .collect::<Vec<_>>()
        };
        check(&transfers).await;
        assert_eq!(listed(&transfers), [0, 1, 2]);
        check(&transfers).await;
        assert_eq!(listed(&transfers), [0], "nothing new, so older pages can wait");
        transfers.backend.world().clips.insert(0, page("new"));
        check(&transfers).await;
        assert_eq!(listed(&transfers), [0, 1]);
        transfers.lock().full = Some(Timer::new(SystemTime::now() - FULL_CHECK, FULL_CHECK));
        check(&transfers).await;
        assert_eq!(listed(&transfers), [0, 1, 2, 3]);
        assert_eq!(downloaded(&transfers), ["a", "b", "c", "new"]);
    }

    #[tokio::test]
    async fn a_new_capture_in_the_window_brings_the_check_forward() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        check(&transfers).await;
        let wait = || transfers.next_wait(SystemTime::now()).unwrap();
        transfers.observe(1, &[capture("a")]);
        transfers.observe(2, &[capture("another account's")]);
        assert!(wait() > Duration::from_secs(200));
        transfers.observe(1, &[capture("a"), capture("new")]);
        assert_eq!(wait(), Duration::ZERO);
    }

    #[tokio::test]
    async fn a_lost_connection_pauses_downloads_and_resumes_by_itself() {
        let (transfers, events) = backing_up(vec![vec![capture("a"), capture("b")]], on()).await;
        let offline = || Error::Network("Offline.".into());
        for id in ["a", "b"] {
            let failures = &mut transfers.backend.world().failures;
            failures.insert(id.into(), vec![offline(), offline()]);
        }
        check(&transfers).await;
        assert!(jobs(&transfers).iter().all(|job| job.1 == Status::Queued));
        assert!(transfers.lock().status.offline);
        let overview = transfers.overview();
        assert_eq!(overview.text, "Connection lost, trying again soon");
        assert_eq!(overview.percent, None);
        let now = SystemTime::now();
        assert!(transfers.next_wait(now).unwrap() <= pause(1));
        settle().await;
        assert!(downloaded(&transfers).is_empty(), "still waiting");
        // The second attempt fails as well, so the next pause is longer.
        transfers.next_wait(now + pause(1));
        settle().await;
        assert!(transfers.next_wait(now).unwrap() > pause(1));
        transfers.next_wait(now + Duration::from_secs(60));
        settle().await;
        assert_eq!(downloaded(&transfers).len(), 2);
        assert!(!transfers.lock().status.offline);
        assert_eq!(
            notices(&events),
            [(NoticeKind::Saved, "Saved 2 captures.".into())]
        );
    }

    #[tokio::test]
    async fn a_download_fails_when_only_its_own_connection_gets_lost() {
        let (transfers, events) = fixture();
        transfers.start().await.unwrap();
        let offline = || Error::Network("Offline.".into());
        let failures = vec![offline(); 100];
        transfers.backend.world().failures.insert("a".into(), failures);
        transfers.backend.world().listing = Some(offline());
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        let try_again = async |times| {
            for _ in 0..times {
                transfers.next_wait(SystemTime::now() + Duration::from_secs(3600));
                settle().await;
            }
        };
        try_again(20).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Queued)]);
        transfers.backend.world().listing = None;
        try_again(10).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        assert_eq!(notices(&events).len(), 1);
    }

    #[tokio::test]
    async fn scheduled_checks_fail_quietly_but_answer_when_asked() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        transfers.backend.world().listing = Some(Error::Network("Timeout.".into()));
        check(&transfers).await;
        assert!(notices(&events).is_empty());
        assert!(transfers.lock().status.problem.is_some());
        assert!(transfers.next_wait(SystemTime::now()).unwrap() <= backoff(1));
        transfers.back_up_now();
        check(&transfers).await;
        let text = "Can't reach Xbox. Check your connection.".to_string();
        assert_eq!(notices(&events), [(NoticeKind::Failed, text)]);
        transfers.backend.world().listing = None;
        check(&transfers).await;
        assert!(transfers.lock().status.problem.is_none());
        assert_eq!(downloaded(&transfers), ["a"], "older pages weren't forgotten");
    }

    #[tokio::test]
    async fn an_expired_sign_in_pauses_everything_and_is_told_once() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        let expired = || Error::SignInRequired("Sign in again.".into());
        let told = || (NoticeKind::SignInRequired, "Sign in again.".to_string());
        let wait = || transfers.next_wait(SystemTime::now());
        transfers.backend.world().listing = Some(expired());
        check(&transfers).await;
        assert_eq!(wait(), None);
        assert_eq!(transfers.overview().text, "Sign in again to continue");
        assert_eq!(notices(&events), [told()]);
        // Opening the window is worth another try, but no reason to repeat the message.
        transfers.start().await.unwrap();
        assert_eq!(wait(), Some(Duration::ZERO));
        check(&transfers).await;
        assert_eq!(wait(), None);
        assert!(notices(&events).is_empty());
        // Whoever asks for something gets an answer, and their downloads wait instead of failing.
        for id in ["b", "c"] {
            fail_next(&transfers, id, expired());
        }
        transfers.save(vec![capture("b"), capture("c")]).await.unwrap();
        settle().await;
        assert_eq!(notices(&events), [told()]);
        assert_eq!(
            jobs(&transfers),
            [("b".into(), Status::Queued), ("c".into(), Status::Queued)]
        );
        // The window can load captures, so it was only temporary.
        transfers.backend.world().listing = None;
        transfers.observe(1, &[]);
        assert_eq!(wait(), Some(Duration::ZERO));
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["b", "c", "a"]);
        assert!(transfers.lock().status.problem.is_none());
    }

    #[tokio::test]
    async fn signing_in_again_goes_on_with_the_users_downloads() {
        let (transfers, _) = backing_up(vec![vec![capture("backup")]], on()).await;
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        transfers.save(vec![capture("mine")]).await.unwrap();
        settle().await;
        assert_eq!(jobs(&transfers).len(), 2);
        transfers.backend.world().account = Some((2, "captures-1.json".into()));
        transfers.start().await.unwrap();
        assert_eq!(jobs(&transfers), [("mine".into(), Status::Running)]);
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(downloaded(&transfers), ["mine"]);
        assert_eq!(transfers.next_wait(SystemTime::now()), Some(Duration::ZERO));
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["backup"]);
        // What failed is still there to try again.
        fail_next(&transfers, "broken", Error::msg("Broken."));
        transfers.save(vec![capture("broken")]).await.unwrap();
        settle().await;
        transfers.backend.world().account = Some((3, "captures-1.json".into()));
        transfers.start().await.unwrap();
        assert_eq!(jobs(&transfers), [("broken".into(), Status::Failed)]);
        // They are nobody else's business.
        transfers.backend.world().account = Some((4, "captures-4.json".into()));
        transfers.start().await.unwrap();
        assert!(jobs(&transfers).is_empty());
    }

    #[tokio::test]
    async fn a_download_that_ends_while_signing_in_again_is_not_lost() {
        let (transfers, _) = fixture();
        transfers.start().await.unwrap();
        transfers.backend.gate.forget_permits(1000);
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        // The new sign-in counts already, but the downloads haven't heard about it yet.
        transfers.backend.world().account = Some((2, "captures-1.json".into()));
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(transfers.lock().files.is_empty());
        transfers.start().await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(jobs(&transfers).is_empty());
        assert_eq!(files_in(&transfers.backend.folder(false).unwrap()), 1);
    }

    #[tokio::test]
    async fn signing_in_again_keeps_what_the_unreadable_history_missed() {
        let (transfers, _) = fixture();
        let store = &transfers.backend.store;
        store.ensure_dir().unwrap();
        let file = store.path("captures-1.json");
        std::fs::write(&file, b"{broken").unwrap();
        assert!(transfers.start().await.is_err());
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        std::fs::remove_file(&file).unwrap();
        transfers.backend.world().account = Some((2, "captures-1.json".into()));
        transfers.start().await.unwrap();
        transfers.backend.world().clips = vec![vec![capture("a")]];
        transfers.configure(on()).await.unwrap();
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());
        let archive = Archive::read(store, "captures-1.json").unwrap();
        assert!(archive.files.contains_key("a"));
        // It isn't part of anyone else's.
        transfers.backend.world().account = Some((3, "captures-3.json".into()));
        transfers.start().await.unwrap();
        assert!(transfers.lock().archive.files.is_empty());
    }

    #[tokio::test]
    async fn a_selection_notices_when_the_sign_in_expires_and_when_it_works_again() {
        let (transfers, events) = fixture();
        transfers.start().await.unwrap();
        transfers.backend.world().clips = vec![vec![capture("a")]];
        transfers.backend.world().listing = Some(Error::SignInRequired("Sign in again.".into()));
        assert!(transfers.save_matching(Selection::default()).await.is_err());
        assert_eq!(transfers.overview().text, "Sign in again to continue");
        assert_eq!(notices(&events).len(), 1);
        assert!(!transfers.lock().status.collecting);
        transfers.backend.world().listing = None;
        assert_eq!(transfers.save_matching(Selection::default()).await, Ok(1));
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn a_slow_start_does_not_bring_a_signed_out_account_back() {
        let (transfers, _) = fixture();
        transfers.backend.accounts.forget_permits(1000);
        let start = tokio::spawn({
            let transfers = transfers.clone();
            async move { transfers.start().await }
        });
        settle().await;
        // It knows the account already, but signing out is faster.
        transfers.stop();
        transfers.backend.world().account = None;
        transfers.backend.accounts.add_permits(1000);
        assert_eq!(start.await.unwrap(), Err(Error::Canceled));
        assert_eq!(transfers.lock().session, None);
    }

    #[tokio::test]
    async fn a_missing_backup_drive_is_told_once_and_nothing_is_tried() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        let drive = transfers.backend.dir.path().join("drive");
        transfers.backend.world().backup_folder = drive.join("captures");
        check(&transfers).await;
        check(&transfers).await;
        let told = notices(&events);
        assert_eq!(told.len(), 1);
        assert!(told[0].1.starts_with("The backup folder isn't available."));
        assert!(jobs(&transfers).is_empty() && !drive.exists());
        std::fs::create_dir(&drive).unwrap();
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn a_missing_drive_does_not_count_against_xbox() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        let drive = transfers.backend.dir.path().join("drive");
        transfers.backend.world().backup_folder = drive.join("captures");
        for _ in 0..QUIET_CHECKS {
            check(&transfers).await;
        }
        assert_eq!(notices(&events).len(), 1);
        std::fs::create_dir(&drive).unwrap();
        transfers.backend.world().listing = Some(Error::msg("Broken."));
        check(&transfers).await;
        assert!(notices(&events).is_empty());
    }

    #[tokio::test]
    async fn nobody_waits_for_a_drive_that_is_not_used_any_more() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        let dir = transfers.backend.dir.path();
        transfers.backend.world().backup_folder = dir.join("drive/captures");
        transfers.backend.world().next_folder = Some(dir.join("new"));
        check(&transfers).await;
        assert_eq!(files_in(&dir.join("new")), 1);
        assert_eq!(notices(&events), [(NoticeKind::Saved, "Saved 1 capture.".into())]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unplugging_the_backup_drive_neither_retries_nor_copies_anything() {
        use std::os::unix::fs::PermissionsExt;
        let (transfers, events) = backing_up(vec![vec![capture("a"), capture("b")]], restore()).await;
        let volumes = transfers.backend.dir.path().join("volumes");
        let (drive, unplugged) = (
            volumes.join("drive"),
            transfers.backend.dir.path().join("unplugged"),
        );
        std::fs::create_dir_all(&drive).unwrap();
        transfers.backend.world().backup_folder.clone_from(&drive);
        // Like `/Volumes`: still there without the drive, but only the system can change it.
        let plug = |from: &Path, to: &Path| {
            std::fs::set_permissions(&volumes, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(from, to).unwrap();
            std::fs::set_permissions(&volumes, std::fs::Permissions::from_mode(0o555)).unwrap();
        };
        fail_next(&transfers, "b", Error::msg("Broken."));
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert_eq!(notices(&events).len(), 1);
        plug(&drive, &unplugged);
        transfers.refresh_files().await;
        assert!(transfers.lock().deleted.is_empty(), "the file isn't deleted");
        transfers.check(SystemTime::now() + backoff(1)).await;
        settle().await;
        assert_eq!(
            jobs(&transfers),
            [("b".into(), Status::Failed)],
            "nothing is tried without the drive"
        );
        let told = notices(&events);
        assert_eq!(told.len(), 1);
        assert!(told[0].1.starts_with("The backup folder isn't available."));
        plug(&unplugged, &drive);
        transfers.check(SystemTime::now() + backoff(1)).await;
        settle().await;
        assert_eq!(downloaded(&transfers), ["b"], "the drive still has the other one");
        std::fs::set_permissions(&volumes, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn a_deleted_file_is_restored_only_while_it_is_missing_and_wanted() {
        let one_at_a_time = Preferences {
            parallel: 1,
            ..restore()
        };
        let (transfers, _) = backing_up(vec![vec![capture("a"), capture("b")]], one_at_a_time).await;
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a", "b"]);
        let (path, trash) = (
            path_of(&transfers, "b"),
            transfers.backend.dir.path().join("trash"),
        );
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        std::fs::rename(&path, &trash).unwrap();
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        assert_eq!(
            jobs(&transfers),
            [("a".into(), Status::Running), ("b".into(), Status::Queued)]
        );
        // The file comes back before its turn.
        std::fs::rename(&trash, &path).unwrap();
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Running)]);
        transfers.configure(on()).await.unwrap();
        assert!(
            jobs(&transfers).is_empty(),
            "deleted files stay deleted after all"
        );
    }

    #[tokio::test]
    async fn remembers_where_older_versions_saved_backups() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], restore()).await;
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        let store = &transfers.backend.store;
        let mut old: serde_json::Value = store.load("captures-1.json").unwrap().unwrap();
        old.as_object_mut().unwrap().remove("folders");
        store.save("captures-1.json", &old).unwrap();
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        transfers.stop();
        transfers.start().await.unwrap();
        let archive = Archive::read(store, "captures-1.json").unwrap();
        assert!(archive.saved_in("a", &transfers.backend.folder(true).unwrap()));
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn odd_saved_settings_cannot_flood_xbox() {
        let (transfers, _) = fixture();
        let settings = json!({"preferences": {"since": 1, "minutes": 0, "parallel": 0}});
        transfers
            .backend
            .store
            .save("captures-1.json", &settings)
            .unwrap();
        transfers.backend.world().clips = vec![vec![capture("a")]];
        transfers.start().await.unwrap();
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(transfers.next_wait(SystemTime::now()).unwrap() > Duration::from_secs(50));
    }

    #[tokio::test]
    async fn failed_backups_are_tried_again_later() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        fail_next(&transfers, "a", Error::msg("Broken."));
        check(&transfers).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        assert!(notices(&events).is_empty());
        assert_eq!(transfers.overview().text, "Couldn't save 1 capture");
        assert!(transfers.next_wait(SystemTime::now()).unwrap() <= backoff(1));
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty(), "its wait isn't over");
        transfers.back_up_now();
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn a_capture_deleted_from_xbox_is_no_longer_backed_up() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        let gone = || Error::Gone("Gone.".into());
        fail_next(&transfers, "a", gone());
        check(&transfers).await;
        assert!(jobs(&transfers).is_empty() && notices(&events).is_empty());
        // Someone who asked for it gets an answer.
        fail_next(&transfers, "a", gone());
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        assert_eq!(notices(&events).len(), 1);
    }

    #[tokio::test]
    async fn a_failed_download_waits_for_the_user() {
        let (transfers, events) = fixture();
        transfers.start().await.unwrap();
        fail_next(&transfers, "a", Error::msg("Broken."));
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        let failed = (
            NoticeKind::Failed,
            "Couldn't save 1 capture. Retry it in Captures.".into(),
        );
        assert_eq!(notices(&events), [failed]);
        assert_eq!(transfers.lock().queue.jobs()[0].error.as_deref(), Some("Broken."));
        assert_eq!(transfers.next_wait(SystemTime::now()), None);
        transfers.retry("a").await;
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        // A second click that arrives late must not save it again.
        transfers.retry("a").await;
        settle().await;
        assert!(downloaded(&transfers).is_empty());
    }

    #[tokio::test]
    async fn deleting_a_capture_from_xbox_makes_room_for_the_next_download() {
        let (transfers, _) = backing_up(Vec::new(), Preferences::default()).await;
        let one_at_a_time = Preferences {
            parallel: 1,
            ..Default::default()
        };
        transfers.configure(one_at_a_time).await.unwrap();
        transfers.backend.gate.forget_permits(1000);
        transfers
            .save(vec![capture("deleted"), capture("next")])
            .await
            .unwrap();
        settle().await;
        transfers.forget(&["deleted".into()]).await;
        assert_eq!(jobs(&transfers), [("next".into(), Status::Running)]);
    }

    #[tokio::test]
    async fn a_file_that_came_back_is_not_saved_again_by_retry() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], restore()).await;
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        let path = path_of(&transfers, "a");
        let elsewhere = transfers.backend.dir.path().join("elsewhere");
        std::fs::rename(&path, &elsewhere).unwrap();
        fail_next(&transfers, "a", Error::msg("Broken."));
        check(&transfers).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        std::fs::rename(&elsewhere, &path).unwrap();
        assert_eq!(told(&events).0["a"], Status::Failed);
        transfers.retry("a").await;
        settle().await;
        assert!(downloaded(&transfers).is_empty() && jobs(&transfers).is_empty());
        let saved = [("a".to_string(), Status::Saved)];
        assert_eq!(told(&events), (BTreeMap::new(), saved.into()));
    }

    #[tokio::test]
    async fn a_file_that_comes_back_while_waiting_is_not_downloaded_again() {
        let (transfers, _) = fixture();
        transfers.start().await.unwrap();
        let one_at_a_time = Preferences {
            parallel: 1,
            ..Default::default()
        };
        transfers.configure(one_at_a_time).await.unwrap();
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        let (path, trash) = (
            path_of(&transfers, "a"),
            transfers.backend.dir.path().join("trash"),
        );
        std::fs::rename(&path, &trash).unwrap();
        transfers.backend.gate.forget_permits(1000);
        let items = ["large", "a", "next"].map(capture).to_vec();
        transfers.save(items).await.unwrap();
        std::fs::rename(&trash, &path).unwrap();
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(downloaded(&transfers), ["a", "large", "next"]);
        assert_eq!(path_of(&transfers, "a"), path);
        assert!(jobs(&transfers).is_empty());
    }

    #[tokio::test]
    async fn retrying_without_the_drive_does_not_restore_a_file_somewhere_else() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], restore()).await;
        let dir = transfers.backend.dir.path();
        let (drive, unplugged) = (dir.join("drive"), dir.join("unplugged"));
        std::fs::create_dir(&drive).unwrap();
        transfers.backend.world().backup_folder = drive.join("captures");
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        fail_next(&transfers, "a", Error::msg("Broken."));
        check(&transfers).await;
        std::fs::rename(&drive, &unplugged).unwrap();
        transfers.retry("a").await;
        settle().await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        assert!(downloaded(&transfers).is_empty());
        std::fs::rename(&unplugged, &drive).unwrap();
        transfers.retry("a").await;
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(path_of(&transfers, "a").starts_with(&drive));
    }

    #[tokio::test]
    async fn an_outdated_look_does_not_hide_a_restored_file() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], restore()).await;
        check(&transfers).await;
        let path = path_of(&transfers, "a");
        std::fs::remove_file(&path).unwrap();
        let before = transfers.lock().archive.clone();
        let found = before.look(None);
        assert!(found.missing.contains("a"));
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a", "a"]);
        assert_eq!(path_of(&transfers, "a"), path);
        let mut state = transfers.lock();
        transfers.update_files(&mut state, &before, &[&"a".to_string()], &found);
        assert!(state.deleted.is_empty() && state.files.contains_key("a"));
    }

    #[tokio::test]
    async fn looking_at_files_does_not_undo_a_restoration() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], restore()).await;
        check(&transfers).await;
        let path = path_of(&transfers, "a");
        std::fs::remove_file(&path).unwrap();
        // The new file has the old name already, but isn't in the history yet.
        transfers.backend.accounts.forget_permits(1000);
        check(&transfers).await;
        assert!(path.exists() && jobs(&transfers) == [("a".into(), Status::Running)]);
        transfers.refresh_files().await;
        transfers.backend.accounts.add_permits(1000);
        settle().await;
        assert!(path.exists());
        assert_eq!(path_of(&transfers, "a"), path);
    }

    #[tokio::test]
    async fn dismissing_failed_backups_does_not_lose_them() {
        let clips = vec![vec![capture("a")], vec![capture("b")]];
        let (transfers, _) = backing_up(clips, Preferences { minutes: 60, ..on() }).await;
        fail_next(&transfers, "b", Error::msg("Broken."));
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        transfers.dismiss_failed().await;
        assert!(jobs(&transfers).is_empty());
        assert!(transfers.next_wait(SystemTime::now()).unwrap() <= backoff(1));
        check(&transfers).await;
        assert_eq!(
            downloaded(&transfers),
            ["b"],
            "even though it is on an older page"
        );
    }

    #[tokio::test]
    async fn a_backup_steps_in_when_the_users_download_failed() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        fail_next(&transfers, "a", Error::msg("Broken."));
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(path_of(&transfers, "a").starts_with(transfers.backend.folder(true).unwrap()));
    }

    #[tokio::test]
    async fn every_failed_backup_is_tried_again_on_time() {
        let hourly = Preferences { minutes: 60, ..on() };
        let (transfers, _) = backing_up(vec![vec![capture("a"), capture("b")]], hourly).await;
        fail_next(&transfers, "a", Error::msg("Broken."));
        fail_next(&transfers, "b", Error::msg("Broken."));
        check(&transfers).await;
        // The next check comes just in time for the first one, but too early for the second.
        let first = transfers.lock().queue.next_retry().unwrap();
        transfers.check(first).await;
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(transfers.next_wait(SystemTime::now()).unwrap() <= backoff(1));
    }

    #[tokio::test]
    async fn a_check_that_keeps_failing_is_told_once_but_being_offline_is_not() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        let fail = async |error: Error, times: u32| {
            transfers.backend.world().listing = Some(error);
            for _ in 0..times {
                check(&transfers).await;
            }
            notices(&events)
        };
        assert!(fail(Error::Network("Offline.".into()), 20).await.is_empty());
        let refused = Error::msg("Xbox denied access.");
        assert!(fail(refused.clone(), QUIET_CHECKS - 1).await.is_empty());
        let told = (NoticeKind::Failed, "Xbox denied access.".to_string());
        assert_eq!(fail(refused, 5).await, [told]);
        // Something else is news again.
        let drive = transfers.backend.dir.path().join("drive");
        transfers.backend.world().backup_folder = drive.join("captures");
        check(&transfers).await;
        assert!(notices(&events)[0]
            .1
            .starts_with("The backup folder isn't available."));
    }

    #[tokio::test]
    async fn a_request_does_not_carry_over_to_the_next_account() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], Preferences::default()).await;
        // The files take a while to look at, and someone else signs in meanwhile.
        let looking = transfers.looking.lock().await;
        let request = tokio::spawn({
            let transfers = transfers.clone();
            async move { transfers.save_matching(Selection::default()).await }
        });
        settle().await;
        transfers.stop();
        transfers.backend.world().account = Some((2, "captures-2.json".into()));
        transfers.start().await.unwrap();
        drop(looking);
        assert_eq!(request.await.unwrap(), Err(Error::Canceled));
        assert!(jobs(&transfers).is_empty() && !transfers.lock().status.collecting);
        assert!(transfers.backend.world().listed.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn turning_on_backups_does_not_carry_over_to_the_next_account() {
        let (transfers, _) = fixture();
        transfers.start().await.unwrap();
        let stuck = |folder| *transfers.backend.stuck.lock().unwrap() = folder;
        stuck(transfers.backend.folder(true).ok());
        let request = tokio::spawn({
            let transfers = transfers.clone();
            async move { transfers.configure(on()).await }
        });
        // The drive takes a while to answer, and someone else signs in meanwhile.
        let waiting = transfers.backend.waiting.notified();
        let waited = tokio::time::timeout(Duration::from_secs(5), waiting).await;
        transfers.stop();
        transfers.backend.world().account = Some((2, "captures-2.json".into()));
        transfers.start().await.unwrap();
        stuck(None);
        assert!(waited.is_ok());
        assert_eq!(request.await.unwrap(), Err(Error::Canceled));
        assert!(!transfers.overview().backing_up);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn backups_cannot_be_turned_on_while_the_history_becomes_unreadable() {
        let (transfers, _) = fixture();
        transfers.start().await.unwrap();
        let stuck = |folder| *transfers.backend.stuck.lock().unwrap() = folder;
        stuck(transfers.backend.folder(true).ok());
        let request = tokio::spawn({
            let transfers = transfers.clone();
            async move { transfers.configure(on()).await }
        });
        let waiting = transfers.backend.waiting.notified();
        let waited = tokio::time::timeout(Duration::from_secs(5), waiting).await;
        // Another attempt to load it fails before the drive answers.
        transfers.lock().status.manual_only = true;
        stuck(None);
        assert!(waited.is_ok());
        assert!(request.await.unwrap().is_err());
        assert_eq!(transfers.lock().status.preferences, Preferences::default());
    }

    #[tokio::test]
    async fn backups_need_a_confirmed_folder_when_they_are_turned_on() {
        let (transfers, _) = backing_up(vec![], on()).await;
        let confirmed = || transfers.backend.world().confirmed;
        assert_eq!(confirmed(), 1);
        // Other changes don't have to wait for a slow drive.
        transfers.configure(restore()).await.unwrap();
        transfers.configure(Preferences::default()).await.unwrap();
        assert_eq!(confirmed(), 1);
        let unplugged = transfers.backend.dir.path().join("drive/backup");
        transfers.backend.world().backup_folder = unplugged;
        assert!(transfers.configure(on()).await.is_err());
        assert!(confirmed() == 2 && !transfers.overview().backing_up);
    }

    #[tokio::test]
    async fn a_new_backup_folder_does_not_restore_files_from_the_old_one() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], restore()).await;
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        // Its drive isn't needed any more, or it was moved to the new place as a whole.
        std::fs::remove_dir_all(transfers.backend.folder(true).unwrap()).unwrap();
        let dir = transfers.backend.dir.path();
        // The last one contained the old folder.
        for new in [dir.join("new"), dir.to_owned()] {
            transfers.backend.world().backup_folder = new;
            transfers.folder_changed();
            check(&transfers).await;
            assert!(downloaded(&transfers).is_empty() && jobs(&transfers).is_empty());
        }
    }

    #[tokio::test]
    async fn restored_files_get_their_old_names_back() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        check(&transfers).await;
        let name = path_of(&transfers, "a");
        std::fs::remove_file(&name).unwrap();
        // Another capture with the same name must not take it over.
        transfers.backend.world().clips[0].push(capture("b"));
        check(&transfers).await;
        assert_ne!(path_of(&transfers, "b"), name);
        transfers.configure(restore()).await.unwrap();
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a", "b", "a"]);
        assert_eq!(path_of(&transfers, "a"), name);
    }

    #[tokio::test]
    async fn a_drive_that_disappears_does_not_get_a_local_copy() {
        let one_at_a_time = Preferences { parallel: 1, ..on() };
        let (transfers, _) = backing_up(vec![vec![capture("a"), capture("b")]], one_at_a_time).await;
        let drive = transfers.backend.dir.path().join("drive");
        std::fs::create_dir(&drive).unwrap();
        transfers.backend.world().backup_folder = drive.join("captures");
        // One of them is waiting for an answer from Xbox when it happens.
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        std::fs::remove_dir_all(&drive).unwrap();
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(
            jobs(&transfers),
            [("a".into(), Status::Failed), ("b".into(), Status::Failed)]
        );
        assert!(downloaded(&transfers).is_empty() && !drive.exists());
    }

    #[tokio::test]
    async fn xbox_is_not_asked_for_files_that_have_nowhere_to_go() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        let drive = transfers.backend.dir.path().join("drive");
        std::fs::create_dir(&drive).unwrap();
        transfers.backend.world().backup_folder = drive.join("captures");
        fail_next(&transfers, "a", Error::Network("Offline.".into()));
        check(&transfers).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Queued)]);
        std::fs::remove_dir_all(&drive).unwrap();
        transfers.backend.world().listed.clear();
        transfers.next_wait(SystemTime::now() + pause(1));
        settle().await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        assert!(transfers.backend.world().listed.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_drive_that_does_not_answer_holds_up_nothing_else() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        let old = transfers.backend.folder(true).unwrap();
        let stuck = |folder| *transfers.backend.stuck.lock().unwrap() = folder;
        stuck(Some(old));
        let schedule = tokio::spawn(transfers.clone().run());
        while !transfers.lock().status.checking {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        // The only worker thread is waiting for the drive now.
        let others = tokio::spawn({
            let transfers = transfers.clone();
            async move {
                transfers.save(vec![capture("b")]).await.unwrap();
                transfers.cancel(None).await;
                transfers.overview()
            }
        });
        let done = tokio::time::timeout(Duration::from_secs(5), others).await;
        let schedule_waits = transfers.lock().status.checking;
        // Nobody needs that drive any more once the user chooses another folder.
        let new = transfers.backend.dir.path().join("new");
        transfers.backend.world().backup_folder.clone_from(&new);
        transfers.folder_changed();
        let backup = async {
            while !transfers.lock().files.contains_key("a") {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let backed_up = tokio::time::timeout(Duration::from_secs(5), backup).await;
        stuck(None);
        assert!(done.is_ok() && schedule_waits && backed_up.is_ok());
        assert!(path_of(&transfers, "a").starts_with(new));
        schedule.abort();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_users_downloads_do_not_wait_for_the_backup_drive() {
        let (transfers, _) = backing_up(vec![], restore()).await;
        let save = || {
            let transfers = transfers.clone();
            let saved = tokio::spawn(async move {
                transfers.save(vec![capture("a")]).await.unwrap();
                while transfers.lock().queue.busy() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            });
            tokio::time::timeout(Duration::from_secs(5), saved)
        };
        assert!(save().await.is_ok());
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        let stuck = |folder| *transfers.backend.stuck.lock().unwrap() = folder;
        stuck(transfers.backend.folder(true).ok());
        let saved = save().await;
        stuck(None);
        assert!(saved.is_ok() && path_of(&transfers, "a").exists());
        assert_eq!(downloaded(&transfers), ["a", "a"]);
    }

    #[tokio::test]
    async fn a_check_can_be_given_up_while_it_waits_for_a_drive() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], restore()).await;
        check(&transfers).await;
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        let folder = transfers.backend.folder(true).unwrap();
        *transfers.backend.stuck.lock().unwrap() = Some(folder.clone());
        let answer = std::thread::spawn({
            let transfers = transfers.clone();
            move || {
                std::thread::sleep(Duration::from_millis(500));
                *transfers.backend.stuck.lock().unwrap() = None;
            }
        });
        let search = transfers.find_new(1, true, folder);
        let given_up = tokio::time::timeout(Duration::from_millis(50), search).await;
        answer.join().unwrap();
        assert!(given_up.is_err());
    }

    #[tokio::test]
    async fn changed_settings_drop_backups_but_not_the_users_downloads() {
        let (transfers, _) = backing_up(vec![vec![capture("clip")]], on()).await;
        transfers.backend.world().screenshots = vec![vec![screenshot("shot")]];
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        transfers.save(vec![screenshot("mine")]).await.unwrap();
        assert_eq!(jobs(&transfers).len(), 3);
        let clips = Preferences {
            kind: Some(CaptureKind::Clip),
            ..on()
        };
        transfers.configure(clips).await.unwrap();
        let ids = |transfers| jobs(transfers).into_iter().map(|job| job.0).collect::<Vec<_>>();
        assert_eq!(ids(&transfers), ["clip", "mine"]);
        // Changing them back is enough to get the capture after all.
        transfers.configure(on()).await.unwrap();
        check(&transfers).await;
        assert_eq!(ids(&transfers), ["clip", "mine", "shot"]);
        transfers.configure(Preferences::default()).await.unwrap();
        assert_eq!(ids(&transfers), ["mine"]);
        assert_eq!(transfers.next_wait(SystemTime::now()), None);
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(downloaded(&transfers), ["mine"]);
    }

    #[tokio::test]
    async fn a_new_backup_folder_applies_to_running_backups() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        transfers.save(vec![capture("mine")]).await.unwrap();
        let old = transfers.backend.folder(true).unwrap();
        let new = transfers.backend.dir.path().join("new");
        transfers.backend.world().backup_folder.clone_from(&new);
        transfers.folder_changed();
        assert_eq!(jobs(&transfers), [("mine".into(), Status::Running)]);
        assert_eq!(transfers.next_wait(SystemTime::now()), Some(Duration::ZERO));
        transfers.backend.gate.add_permits(1000);
        check(&transfers).await;
        assert_eq!((files_in(&old), files_in(&new)), (0, 1));
        assert_eq!(downloaded(&transfers), ["mine", "a"]);
    }

    #[tokio::test]
    async fn a_backup_that_ends_too_late_does_not_stay_in_the_old_folder() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        transfers.backend.accounts.forget_permits(1000);
        check(&transfers).await;
        let old = transfers.backend.folder(true).unwrap();
        let new = transfers.backend.dir.path().join("new");
        assert_eq!(files_in(&old), 1, "only the history is missing");
        // The folder is chosen, but the downloads haven't heard about it yet.
        transfers.backend.world().backup_folder.clone_from(&new);
        transfers.backend.accounts.add_permits(1000);
        settle().await;
        assert!(files_in(&old) == 0 && jobs(&transfers).is_empty());
        transfers.folder_changed();
        check(&transfers).await;
        assert_eq!((files_in(&old), files_in(&new)), (0, 1));
    }

    #[tokio::test]
    async fn signing_out_stops_and_forgets_everything() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Running)]);
        transfers.stop();
        transfers.backend.world().account = None;
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert!(downloaded(&transfers).is_empty() && jobs(&transfers).is_empty());
        assert!(!transfers.lock().status.ready);
        assert_eq!(transfers.overview().text, "Signed out");
        assert_eq!(transfers.start().await, Err(Error::Canceled));
        // Another account has its own settings and history.
        transfers.backend.world().account = Some((2, "captures-2.json".into()));
        transfers.start().await.unwrap();
        assert_eq!(transfers.lock().status.preferences.since, None);
        assert!(notices(&events).is_empty());
        transfers.shutdown().await;
    }

    #[tokio::test]
    async fn starting_again_keeps_running_downloads() {
        let (transfers, _) = fixture();
        let (first, second) = tokio::join!(transfers.start(), transfers.start());
        assert_eq!((first, second), (Ok(()), Ok(())));
        transfers.backend.gate.forget_permits(1000);
        transfers.save(vec![capture("a")]).await.unwrap();
        transfers.start().await.unwrap();
        assert_eq!(jobs(&transfers), [("a".into(), Status::Running)]);
        let mut snapshot = None;
        transfers.watch(|event| snapshot = Some(event));
        let Some(Event::Snapshot { jobs, status, .. }) = snapshot else {
            panic!("a window starts from a snapshot");
        };
        assert!(jobs.len() == 1 && status.ready);
    }

    #[tokio::test]
    async fn an_unreadable_history_is_kept_and_only_stops_backups() {
        let (transfers, _) = fixture();
        let store = &transfers.backend.store;
        store.ensure_dir().unwrap();
        let file = store.path("captures-1.json");
        std::fs::write(&file, b"{broken").unwrap();
        assert!(transfers.start().await.is_err());
        assert!(transfers.lock().status.manual_only);
        assert!(transfers.configure(on()).await.is_err());
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert!(downloaded(&transfers).is_empty(), "known until the app closes");
        // Downloads can wait for a new sign-in without it, too.
        fail_next(&transfers, "b", Error::SignInRequired("Sign in again.".into()));
        transfers.save(vec![capture("b")]).await.unwrap();
        settle().await;
        assert!(transfers.start().await.is_err());
        settle().await;
        assert_eq!(downloaded(&transfers), ["b"]);
        assert_eq!(std::fs::read(&file).unwrap(), b"{broken");
        std::fs::remove_file(&file).unwrap();
        transfers.start().await.unwrap();
        assert!(!transfers.lock().status.manual_only);
        // The recovered history knows about downloads from the time without it.
        transfers.backend.world().clips = vec![vec![capture("a")]];
        transfers.configure(on()).await.unwrap();
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());
        let archive = Archive::read(&transfers.backend.store, "captures-1.json").unwrap();
        assert!(archive.files.contains_key("a"));
    }

    #[tokio::test]
    async fn saves_a_selection_across_pages() {
        let mut other = capture("other");
        other.title_name = "Forza".into();
        let clips = vec![
            vec![capture("a"), other],
            vec![capture("a"), capture("b"), capture("no")],
        ];
        let (transfers, _) = fixture();
        transfers.backend.world().clips = clips;
        transfers.backend.world().screenshots = vec![vec![screenshot("shot")]];
        transfers.start().await.unwrap();
        transfers.save(vec![capture("b")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["b"]);
        let selection = json!({"kind": "clip", "game": "Halo", "titleId": null, "excluded": ["no"]});
        let selection: Selection = serde_json::from_value(selection).unwrap();
        assert_eq!(transfers.save_matching(selection).await, Ok(1));
        settle().await;
        assert_eq!(
            downloaded(&transfers),
            ["a"],
            "saved and deselected captures are left out"
        );
        assert_eq!(transfers.save_matching(Selection::default()).await, Ok(3));
        settle().await;
        assert_eq!(downloaded(&transfers), ["other", "no", "shot"]);
        transfers.lock().status.collecting = true;
        assert!(transfers.save_matching(Selection::default()).await.is_err());
        // Canceling everything also ends the search.
        transfers.cancel(None).await;
        assert!(!transfers.lock().status.collecting);
    }

    #[tokio::test]
    async fn the_schedule_runs_without_a_window() {
        let (transfers, _) = backing_up(vec![vec![capture("a")]], on()).await;
        let schedule = tokio::spawn(transfers.clone().run());
        for _ in 0..100 {
            if transfers.lock().files.contains_key("a") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(downloaded(&transfers), ["a"]);
        let wait = transfers.next_wait(SystemTime::now()).unwrap();
        assert!(wait > Duration::from_secs(290) && wait <= Duration::from_secs(300));
        schedule.abort();
    }

    #[test]
    fn timers_follow_the_clock() {
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let timer = Timer::new(now, Duration::from_secs(60));
        assert_eq!(timer.left(now + Duration::from_secs(20)), Duration::from_secs(40));
        assert_eq!(timer.left(now + Duration::from_secs(9000)), Duration::ZERO);
        assert_eq!(timer.left(now - Duration::from_secs(9000)), Duration::ZERO);
        let pauses: Vec<_> = (1..=8).map(|drops| pause(drops).as_secs()).collect();
        assert_eq!(pauses, [5, 10, 20, 40, 80, 160, 300, 300]);
    }

    #[test]
    fn events_have_the_shape_the_ui_expects() {
        let event = |event: Event| serde_json::to_value(event).unwrap();
        let status = BackupStatus::default();
        assert_eq!(
            event(Event::Status { status }),
            json!({"type": "status", "status": {
                "ready": false, "manualOnly": false, "checking": false, "collecting": false,
                "offline": false, "lastCheck": null, "problem": null,
                "preferences": {"since": null, "kind": null, "minutes": 5, "parallel": 2,
                    "folders": "flat", "dateFirst": false, "notify": true, "restoreDeleted": false},
            }})
        );
        let mut queue = Queue::default();
        queue.add(capture("a"), true);
        let job = event(Event::Jobs {
            jobs: queue.jobs().to_vec(),
        });
        assert_eq!(job["type"], "jobs");
        assert_eq!(job["jobs"][0]["item"]["id"], "a");
        let fields: Vec<_> = job["jobs"][0].as_object().unwrap().keys().collect();
        assert_eq!(
            fields,
            ["automatic", "bytes", "error", "item", "rate", "status", "total"]
        );
        assert_eq!(job["jobs"][0]["status"], "queued");
        let saved = SavedCapture {
            path: "b.mp4".into(),
            item: capture("b"),
        };
        let item = serde_json::to_value(capture("b")).unwrap();
        let files = BTreeMap::from([("a".into(), None), ("b".into(), Some(saved))]);
        assert_eq!(
            event(Event::Files { files }),
            json!({"type": "files", "files": {"a": null, "b": {"path": "b.mp4", "item": item}}})
        );
        let kind = NoticeKind::SignInRequired;
        let text = "Sign in again.".into();
        assert_eq!(
            event(Event::Notice { kind, text }),
            json!({"type": "notice", "kind": "signInRequired", "text": "Sign in again."})
        );
    }
}
