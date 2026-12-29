//! The capture download queue: a plain state machine without I/O, so its rules are easy to test.
//! It holds what is waiting, running or failed. What is saved or canceled leaves it right away.

use crate::xbox::captures::Capture;
use serde::Serialize;
use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime};
use tokio::task::AbortHandle;

/// A backup that keeps failing is only worth telling the user about after this many attempts.
const QUIET_ATTEMPTS: u32 = 3;
/// A download that loses its connection this often has a problem of its own.
const MAX_DROPS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Queued,
    Running,
    Failed,
    Canceled,
    Saved,
}

/// One capture to save, as the UI sees it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub item: Capture,
    /// Queued by capture backup rather than by the user.
    pub automatic: bool,
    pub status: Status,
    pub bytes: u64,
    pub total: Option<u64>,
    /// Average bytes per second.
    pub rate: u64,
    pub error: Option<String>,
    /// Identifies one attempt, so a stopped attempt can't report into a newer one.
    #[serde(skip)]
    run: u64,
    #[serde(skip)]
    started: Option<Instant>,
    #[serde(skip)]
    task: Option<AbortHandle>,
    #[serde(skip)]
    attempts: u32,
    #[serde(skip)]
    drops: u32,
    /// What `Queue::answers` was at the last lost connection.
    #[serde(skip)]
    dropped_at: Option<u64>,
    #[serde(skip)]
    pub retry_at: Option<SystemTime>,
    /// Failed, and the user doesn't know yet.
    #[serde(skip)]
    news: bool,
}

impl Job {
    fn new(item: Capture, automatic: bool, status: Status) -> Self {
        Self {
            item,
            automatic,
            status,
            bytes: 0,
            total: None,
            rate: 0,
            error: None,
            run: 0,
            started: None,
            task: None,
            attempts: 0,
            drops: 0,
            dropped_at: None,
            retry_at: None,
            news: false,
        }
    }

    pub fn active(&self) -> bool {
        matches!(self.status, Status::Queued | Status::Running)
    }

    /// A backup that isn't done, unless the user canceled it.
    pub fn unsaved_backup(&self) -> bool {
        self.automatic && (self.active() || self.status == Status::Failed)
    }

    fn requeue(&mut self) {
        self.status = Status::Queued;
        self.bytes = 0;
        self.total = None;
        self.rate = 0;
        self.error = None;
        self.retry_at = None;
        self.task = None;
    }
}

/// How long to wait before trying again: 1, 2, 4… minutes, at most an hour.
pub fn backoff(failures: u32) -> Duration {
    Duration::from_secs(60 << failures.saturating_sub(1).min(6)).min(Duration::from_secs(3600))
}

#[derive(Default)]
pub struct Queue {
    jobs: Vec<Job>,
    /// Captures the user canceled. Backup leaves them alone until the app restarts.
    skipped: HashSet<String>,
    runs: u64,
    saved: usize,
    /// Counts signs that the connection works.
    answers: u64,
}

