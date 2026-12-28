//! Saves captures with or without a window: the download queue, backup checks and their schedule.
//!
//! All state sits behind one mutex that is never held across an await. Events are reported while
//! it is held, so they arrive in order; `report` must return quickly and never call back in here.
//! Files are moved into place while it is held, too. A slow drive can make that take a while, so
//! the main thread must not wait for it.

use crate::config::{Config, BACKUP_FOLDER_FILE};
use crate::downloads::{self, folder_available, Archive, PendingFile, Preferences};
use crate::queue::{backoff, Job, Queue, Status};
use crate::xbox::captures::{Capture, CaptureChunk, CaptureKind, PageCursor};
use crate::xbox::service::XboxService;
use crate::xbox::storage::Store;
use crate::xbox::{log, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

/// Async timers stand still while the computer sleeps, so the schedule looks at the clock this often.
const CLOCK_STEP: Duration = Duration::from_secs(30);
/// Checks normally stop at the first page without news. This often they look at every page.
const FULL_CHECK: Duration = Duration::from_secs(3600);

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
    fn page(
        &self,
        kind: CaptureKind,
        cursor: &PageCursor,
    ) -> impl Future<Output = Result<CaptureChunk>> + Send;
    /// The capture as Xbox describes it, with a link that hasn't expired.
    fn fresh(&self, item: &Capture) -> impl Future<Output = Result<Capture>> + Send;
    fn download(
        &self,
        item: &Capture,
        root: &Path,
        prefs: &Preferences,
        progress: impl Fn(u64, Option<u64>) + Send,
    ) -> impl Future<Output = Result<PendingFile>> + Send;
    /// Runs `publish` unless the account changed since `session`.
    fn commit(
        &self,
        session: u64,
        publish: impl FnOnce() -> Result<()> + Send,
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

/// What changed. A new listener starts from a `Snapshot`.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    Snapshot {
        jobs: Vec<Job>,
        files: BTreeMap<String, PathBuf>,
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
        files: BTreeMap<String, Option<PathBuf>>,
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
    archive: Archive,
    queue: Queue,
    /// Saved files that are still on disk, as last reported.
    files: BTreeMap<String, PathBuf>,
    status: BackupStatus,
    /// When the next backup check runs.
    due: Option<Timer>,
    /// When a check looks at every page again.
    full: Option<Timer>,
    /// Failed checks in a row.
    failures: u32,
    /// Pauses downloads after a lost connection.
    hold: Option<Timer>,
    /// Pauses in a row.
    drops: u32,
    /// The user asked for the next check and wants to hear if it fails.
    asked: bool,
    /// What the user was told about the current problem, so they aren't told twice.
    told: Option<NoticeKind>,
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
    }

    /// Brings the next check forward if it is further away than `wait`.
    fn check_within(&mut self, wait: Duration, now: SystemTime) {
        if self.due.is_some_and(|due| due.left(now) > wait) {
            self.due = Some(Timer::new(now, wait));
        }
    }

    fn is_new(&self, item: &Capture) -> bool {
        !self.queue.blocks(&item.id) && self.archive.needs(item, &self.status.preferences)
    }

    fn snapshot(&self) -> Event {
        Event::Snapshot {
            jobs: self.queue.jobs().to_vec(),
            files: self.files.clone(),
            status: self.status.clone(),
        }
    }

    fn overview(&self) -> Overview {
        let count = |matching: fn(&Job) -> bool| self.queue.jobs().iter().filter(|job| matching(job)).count();
        let active = count(Job::active);
        let failed = count(|job| job.status == Status::Failed);
        let text = if self.session.is_none() {
            "Signed out".into()
        } else if active > 0 && self.hold.is_some() {
            "Connection lost, trying again soon".into()
        } else if active > 0 {
            format!("Saving {}", captures(active))
        } else if self.status.manual_only {
            "Couldn't read the download history".into()
        } else if !self.backing_up() {
            "Capture backup is off".into()
        } else if self.status.problem.is_some() && self.due.is_none() {
            "Sign in again to resume backups".into()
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
            percent: self.queue.percent().filter(|_| self.hold.is_none()),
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

pub struct Transfers<B: Backend> {
    backend: B,
    state: Mutex<State>,
    /// Held while looking at the saved files.
    look: tokio::sync::Mutex<()>,
    wake: Notify,
    report: Box<dyn Fn(Event) + Send + Sync>,
}

impl<B: Backend> Transfers<B> {
    pub fn new(backend: B, report: impl Fn(Event) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            backend,
            state: Mutex::default(),
            look: tokio::sync::Mutex::default(),
            wake: Notify::new(),
            report: Box::new(report),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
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

    pub fn overview(&self) -> Overview {
        self.lock().overview()
    }

    /// Hands `attach` everything known so far. Nothing else is reported until it returns.
    pub fn watch(&self, attach: impl FnOnce(Event)) {
        attach(self.lock().snapshot());
    }

    /// Loads the signed-in account's history and starts backing up. Does nothing when that
    /// already happened, so it is safe to call whenever a window opens.
    pub async fn start(&self) -> Result<()> {
        let (session, name) = self.backend.account().await?;
        let epoch = {
            let state = self.lock();
            if state.session == Some(session) && !state.status.manual_only {
                return Ok(());
            }
            state.epoch
        };
        let store = self.backend.store().clone();
        let file = name.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            let archive = Archive::read(&store, &file)?;
            let files = present(&archive);
            Ok((archive, files))
        })
        .await
        .unwrap_or_else(|_| Err(Error::msg("Could not read the capture archive.")));
        let mut state = self.lock();
        if state.session == Some(session) {
            // Someone else was faster, and may have saved something since.
            if !state.status.manual_only {
                return Ok(());
            }
        } else if state.epoch == epoch {
            Self::reset(&mut state);
            state.session = Some(session);
            state.name = name;
        } else {
            return Err(Error::Canceled);
        }
        state.status.ready = true;
        state.status.manual_only = loaded.is_err();
        state.status.problem = loaded.as_ref().err().map(ToString::to_string);
        let result = loaded.map(|(archive, files)| {
            state.status.preferences = archive.preferences.clone().unwrap_or_default().sanitize();
            state.archive = archive;
            state.files.extend(files);
        });
        state.check_soon();
        (self.report)(state.snapshot());
        self.wake.notify_one();
        result
    }

    /// Signed out: stops all work and forgets the account.
    pub fn stop(&self) {
        let mut state = self.lock();
        Self::reset(&mut state);
        (self.report)(state.snapshot());
    }

    /// Stops all work before the app exits and waits until partial downloads are removed.
    pub async fn shutdown(&self) {
        let tasks = Self::reset(&mut self.lock());
        while tasks.iter().any(|task| !task.is_finished()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn reset(state: &mut State) -> Vec<AbortHandle> {
        let tasks = state.queue.stop();
        *state = State {
            epoch: state.epoch + 1,
            queue: std::mem::take(&mut state.queue),
            ..Default::default()
        };
        tasks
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
            self.resume(&mut state);
        }
        let timers = [state.due, state.hold];
        timers.iter().flatten().map(|timer| timer.left(now)).min()
    }

    fn resume(self: &Arc<Self>, state: &mut State) {
        if state.hold.take().is_some() {
            state.status.offline = false;
            self.report_status(state);
            self.pump(state);
        }
    }

    /// "Back up now": checks every page right away and reports problems.
    pub async fn back_up_now(&self) {
        self.refresh_files().await;
        let mut state = self.lock();
        self.report_removed(state.queue.forgive());
        state.check_soon();
        state.asked = true;
        self.wake.notify_one();
    }

    async fn check(self: &Arc<Self>, now: SystemTime) {
        let (session, full, asked) = {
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
            (session, full, asked)
        };
        let folder = self.require_backup_folder();
        let folder_missing = folder.is_err();
        let result = match folder {
            Ok(()) => {
                self.retry_due(now);
                self.find_new(session, full).await
            }
            Err(error) => Err(error),
        };
        let mut state = self.lock();
        if state.session != Some(session) {
            return;
        }
        state.status.checking = false;
        match result {
            Ok(()) => {
                state.failures = 0;
                state.drops = 0;
                state.told = None;
                state.status.problem = None;
                state.status.last_check = millis(SystemTime::now());
                // Xbox answers again, so there is no reason to keep waiting.
                self.resume(&mut state);
            }
            // Backup was turned off meanwhile.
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
                    let text = match error {
                        Error::Network(_) => "Can't reach Xbox. Check your connection.".into(),
                        error => error.to_string(),
                    };
                    state.status.problem = Some(text.clone());
                    // Usually this is retried quietly: brief network trouble isn't news.
                    if asked || folder_missing {
                        self.tell(&mut state, NoticeKind::Failed, text, asked);
                    }
                }
            }
        }
        self.report_status(&state);
        self.settle(&mut state);
    }

    /// Backups pause until the user signs in again.
    fn sign_in_required(&self, state: &mut State, text: String, asked: bool) {
        state.due = None;
        state.status.problem = Some(text.clone());
        self.report_status(state);
        self.tell(state, NoticeKind::SignInRequired, text, asked);
    }

    /// Reports a lasting problem: once, unless the user asks again.
    fn tell(&self, state: &mut State, kind: NoticeKind, text: String, asked: bool) {
        if asked || state.told != Some(kind) {
            state.told = Some(kind);
            (self.report)(Event::Notice { kind, text });
        }
    }

    /// Without its folder every backup would fail, so ask for it once instead.
    fn require_backup_folder(&self) -> Result<()> {
        if folder_available(&self.backend.folder(true)?) {
            return Ok(());
        }
        Err(Error::msg(
            "The backup folder isn't available. Reconnect its drive or choose another folder in Settings.",
        ))
    }

    fn retry_due(self: &Arc<Self>, now: SystemTime) {
        let mut state = self.lock();
        let jobs = state.queue.retry_due(now);
        if !jobs.is_empty() {
            (self.report)(Event::Jobs { jobs });
            self.pump(&mut state);
        }
    }

    async fn find_new(self: &Arc<Self>, session: u64, full: bool) -> Result<()> {
        let only = self.lock().status.preferences.kind;
        for kind in CaptureKind::ALL {
            if only.is_some_and(|only| only != kind) {
                continue;
            }
            self.each_page(kind, |items| {
                let mut state = self.lock();
                if state.session != Some(session) || !state.backing_up() {
                    return Err(Error::Canceled);
                }
                Ok(self.queue_new(&mut state, &items) > 0 || full)
            })
            .await?;
        }
        Ok(())
    }

    /// Visits the pages of one kind until `visit` returns false or there are no more.
    async fn each_page(
        &self,
        kind: CaptureKind,
        mut visit: impl FnMut(Vec<Capture>) -> Result<bool> + Send,
    ) -> Result<()> {
        let mut cursor = PageCursor::default();
        let mut visited = HashSet::new();
        loop {
            let page = self.backend.page(kind, &cursor).await?;
            let more = visit(page.items)?;
            let Some(next) = page.next.filter(|_| more) else {
                return Ok(());
            };
            // Pages can overlap completely while captures upload; only a repeated cursor is stuck.
            let key = next.continuation.clone().unwrap_or(format!("skip:{}", next.skip));
            if visited.len() >= 1000 || !visited.insert(key) {
                return Err(Error::msg("Xbox paging stalled. Try again later."));
            }
            cursor = next;
        }
    }

    /// Captures the UI just loaded don't have to wait for the next check.
    pub async fn observe(self: &Arc<Self>, items: &[Capture]) {
        let news = {
            let state = self.lock();
            // Without a due check, backups wait for the user to sign in again.
            state.due.is_some() && items.iter().any(|item| state.is_new(item))
        };
        // The next check tells the user when the folder is missing.
        if news && self.require_backup_folder().is_ok() {
            self.queue_new(&mut self.lock(), items);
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
        let mut state = self.lock();
        if !state.status.ready {
            return Err(Error::msg("Capture history isn't ready. Try again shortly."));
        }
        // Someone is waiting, so try now even after a lost connection.
        self.resume(&mut state);
        let mut missing = Vec::new();
        let mut files = BTreeMap::new();
        let mut jobs = Vec::new();
        for item in items {
            let saved = if state.status.manual_only {
                state.files.get(&item.id).filter(|path| path.is_file())
            } else {
                state.archive.saved(&item.id)
            };
            if let Some(path) = saved.cloned() {
                state.files.insert(item.id.clone(), path.clone());
                files.insert(item.id.clone(), Some(path));
                jobs.extend(state.queue.add_saved(item).cloned());
            } else {
                missing.push(item);
            }
        }
        if !files.is_empty() {
            (self.report)(Event::Files { files });
            (self.report)(Event::Jobs { jobs });
        }
        self.queue(&mut state, missing.into_iter(), false);
        Ok(())
    }

    /// Queues every capture that matches a selection, across all pages. Returns how many.
    pub async fn save_matching(self: &Arc<Self>, selection: Selection) -> Result<usize> {
        self.refresh_files().await;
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
        let result = self.collect(session, search, &selection).await;
        let mut state = self.lock();
        if state.session == session && state.search == search {
            state.status.collecting = false;
            self.report_status(&state);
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
        let mut seen = HashSet::new();
        let mut count = 0;
        for kind in CaptureKind::ALL {
            if selection.kind.is_some_and(|only| only != kind) {
                continue;
            }
            self.each_page(kind, |items| {
                let mut state = self.lock();
                if state.session != session || state.search != search {
                    return Err(Error::Canceled);
                }
                let chosen: Vec<_> = items
                    .into_iter()
                    .filter(|item| selection.matches(item) && !state.files.contains_key(&item.id))
                    .filter(|item| seen.insert(item.id.clone()))
                    .collect();
                count += self.queue(&mut state, chosen.into_iter(), false);
                Ok(true)
            })
            .await?;
        }
        Ok(count)
    }

    /// Tries a failed or canceled download again.
    pub async fn retry(self: &Arc<Self>, id: &str) {
        let mut state = self.lock();
        // A backup that the settings no longer ask for becomes the user's own download.
        let automatic = state.queue.jobs().iter().any(|job| {
            job.item.id == id && job.automatic && state.archive.needs(&job.item, &state.status.preferences)
        });
        if let Some(job) = state.queue.retry(id, automatic).cloned() {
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
        let jobs: Vec<Job> = ids
            .iter()
            .filter_map(|id| state.queue.cancel(id).cloned())
            .collect();
        if !jobs.is_empty() {
            (self.report)(Event::Jobs { jobs });
        }
        self.settle(&mut state);
    }

    /// These captures were deleted from Xbox, so there is nothing left to download.
    pub async fn forget(&self, ids: &[String]) {
        let mut state = self.lock();
        self.report_removed(
            state
                .queue
                .discard(|job| job.status != Status::Saved && ids.contains(&job.item.id)),
        );
    }

    /// Removes finished downloads from the list. Files stay.
    pub async fn clear(&self) {
        let mut state = self.lock();
        self.report_removed(state.queue.discard(|job| !job.active()));
    }

    pub async fn configure(self: &Arc<Self>, preferences: Preferences) -> Result<()> {
        let preferences = preferences.sanitize();
        let mut state = self.lock();
        if !state.status.ready || state.status.manual_only {
            return Err(Error::msg("Capture history isn't ready. Try again shortly."));
        }
        let mut archive = state.archive.clone();
        archive.preferences = Some(preferences.clone());
        self.backend.store().save(&state.name, &archive)?;
        state.archive = archive;
        let old = std::mem::replace(&mut state.status.preferences, preferences.clone());
        let schedule = |prefs: &Preferences| (prefs.since, prefs.kind, prefs.minutes, prefs.restore_deleted);
        if schedule(&old) != schedule(&preferences) {
            state.check_soon();
            if preferences.since.is_none() {
                state.status.problem = None;
            }
        }
        let State { queue, archive, .. } = &mut *state;
        self.report_removed(queue.discard(|job| {
            job.automatic
                && (job.active() || job.status == Status::Failed)
                && !archive.needs(&job.item, &preferences)
        }));
        self.report_status(&state);
        self.settle(&mut state);
        self.wake.notify_one();
        Ok(())
    }

    /// The backup folder changed.
    pub fn folder_changed(&self) {
        let mut state = self.lock();
        state.told = None;
        state.check_soon();
        self.wake.notify_one();
    }

    /// Like `refresh_files`, unless a slow drive is still busy with the last look.
    pub async fn refresh_files_if_idle(&self) {
        if self.look.try_lock().is_ok() {
            self.refresh_files().await;
        }
    }

    /// Looks for saved files that were deleted or came back since the last look.
    pub async fn refresh_files(&self) {
        let _look = self.look.lock().await;
        let (session, archive) = {
            let state = self.lock();
            if !state.status.ready || state.status.manual_only {
                return;
            }
            (state.session, state.archive.clone())
        };
        let Ok((archive, found)) = tokio::task::spawn_blocking(move || {
            let found = present(&archive);
            (archive, found)
        })
        .await
        else {
            return;
        };
        let mut state = self.lock();
        if state.session != session {
            return;
        }
        let mut files = BTreeMap::new();
        for (id, path) in &archive.files {
            // Leave out what was saved again while we looked.
            if state.archive.files.get(id) != Some(path) {
                continue;
            }
            let now = found.get(id);
            if state.files.get(id) != now {
                files.insert(id.clone(), now.cloned());
                match now {
                    Some(path) => state.files.insert(id.clone(), path.clone()),
                    None => state.files.remove(id),
                };
            }
        }
        if files.is_empty() {
            return;
        }
        self.report_removed(
            state
                .queue
                .discard(|job| job.status == Status::Saved && files.get(&job.item.id) == Some(&None)),
        );
        (self.report)(Event::Files { files });
    }

    /// Starts waiting downloads while there is room.
    fn pump(self: &Arc<Self>, state: &mut State) {
        let Some(session) = state.session.filter(|_| state.hold.is_none()) else {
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
        let mut state = self.lock();
        if state.session != Some(session) {
            return;
        }
        let now = SystemTime::now();
        match result {
            Ok(()) => {
                state.drops = 0;
                self.resume(&mut state);
            }
            // The settings changed or the file came back. The next check decides again.
            Err(Error::Canceled) => self.report_removed(state.queue.discard_run(run)),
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
            Err(error) => {
                let job = state.queue.fail(run, error.to_string(), now).cloned();
                self.report_ended(&mut state, job, now);
                if let Error::SignInRequired(text) = error {
                    self.sign_in_required(&mut state, text, false);
                }
            }
        }
        self.settle(&mut state);
    }

    /// Reports an attempt that didn't work out. A failed backup makes the next check come sooner.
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
        // The UI only names a capture. Its link and dates come from Xbox.
        let item = self.backend.fresh(item).await?;
        let prefs = {
            let state = self.lock();
            let prefs = &state.status.preferences;
            if automatic && !state.archive.needs(&item, prefs) {
                return Err(Error::Canceled);
            }
            prefs.clone()
        };
        let folder = self.backend.folder(automatic)?;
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
        let file = self.backend.download(&item, &folder, &prefs, progress).await?;
        self.backend
            .commit(session, || self.publish(run, automatic, &item, file))
            .await
    }

    /// Moves a finished download into place and records it, unless it was canceled or the
    /// backup settings changed meanwhile.
    fn publish(&self, run: u64, automatic: bool, item: &Capture, file: PendingFile) -> Result<()> {
        let mut state = self.lock();
        let unwanted = automatic
            && (!state.archive.needs(item, &state.status.preferences)
                || self.backend.folder(true)? != file.root);
        if unwanted || !state.queue.is_running(run) {
            return Err(Error::Canceled);
        }
        let path = if state.status.manual_only {
            log::write("capture: archive unavailable, saving without recording");
            file.publish(|_| Ok(()))?
        } else {
            let mut archive = state.archive.clone();
            let path = file.publish(|path| {
                archive.record(item.id.clone(), path.to_owned())?;
                Ok(self.backend.store().save(&state.name, &archive)?)
            })?;
            state.archive = archive;
            path
        };
        state.files.insert(item.id.clone(), path.clone());
        (self.report)(Event::Files {
            files: BTreeMap::from([(item.id.clone(), Some(path))]),
        });
        if let Some(job) = state.queue.finish(run).cloned() {
            (self.report)(Event::Jobs { jobs: vec![job] });
        }
        Ok(())
    }
}

/// Saved files that are still on disk.
fn present(archive: &Archive) -> BTreeMap<String, PathBuf> {
    archive
        .files
        .keys()
        .filter_map(|id| Some((id.clone(), archive.saved(id)?.clone())))
        .collect()
}

/// Xbox Live and the folders chosen in Settings.
pub struct Live {
    pub service: Arc<XboxService>,
    pub config: Arc<Mutex<Config>>,
    /// The system Downloads folder.
    pub downloads: Option<PathBuf>,
}

impl Backend for Live {
    async fn account(&self) -> Result<(u64, String)> {
        let session = self.service.capture_session().await?;
        let xuid = self.service.account().await.ok_or(Error::Canceled)?.xuid;
        if xuid.is_empty() || !xuid.bytes().all(|c| c.is_ascii_digit()) {
            return Err(Error::Canceled);
        }
        Ok((session, format!("captures-{xuid}.json")))
    }

    fn store(&self) -> &Store {
        self.service.store()
    }

    fn folder(&self, automatic: bool) -> Result<PathBuf> {
        let mut config = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if automatic {
            // An unreadable choice must not send backups somewhere else.
            let chosen = self
                .store()
                .load::<Option<String>>(BACKUP_FOLDER_FILE)
                .map_err(|_| Error::msg("Choose a backup folder again before resuming backups."))?;
            if let Some(folder) = chosen {
                config.backup_directory = folder;
            }
        }
        Ok(config.capture_dir(automatic, self.downloads.clone()))
    }

    async fn page(&self, kind: CaptureKind, cursor: &PageCursor) -> Result<CaptureChunk> {
        self.service.capture_page(kind, cursor).await
    }

    async fn fresh(&self, item: &Capture) -> Result<Capture> {
        self.service.fresh_capture(item).await
    }

    async fn download(
        &self,
        item: &Capture,
        root: &Path,
        prefs: &Preferences,
        progress: impl Fn(u64, Option<u64>) + Send,
    ) -> Result<PendingFile> {
        downloads::download(self.service.http().client(), item, root, prefs, progress).await
    }

    async fn commit(&self, session: u64, publish: impl FnOnce() -> Result<()> + Send) -> Result<()> {
        self.service.in_capture_session(session, publish).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::staged;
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
        /// Downloads fail with these, last one first.
        failures: HashMap<String, Vec<Error>>,
        backup_folder: PathBuf,
        listed: Vec<(CaptureKind, usize)>,
        downloaded: Vec<String>,
    }

    struct Fake {
        dir: tempfile::TempDir,
        store: Store,
        world: Arc<Mutex<World>>,
        /// Each download waits for a permit.
        gate: Semaphore,
    }

    impl Fake {
        fn world(&self) -> MutexGuard<'_, World> {
            self.world.lock().unwrap()
        }
    }

    impl Backend for Fake {
        async fn account(&self) -> Result<(u64, String)> {
            self.world().account.clone().ok_or(Error::Canceled)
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
        async fn page(&self, kind: CaptureKind, cursor: &PageCursor) -> Result<CaptureChunk> {
            let mut world = self.world();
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
            root: &Path,
            _: &Preferences,
            progress: impl Fn(u64, Option<u64>) + Send,
        ) -> Result<PendingFile> {
            progress(1, Some(4));
            self.gate.acquire().await.unwrap().forget();
            if let Some(error) = self.world().failures.get_mut(&item.id).and_then(Vec::pop) {
                return Err(error);
            }
            std::fs::create_dir_all(root)?;
            self.world().downloaded.push(item.id.clone());
            Ok(staged(root, ""))
        }
        async fn commit(&self, session: u64, publish: impl FnOnce() -> Result<()> + Send) -> Result<()> {
            if self.account().await?.0 != session {
                return Err(Error::Canceled);
            }
            publish()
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

    fn files_in(folder: &Path) -> usize {
        std::fs::read_dir(folder).map_or(0, Iterator::count)
    }

    fn path_of(transfers: &Transfers<Fake>, id: &str) -> PathBuf {
        transfers.lock().files[id].clone()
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
        assert_eq!(
            notices(&events),
            [(NoticeKind::Saved, "Saved 2 captures.".into())]
        );

        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());
        transfers.refresh_files().await;
        assert_eq!(
            jobs(&transfers),
            [("b".into(), Status::Saved)],
            "nothing left to show"
        );
        assert!(!transfers.lock().files.contains_key("a"));
        // The same after a restart.
        transfers.stop();
        transfers.start().await.unwrap();
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());

        let restore = Preferences {
            restore_deleted: true,
            ..on()
        };
        transfers.configure(restore).await.unwrap();
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn the_users_downloads_use_their_own_folder_and_existing_files() {
        let (transfers, _) = fixture();
        assert!(
            transfers.save(vec![capture("a")]).await.is_err(),
            "history not loaded"
        );
        transfers.start().await.unwrap();
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert!(path_of(&transfers, "a").starts_with(transfers.backend.folder(false).unwrap()));
        transfers.clear().await;
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert!(downloaded(&transfers).is_empty());
        assert_eq!(jobs(&transfers), [("a".into(), Status::Saved)]);
        // Asking for a deleted file is different from finding it missing.
        std::fs::remove_file(path_of(&transfers, "a")).unwrap();
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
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
        assert_eq!(
            jobs(&transfers),
            [("a".into(), Status::Canceled), running("b"), running("c")]
        );
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!(downloaded(&transfers), ["b", "c"]);
        assert_eq!(
            notices(&events),
            [(NoticeKind::Saved, "Saved 2 captures.".into())]
        );
        transfers.retry("a").await;
        settle().await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn a_canceled_backup_waits_until_it_is_asked_for() {
        let (transfers, _) = backing_up(vec![vec![capture("a"), capture("b")]], on()).await;
        transfers.backend.gate.forget_permits(1000);
        check(&transfers).await;
        transfers.cancel(None).await;
        assert!(jobs(&transfers).iter().all(|job| job.1 == Status::Canceled));
        // Neither other settings nor an empty list bring it back.
        let screenshots = Preferences {
            kind: Some(CaptureKind::Screenshot),
            ..on()
        };
        transfers.configure(screenshots).await.unwrap();
        transfers.configure(on()).await.unwrap();
        assert_eq!(jobs(&transfers).len(), 2);
        transfers.clear().await;
        transfers.backend.gate.add_permits(1000);
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty());
        transfers.back_up_now().await;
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
        // Pages the window loads are news too.
        transfers.observe(&[capture("seen")]).await;
        transfers.observe(&[capture("seen"), capture("a")]).await;
        settle().await;
        assert_eq!(downloaded(&transfers), ["seen"]);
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
    async fn scheduled_checks_fail_quietly_but_answer_when_asked() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        transfers.backend.world().listing = Some(Error::Network("Timeout.".into()));
        check(&transfers).await;
        assert!(notices(&events).is_empty());
        assert!(transfers.lock().status.problem.is_some());
        assert!(transfers.next_wait(SystemTime::now()).unwrap() <= backoff(1));
        transfers.back_up_now().await;
        check(&transfers).await;
        let text = "Can't reach Xbox. Check your connection.".to_string();
        assert_eq!(notices(&events), [(NoticeKind::Failed, text)]);
        transfers.backend.world().listing = None;
        check(&transfers).await;
        assert!(transfers.lock().status.problem.is_none());
        assert_eq!(downloaded(&transfers), ["a"], "older pages weren't forgotten");
    }

    #[tokio::test]
    async fn an_expired_sign_in_pauses_backups_and_is_told_once() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        transfers.backend.world().listing = Some(Error::SignInRequired("Sign in again.".into()));
        check(&transfers).await;
        assert_eq!(transfers.next_wait(SystemTime::now()), None);
        assert_eq!(transfers.overview().text, "Sign in again to resume backups");
        transfers.observe(&[capture("a")]).await;
        assert!(jobs(&transfers).is_empty());
        let told = (NoticeKind::SignInRequired, "Sign in again.".to_string());
        assert_eq!(notices(&events), [told]);
        transfers.save(vec![capture("b")]).await.unwrap();
        transfers
            .backend
            .world()
            .failures
            .insert("b".into(), vec![Error::SignInRequired("Sign in again.".into())]);
        settle().await;
        let failed = (
            NoticeKind::Failed,
            "Couldn't save 1 capture. Retry it in Captures.".into(),
        );
        assert_eq!(notices(&events), [failed]);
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

    #[cfg(unix)]
    #[tokio::test]
    async fn unplugging_the_backup_drive_neither_retries_nor_copies_anything() {
        use std::os::unix::fs::PermissionsExt;
        let restore = Preferences {
            restore_deleted: true,
            ..on()
        };
        let (transfers, events) = backing_up(vec![vec![capture("a"), capture("b")]], restore).await;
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
        let failures = vec![Error::msg("Broken.")];
        transfers.backend.world().failures.insert("b".into(), failures);
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
        assert_eq!(notices(&events).len(), 1);
        plug(&drive, &unplugged);
        transfers.observe(&[capture("a"), capture("c")]).await;
        transfers.check(SystemTime::now() + backoff(1)).await;
        settle().await;
        assert_eq!(
            jobs(&transfers),
            [("a".into(), Status::Saved), ("b".into(), Status::Failed)],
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
        let restore = Preferences {
            restore_deleted: true,
            parallel: 1,
            ..on()
        };
        let (transfers, _) = backing_up(vec![vec![capture("a"), capture("b")]], restore).await;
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
        transfers
            .backend
            .world()
            .failures
            .insert("a".into(), vec![Error::msg("Broken.")]);
        check(&transfers).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        assert!(notices(&events).is_empty());
        assert_eq!(transfers.overview().text, "Couldn't save 1 capture");
        assert!(transfers.next_wait(SystemTime::now()).unwrap() <= backoff(1));
        check(&transfers).await;
        assert!(downloaded(&transfers).is_empty(), "its wait isn't over");
        transfers.back_up_now().await;
        check(&transfers).await;
        assert_eq!(downloaded(&transfers), ["a"]);
    }

    #[tokio::test]
    async fn a_capture_deleted_from_xbox_is_no_longer_backed_up() {
        let (transfers, events) = backing_up(vec![vec![capture("a")]], on()).await;
        let gone = || vec![Error::Gone("Gone.".into())];
        transfers.backend.world().failures.insert("a".into(), gone());
        check(&transfers).await;
        assert!(jobs(&transfers).is_empty() && notices(&events).is_empty());
        // Someone who asked for it gets an answer.
        transfers.backend.world().failures.insert("a".into(), gone());
        transfers.save(vec![capture("a")]).await.unwrap();
        settle().await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Failed)]);
        assert_eq!(notices(&events).len(), 1);
    }

    #[tokio::test]
    async fn a_failed_download_waits_for_the_user() {
        let (transfers, events) = fixture();
        transfers.start().await.unwrap();
        let failures = vec![Error::msg("Broken.")];
        transfers.backend.world().failures.insert("a".into(), failures);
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
        // A capture that was deleted from Xbox has nothing left to retry.
        transfers.backend.gate.forget_permits(1000);
        transfers.save(vec![capture("b")]).await.unwrap();
        transfers.forget(&["a".into(), "b".into()]).await;
        assert_eq!(jobs(&transfers), [("a".into(), Status::Saved)]);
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
        let old = transfers.backend.folder(true).unwrap();
        let new = transfers.backend.dir.path().join("new");
        transfers.backend.world().backup_folder.clone_from(&new);
        transfers.folder_changed();
        transfers.backend.gate.add_permits(1000);
        settle().await;
        assert_eq!((files_in(&old), jobs(&transfers).len()), (0, 0));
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
        assert_eq!(std::fs::read(&file).unwrap(), b"{broken");
        std::fs::remove_file(&file).unwrap();
        transfers.start().await.unwrap();
        assert!(!transfers.lock().status.manual_only);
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
        let files = BTreeMap::from([("a".into(), None), ("b".into(), Some("b.mp4".into()))]);
        assert_eq!(
            event(Event::Files { files }),
            json!({"type": "files", "files": {"a": null, "b": "b.mp4"}})
        );
        let kind = NoticeKind::SignInRequired;
        let text = "Sign in again.".into();
        assert_eq!(
            event(Event::Notice { kind, text }),
            json!({"type": "notice", "kind": "signInRequired", "text": "Sign in again."})
        );
    }
}
