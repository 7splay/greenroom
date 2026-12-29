import type {
  BackupPreferences,
  BackupStatus,
  Capture,
  CaptureSelection,
  DownloadEvent,
  DownloadJob,
  SavedCapture,
} from "./api";

const STEPS = 16;
const STEP_MS = 125;

/**
 * Stands in for the Rust download service in the browser demo. Nothing is written to disk, and
 * nothing fails.
 */
export class DemoDownloads {
  private jobs = new Map<string, DownloadJob>();
  /** Simulated files by path. */
  private files = new Map<string, Capture>();
  private timers = new Map<string, ReturnType<typeof setTimeout>>();
  private report: (event: DownloadEvent) => void = () => {};
  private status: BackupStatus = {
    ready: true,
    manualOnly: false,
    preferences: {
      since: null,
      kind: null,
      minutes: 5,
      parallel: 2,
      folders: "flat",
      dateFirst: false,
      notify: true,
      restoreDeleted: false,
    },
    checking: false,
    collecting: false,
    offline: false,
    lastCheck: null,
    problem: null,
  };

  /** Starts with some captures that were saved earlier. */
  constructor(saved: Capture[] = []) {
    for (const item of saved) this.files.set(this.path(item), item);
  }

  private path(item: Capture) {
    return item.id + (item.kind === "clip" ? ".webm" : ".png");
  }

  /** What the window hears about a file. Views and likes only exist on Xbox. */
  private file(item: Capture): Record<string, SavedCapture> {
    return { [item.id]: { path: this.path(item), item: { ...item, views: null, likes: null } } };
  }

  /** The capture behind a simulated file. */
  saved(path: string): Capture | undefined {
    return this.files.get(path);
  }

  watch(report: (event: DownloadEvent) => void) {
    this.report = report;
    const files = Object.assign({}, ...[...this.files.values()].map((item) => this.file(item)));
    report({ type: "snapshot", jobs: [...this.jobs.values()], files, status: this.status });
  }

  private update(item: Capture, change: Partial<DownloadJob>) {
    const idle: DownloadJob = {
      item,
      automatic: false,
      status: "queued",
      bytes: 0,
      total: null,
      rate: 0,
      error: null,
    };
    const job = { ...(this.jobs.get(item.id) ?? idle), ...change };
    if (job.status === "saved" || job.status === "canceled") this.jobs.delete(item.id);
    else this.jobs.set(item.id, job);
    this.report({ type: "jobs", jobs: [job] });
  }

  private setStatus(change: Partial<BackupStatus>) {
    this.status = { ...this.status, ...change };
    this.report({ type: "status", status: this.status });
  }

  save(items: Capture[]): number {
    let count = 0;
    for (const item of items) {
      const path = this.path(item);
      if (this.jobs.has(item.id)) continue;
      if (this.files.has(path)) {
        this.report({ type: "files", files: this.file(item) });
        this.update(item, { status: "saved" });
      } else {
        this.update(item, { status: "queued", bytes: 0, total: null, rate: 0 });
        count++;
      }
    }
    this.pump();
    return count;
  }

  saveMatching(all: Capture[], { kind, game, titleId, excluded }: CaptureSelection): number {
    return this.save(
      all.filter(
        (c) =>
          !c.state &&
          !excluded.includes(c.id) &&
          !this.files.has(this.path(c)) &&
          (!kind || c.kind === kind) &&
          (game === null || c.titleName === game || (!!titleId && c.titleId === titleId)),
      ),
    );
  }

  private pump() {
    const jobs = [...this.jobs.values()];
    const free = this.status.preferences.parallel - jobs.filter((j) => j.status === "running").length;
    const queued = jobs.filter((j) => j.status === "queued").slice(0, Math.max(0, free));
    for (const { item } of queued) {
      const total = item.kind === "clip" ? 640_000 : 96_000;
      this.update(item, { status: "running", total });
      this.step(item, total, 1);
    }
  }

  /** Does something after a while, unless the user signs out or it starts over. */
  private later(id: string, ms: number, action: () => void) {
    clearTimeout(this.timers.get(id));
    this.timers.set(id, setTimeout(action, ms));
  }

  private step(item: Capture, total: number, count: number) {
    this.later(item.id, STEP_MS, () => {
      if (count < STEPS) {
        const progress = { bytes: (total * count) / STEPS, total, rate: (total * 1000) / (STEPS * STEP_MS) };
        this.jobs.set(item.id, { ...this.jobs.get(item.id)!, ...progress });
        this.report({ type: "progress", id: item.id, ...progress });
        this.step(item, total, count + 1);
        return;
      }
      this.files.set(this.path(item), item);
      this.report({ type: "files", files: this.file(item) });
      this.update(item, { status: "saved", bytes: total });
      this.pump();
      if (!this.jobs.size && this.status.preferences.notify)
        this.report({ type: "notice", kind: "saved", text: "Downloads finished." });
    });
  }

  cancel(id?: string) {
    for (const { item } of [...this.jobs.values()])
      if (!id || item.id === id) {
        clearTimeout(this.timers.get(item.id));
        this.update(item, { status: "canceled" });
      }
    this.pump();
  }

  /** Signed out. What was saved is still there next time. */
  stop() {
    for (const timer of this.timers.values()) clearTimeout(timer);
    this.jobs.clear();
    this.status = { ...this.status, checking: false, lastCheck: null };
  }

  configure(preferences: BackupPreferences) {
    this.setStatus({ preferences });
    if (preferences.since !== null && this.status.lastCheck === null) this.check();
    this.pump();
  }

  check() {
    this.setStatus({ checking: true });
    this.later("check", 600, () => this.setStatus({ checking: false, lastCheck: Date.now() }));
  }
}