impl Queue {
    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    fn find(&mut self, id: &str) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|job| job.item.id == id)
    }

    fn running(&mut self, run: u64) -> Option<&mut Job> {
        self.jobs
            .iter_mut()
            .find(|job| job.status == Status::Running && job.run == run)
    }

    pub fn is_running(&self, run: u64) -> bool {
        self.jobs
            .iter()
            .any(|job| job.status == Status::Running && job.run == run)
    }

    /// Whether an earlier attempt at this download lost its connection.
    pub fn dropped(&self, run: u64) -> bool {
        let mut jobs = self.jobs.iter();
        jobs.any(|job| job.run == run && job.dropped_at.is_some())
    }

    pub fn busy(&self) -> bool {
        self.jobs.iter().any(Job::active)
    }

    /// How far the current batch is, counting what it saved already. None when nothing is left.
    pub fn percent(&self) -> Option<u64> {
        let active: Vec<_> = self.jobs.iter().filter(|job| job.active()).collect();
        let count = self.saved + active.len();
        let share = |job: &&Job| match job.total {
            Some(total) if total > 0 => job.bytes as f64 / total as f64,
            _ => 0.0,
        };
        let done = self.saved as f64 + active.iter().map(share).sum::<f64>();
        (!active.is_empty()).then(|| (100.0 * done / count as f64).min(100.0) as u64)
    }

    /// True when a backup shouldn't queue this capture by itself: the user canceled it, or it is
    /// here already. A failed backup is tried again by `retry_due`.
    pub fn blocks(&self, id: &str) -> bool {
        let handled = |job: &Job| job.active() || job.unsaved_backup();
        self.skipped.contains(id) || self.jobs.iter().any(|job| job.item.id == id && handled(job))
    }

    /// Adds a capture unless it is already waiting or downloading.
    pub fn add(&mut self, item: Capture, automatic: bool) -> Option<&Job> {
        if !automatic {
            self.skipped.remove(&item.id);
        }
        if !self.make_room(&item) {
            return None;
        }
        self.jobs.push(Job::new(item, automatic, Status::Queued));
        self.jobs.last()
    }

    /// Like `add`, for a capture that is on disk already. An earlier failure doesn't matter then.
    pub fn already_saved(&mut self, item: Capture) -> Option<Job> {
        self.make_room(&item)
            .then(|| Job::new(item, false, Status::Saved))
    }

    /// Forgets a failed attempt at this capture. False while another one is waiting or running.
    fn make_room(&mut self, item: &Capture) -> bool {
        if self.find(&item.id).is_some_and(|old| old.active()) {
            return false;
        }
        self.jobs.retain(|old| old.item.id != item.id);
        true
    }

    /// Starts the next job if fewer than `limit` are running. What the user asked for goes first.
    pub fn start(&mut self, limit: usize) -> Option<(u64, &Job)> {
        let running = self.jobs.iter().filter(|job| job.status == Status::Running);
        if running.count() >= limit {
            return None;
        }
        let next = |automatic| {
            self.jobs
                .iter()
                .position(|job| job.status == Status::Queued && job.automatic == automatic)
        };
        let index = next(false).or_else(|| next(true))?;
        self.runs += 1;
        let job = &mut self.jobs[index];
        job.status = Status::Running;
        job.run = self.runs;
        job.started = Some(Instant::now());
        Some((self.runs, job))
    }

    /// Lets a cancellation stop the task that runs this attempt.
    pub fn attach(&mut self, run: u64, task: AbortHandle) {
        if let Some(job) = self.running(run) {
            job.task = Some(task);
        }
    }

    pub fn progress(&mut self, run: u64, bytes: u64, total: Option<u64>) -> Option<&Job> {
        let job = self.running(run)?;
        job.bytes = bytes;
        job.total = total;
        let elapsed = job.started.map_or(0.0, |started| started.elapsed().as_secs_f64());
        job.rate = (bytes as f64 / elapsed.max(0.001)) as u64;
        Some(job)
    }

    pub fn finish(&mut self, run: u64) -> Option<Job> {
        let id = self.running(run)?.item.id.clone();
        self.saved += 1;
        self.answered();
        self.take_out(&id, Status::Saved)
    }

    /// Removes a job that ended this way.
    fn take_out(&mut self, id: &str, status: Status) -> Option<Job> {
        let index = self.jobs.iter().position(|job| job.item.id == id)?;
        let job = self.jobs.remove(index);
        Some(Job { status, ..job })
    }

    /// Records a failed attempt. A backup is tried again later; anything else waits for the user.
    pub fn fail(&mut self, run: u64, error: String, now: SystemTime) -> Option<&Job> {
        let job = self.running(run)?;
        job.status = Status::Failed;
        job.task = None;
        job.error = Some(error);
        job.attempts += 1;
        job.retry_at = job.automatic.then(|| now + backoff(job.attempts));
        job.news |= !job.automatic || job.attempts == QUIET_ATTEMPTS;
        self.jobs.iter().find(|job| job.run == run)
    }

    /// Xbox answered something, so the connection works.
    pub fn answered(&mut self) {
        self.answers += 1;
    }

    /// Puts an attempt that lost its connection back in line.
    pub fn interrupt(&mut self, run: u64, error: String, now: SystemTime) -> Option<&Job> {
        let answers = self.answers;
        let job = self.running(run)?;
        // While nothing works at all, it isn't this download's fault.
        if job.dropped_at != Some(answers) {
            job.dropped_at = Some(answers);
            job.drops += 1;
        }
        if job.drops >= MAX_DROPS {
            job.drops = 0;
            return self.fail(run, error, now);
        }
        self.postpone(run)
    }

    /// Puts a running job back in line. Others go first, so one of them can't hold up the rest.
    pub fn postpone(&mut self, run: u64) -> Option<&Job> {
        self.running(run)?.requeue();
        let index = self.jobs.iter().position(|job| job.run == run)?;
        let job = self.jobs.remove(index);
        self.jobs.push(job);
        self.jobs.last()
    }

    /// Queues failed backups whose wait is over.
    pub fn retry_due(&mut self, now: SystemTime) -> Vec<Job> {
        self.jobs
            .iter_mut()
            .filter(|job| job.status == Status::Failed && job.retry_at.is_some_and(|at| at <= now))
            .map(|job| {
                job.requeue();
                job.clone()
            })
            .collect()
    }

    /// When the next failed backup may be tried again.
    pub fn next_retry(&self) -> Option<SystemTime> {
        self.jobs.iter().filter_map(|job| job.retry_at).min()
    }

    /// A failed job, which the user can try again.
    pub fn failed(&self, id: &str) -> Option<&Job> {
        let mut jobs = self.jobs.iter();
        jobs.find(|job| job.item.id == id && job.status == Status::Failed)
    }

    /// The user asked to try a failed job again.
    pub fn retry(&mut self, id: &str) -> Option<&Job> {
        self.failed(id)?;
        let job = self.find(id)?;
        job.attempts = 0;
        job.drops = 0;
        job.news = false;
        job.requeue();
        Some(job)
    }

    /// "Back up now" starts over with backups that failed or were canceled.
    pub fn forgive(&mut self) -> Vec<String> {
        self.skipped.clear();
        self.discard(|job| job.automatic && job.status == Status::Failed)
    }

    /// Stops a waiting or running job.
    pub fn cancel(&mut self, id: &str) -> Option<Job> {
        let job = self.find(id).filter(|job| job.active())?;
        if let Some(task) = &job.task {
            task.abort();
        }
        self.skipped.insert(id.to_owned());
        self.take_out(id, Status::Canceled)
    }

    /// Forgets matching jobs, stopping them if needed. Unlike `cancel`, they may come back.
    pub fn discard(&mut self, matching: impl Fn(&Job) -> bool) -> Vec<String> {
        let mut removed = Vec::new();
        self.jobs.retain(|job| {
            if !matching(job) {
                return true;
            }
            if let Some(task) = &job.task {
                task.abort();
            }
            removed.push(job.item.id.clone());
            false
        });
        removed
    }

    /// Forgets one attempt whose settings or account changed meanwhile.
    pub fn discard_run(&mut self, run: u64) -> Vec<String> {
        self.discard(|job| job.status == Status::Running && job.run == run)
    }

    /// Downloads saved and failed since the last call, once nothing is left to do.
    pub fn take_report(&mut self) -> Option<(usize, usize)> {
        if self.busy() {
            return None;
        }
        let saved = std::mem::take(&mut self.saved);
        let news = self.jobs.iter_mut().map(|job| std::mem::take(&mut job.news));
        let failed = news.map(usize::from).sum();
        (saved + failed > 0).then_some((saved, failed))
    }

    /// The same account signed in again. The user's own downloads start over, and the next check
    /// finds out what else is missing.
    pub fn restart(&mut self) {
        self.discard(Job::unsaved_backup);
        for job in self.jobs.iter_mut().filter(|job| job.status == Status::Running) {
            if let Some(task) = &job.task {
                task.abort();
            }
            job.requeue();
        }
    }

    /// Stops and forgets everything. Returns the tasks that are still winding down.
    pub fn stop(&mut self) -> Vec<AbortHandle> {
        let old = std::mem::take(self);
        // Attempts of the old queue must not match new ones.
        self.runs = old.runs;
        let tasks: Vec<_> = old.jobs.into_iter().filter_map(|job| job.task).collect();
        tasks.iter().for_each(AbortHandle::abort);
        tasks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xbox::captures::{CaptureKind, RawCapture};

    fn clip(id: &str) -> Capture {
        let raw = format!(r#"{{"contentId":"{id}"}}"#);
        let mut item = serde_json::from_str::<RawCapture>(&raw)
            .unwrap()
            .into_capture(CaptureKind::Clip);
        item.id = id.into();
        item
    }

    fn statuses(queue: &Queue) -> Vec<(&str, Status)> {
        queue
            .jobs()
            .iter()
            .map(|job| (job.item.id.as_str(), job.status))
            .collect()
    }

    #[test]
    fn caps_running_jobs_and_puts_the_users_downloads_first() {
        let mut queue = Queue::default();
        queue.add(clip("backup"), true);
        queue.add(clip("manual"), false);
        assert!(queue.add(clip("manual"), false).is_none(), "already waiting");
        let (first, job) = queue.start(1).unwrap();
        assert_eq!(job.item.id, "manual");
        assert!(queue.start(1).is_none());
        assert!(queue.add(clip("manual"), false).is_none(), "already running");
        queue.finish(first).unwrap();
        assert_eq!(queue.start(1).unwrap().1.item.id, "backup");
    }

    #[test]
    fn an_old_attempt_cannot_report_into_a_newer_one() {
        let mut queue = Queue::default();
        queue.add(clip("a"), false);
        let (old, _) = queue.start(1).unwrap();
        queue.cancel("a").unwrap();
        assert!(queue.finish(old).is_none());
        queue.add(clip("a"), false).unwrap();
        let (new, _) = queue.start(1).unwrap();
        assert!(queue.fail(old, "late".into(), SystemTime::now()).is_none());
        assert!(queue.progress(old, 5, None).is_none());
        assert!(queue.finish(new).is_some());
        assert!(queue.retry("a").is_none(), "a late click must not save it twice");
        let tasks = queue.stop();
        assert!(tasks.is_empty() && queue.jobs().is_empty());
        queue.add(clip("a"), false);
        assert_ne!(queue.start(1).unwrap().0, new);
    }

    #[test]
    fn what_the_user_cancels_leaves_the_list_and_stays_away() {
        let mut queue = Queue::default();
        queue.add(clip("backup"), true);
        queue.add(clip("manual"), false);
        assert_eq!(queue.cancel("backup").unwrap().status, Status::Canceled);
        queue.cancel("manual").unwrap();
        assert!(queue.cancel("manual").is_none());
        assert!(queue.jobs().is_empty() && queue.take_report().is_none());
        assert!(queue.blocks("backup") && queue.blocks("manual"));
        // Until the user asks for it, or for all of them.
        queue.add(clip("manual"), false);
        let (run, _) = queue.start(1).unwrap();
        queue.finish(run).unwrap();
        assert!(queue.blocks("backup") && !queue.blocks("manual"));
        queue.forgive();
        assert!(!queue.blocks("backup"));
        queue.add(clip("backup"), true);
        // Settings that no longer cover a capture aren't a cancellation.
        assert_eq!(queue.discard(|job| job.automatic), ["backup"]);
        assert!(!queue.blocks("backup"));
    }

    #[test]
    fn a_backup_takes_over_when_the_users_own_download_failed() {
        let mut queue = Queue::default();
        queue.add(clip("a"), false);
        assert!(queue.blocks("a"), "the user's download comes first");
        let (run, _) = queue.start(1).unwrap();
        queue.fail(run, "broken".into(), SystemTime::now()).unwrap();
        assert!(!queue.blocks("a"));
        queue.add(clip("a"), true);
        assert_eq!(statuses(&queue), [("a", Status::Queued)]);
    }

    #[test]
    fn failed_backups_retry_quietly_before_they_are_reported() {
        let mut queue = Queue::default();
        let mut now = SystemTime::UNIX_EPOCH;
        queue.add(clip("backup"), true);
        for attempt in 1..=QUIET_ATTEMPTS {
            let (run, _) = queue.start(1).unwrap();
            let job = queue.fail(run, "offline".into(), now).unwrap();
            assert_eq!(job.retry_at, Some(now + backoff(attempt)));
            assert_eq!(queue.next_retry(), Some(now + backoff(attempt)));
            assert!(queue.blocks("backup"), "the queue retries it, not the next check");
            assert_eq!(queue.take_report(), (attempt == QUIET_ATTEMPTS).then_some((0, 1)));
            assert!(queue.retry_due(now).is_empty());
            now += backoff(attempt);
            assert_eq!(queue.retry_due(now).len(), 1);
            assert_eq!(queue.next_retry(), None);
        }
        queue.stop();
        queue.add(clip("manual"), false);
        let (run, _) = queue.start(1).unwrap();
        assert_eq!(queue.fail(run, "offline".into(), now).unwrap().retry_at, None);
        assert_eq!(queue.take_report(), Some((0, 1)));
    }

    #[test]
    fn a_failure_that_was_fixed_meanwhile_is_not_reported() {
        let mut queue = Queue::default();
        for id in ["slow", "broken"] {
            queue.add(clip(id), false);
        }
        let (slow, _) = queue.start(2).unwrap();
        let (broken, _) = queue.start(2).unwrap();
        queue.fail(broken, "broken".into(), SystemTime::now()).unwrap();
        assert_eq!(queue.take_report(), None, "still busy");
        queue.retry("broken").unwrap();
        let (again, _) = queue.start(2).unwrap();
        queue.finish(again).unwrap();
        queue.finish(slow).unwrap();
        assert_eq!(queue.take_report(), Some((2, 0)));
    }

    #[test]
    fn a_lost_connection_requeues_until_a_download_is_clearly_broken() {
        let mut queue = Queue::default();
        let now = SystemTime::now();
        queue.add(clip("bad"), false);
        queue.add(clip("good"), false);
        for drop in 1..MAX_DROPS {
            queue.answered();
            let (run, job) = queue.start(1).unwrap();
            assert_eq!(job.item.id, if drop % 2 == 1 { "bad" } else { "good" });
            assert_eq!(
                queue.interrupt(run, "offline".into(), now).unwrap().status,
                Status::Queued
            );
            assert!(queue.interrupt(run, "offline".into(), now).is_none());
        }
        assert_eq!(queue.take_report(), None);
        queue.discard(|job| job.item.id == "good");
        let mut last = Status::Queued;
        while last == Status::Queued {
            queue.answered();
            let (run, _) = queue.start(1).unwrap();
            last = queue.interrupt(run, "offline".into(), now).unwrap().status;
        }
        assert_eq!(last, Status::Failed);
        assert_eq!(queue.take_report(), Some((0, 1)));
    }

    #[test]
    fn a_long_outage_is_not_the_fault_of_a_download() {
        let mut queue = Queue::default();
        queue.add(clip("a"), false);
        let lose_connection = |queue: &mut Queue| {
            let (run, _) = queue.start(1).unwrap();
            let job = queue.interrupt(run, "offline".into(), SystemTime::now());
            job.unwrap().status
        };
        for _ in 0..3 * MAX_DROPS {
            assert_eq!(lose_connection(&mut queue), Status::Queued);
        }
        // All of that counts as one lost connection.
        for _ in 2..MAX_DROPS {
            queue.answered();
            assert_eq!(lose_connection(&mut queue), Status::Queued);
        }
        queue.answered();
        assert_eq!(lose_connection(&mut queue), Status::Failed);
    }

    #[test]
    fn a_failed_backup_is_news_until_it_was_reported_or_saved() {
        let now = SystemTime::now();
        for saved_in_the_end in [false, true] {
            let mut queue = Queue::default();
            queue.add(clip("slow"), false);
            let (slow, _) = queue.start(2).unwrap();
            queue.add(clip("backup"), true);
            let mut run = queue.start(2).unwrap().0;
            for _ in 0..QUIET_ATTEMPTS {
                let at = queue.fail(run, "broken".into(), now).unwrap().retry_at;
                assert_eq!(queue.take_report(), None, "still busy");
                assert_eq!(queue.retry_due(at.unwrap()).len(), 1);
                run = queue.start(2).unwrap().0;
            }
            if saved_in_the_end {
                queue.finish(run).unwrap();
            } else {
                queue.fail(run, "broken".into(), now).unwrap();
            }
            queue.finish(slow).unwrap();
            let expected = if saved_in_the_end { (2, 0) } else { (1, 1) };
            assert_eq!(queue.take_report(), Some(expected));
        }
    }

    #[test]
    fn signing_in_again_starts_over_with_what_the_user_asked_for() {
        let mut queue = Queue::default();
        queue.add(clip("running"), false);
        let (running, _) = queue.start(1).unwrap();
        queue.add(clip("waiting"), false);
        queue.add(clip("backup"), true);
        queue.restart();
        assert_eq!(
            statuses(&queue),
            [("running", Status::Queued), ("waiting", Status::Queued)]
        );
        assert!(queue.finish(running).is_none(), "the old attempt is over");
        assert!(!queue.blocks("backup"));
    }

    #[test]
    fn reports_once_when_everything_is_done() {
        let mut queue = Queue::default();
        queue.add(clip("a"), false);
        queue.add(clip("b"), false);
        assert_eq!(queue.percent(), Some(0));
        let (a, _) = queue.start(2).unwrap();
        let (b, _) = queue.start(2).unwrap();
        queue.progress(a, 5, Some(10));
        queue.progress(b, 5, None);
        assert_eq!(queue.percent(), Some(25));
        queue.finish(a);
        assert_eq!(queue.take_report(), None);
        assert_eq!(queue.percent(), Some(50));
        assert_eq!(queue.finish(b).unwrap().status, Status::Saved);
        assert!(queue.jobs().is_empty() && queue.percent().is_none());
        assert_eq!(queue.take_report(), Some((2, 0)));
        assert_eq!(queue.take_report(), None);
        assert!(!queue.blocks("a"), "the archive decides about saved captures");
    }

    #[test]
    fn a_file_that_is_there_settles_an_earlier_failure() {
        let mut queue = Queue::default();
        queue.add(clip("a"), false);
        assert!(queue.already_saved(clip("a")).is_none(), "still waiting");
        let (run, _) = queue.start(1).unwrap();
        queue.fail(run, "broken".into(), SystemTime::now()).unwrap();
        assert_eq!(queue.already_saved(clip("a")).unwrap().status, Status::Saved);
        assert!(queue.jobs().is_empty());
        assert_eq!(queue.take_report(), None, "nothing was downloaded");
    }

    #[test]
    fn waits_longer_after_each_failure_up_to_an_hour() {
        let minutes: Vec<_> = (1..=9).map(|n| backoff(n).as_secs() / 60).collect();
        assert_eq!(minutes, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(backoff(u32::MAX), Duration::from_secs(3600));
    }
}
