import { SvelteMap } from "svelte/reactivity";
import {
  api,
  errorText,
  type BackupPreferences,
  type BackupStatus,
  type Capture,
  type CaptureKind,
  type DownloadEvent,
  type DownloadJob,
  type SavedCapture,
} from "./api";
import { mergeCaptures } from "./capture-list";
import { app } from "./state.svelte";

export type CaptureScope = { kind: CaptureKind | null; game: string | null; titleId?: string };

export const DEFAULT_PREFERENCES: BackupPreferences = {
  since: null,
  kind: null,
  parallel: 2,
  minutes: 5,
  folders: "flat",
  dateFirst: false,
  notify: true,
  restoreDeleted: false,
};

const DISCONNECTED: BackupStatus = {
  ready: false,
  manualOnly: false,
  preferences: DEFAULT_PREFERENCES,
  checking: false,
  collecting: false,
  offline: false,
  lastCheck: null,
  problem: null,
};

export function isActive(job: DownloadJob | undefined): boolean {
  return job?.status === "queued" || job?.status === "running";
}

/** How far an active download is. */
export function progressText({ bytes, total }: DownloadJob): string {
  return total ? `${Math.floor((100 * bytes) / total)}%` : "Saving…";
}

/** Downloads and capture backup, mirrored from the Rust core, which runs them without a window too. */
class CaptureArchive {
  status = $state.raw<BackupStatus>(DISCONNECTED);
  /** Saved files that are still on disk, by capture id. */
  files = new SvelteMap<string, SavedCapture>();
  /** What is in them, newest first. */
  saved = $derived(
    mergeCaptures(
      [],
      [...this.files.values()].map((file) => file.item),
    ),
  );
  /** Downloads that are waiting, running or failed, by capture id. */
  jobs = new SvelteMap<string, DownloadJob>();
  /** Settings are being saved. */
  saving = $state(false);
  /** Updates meant for an earlier connection are ignored. */
  private connection = 0;
  private waiting = new Map<string, Array<(path: string | null) => void>>();

  constructor() {
    app.onSignOut(() => {
      this.connection++;
      this.saving = false;
      this.apply({ type: "snapshot", jobs: [], files: {}, status: DISCONNECTED });
    });
  }

  get ready() {
    return this.status.ready;
  }

  get prefs() {
    return this.status.preferences;
  }

  /** Connects this window to the downloads, which may have been running for a while. */
  async init() {
    const connection = ++this.connection;
    try {
      await api.watchDownloads((event) => {
        if (connection === this.connection) this.apply(event);
      });
    } catch (error) {
      if (connection === this.connection) app.fail(error);
    }
  }

  apply(event: DownloadEvent) {
    switch (event.type) {
      case "snapshot":
        this.jobs.clear();
        this.files.clear();
        for (const job of event.jobs) this.jobs.set(job.item.id, job);
        for (const [id, file] of Object.entries(event.files)) this.files.set(id, file);
        this.status = event.status;
        for (const id of [...this.waiting.keys()])
          if (!isActive(this.jobs.get(id))) this.finish(id, !this.jobs.has(id));
        break;
      case "jobs":
        for (const job of event.jobs) {
          const { id } = job.item;
          if (isActive(job) || job.status === "failed") this.jobs.set(id, job);
          else this.jobs.delete(id);
          if (!isActive(job)) this.finish(id, job.status === "saved");
        }
        break;
      case "progress": {
        const { id, bytes, total, rate } = event;
        const job = this.jobs.get(id);
        if (job?.status === "running") this.jobs.set(id, { ...job, bytes, total, rate });
        break;
      }
      case "removed":
        for (const id of event.ids) {
          this.jobs.delete(id);
          this.finish(id, false);
        }
        break;
      case "files":
        for (const [id, file] of Object.entries(event.files))
          if (file) this.files.set(id, file);
          else this.files.delete(id);
        break;
      case "status":
        this.status = event.status;
        break;
      case "notice":
        if (event.kind === "saved") app.notify(event.text);
        else if (event.kind === "failed") app.fail(event.text);
        else app.fail({ kind: "signInRequired", message: event.text });
        break;
    }
  }

  /** Tells everyone who waits for a download how it ended. */
  private finish(id: string, saved: boolean) {
    const waiting = this.waiting.get(id);
    this.waiting.delete(id);
    for (const resolve of waiting ?? []) resolve(saved ? (this.files.get(id)?.path ?? null) : null);
  }

  /** Saves one capture. Resolves with its file, or null if it was canceled or failed. */
  save(item: Capture): Promise<string | null> {
    return new Promise((resolve) => {
      // Updates can arrive before the command returns, so listen first.
      this.waiting.set(item.id, [...(this.waiting.get(item.id) ?? []), resolve]);
      void this.saveAll([item]).then((queued) => {
        if (!queued) this.finish(item.id, false);
      });
    });
  }

  /** Queues captures for download. */
  saveAll(items: Capture[]): Promise<boolean> {
    return this.run(() => api.saveCaptures(items));
  }

  /** Queues everything in scope except the given captures, on all pages. */
  async saveMatching(scope: CaptureScope, excluded: Iterable<string>) {
    await this.run(async () => {
      const count = await api.saveMatching({ ...scope, excluded: [...excluded] });
      if (!count) app.notify("Nothing new to download in this selection.");
    });
  }

  retry = (id: string) => this.run(() => api.retryDownload(id));
  cancel = (id: string) => this.run(() => api.cancelDownloads(id));
  cancelAll = () => this.run(() => api.cancelDownloads());
  dismissFailed = () => this.run(() => api.dismissFailed());
  backUpNow = () => this.run(() => api.backUpNow());

  async configure(change: Partial<BackupPreferences>) {
    if (!this.ready || this.status.manualOnly || this.saving) return;
    const connection = this.connection;
    const preferences = { ...this.prefs, ...change };
    this.saving = true;
    await this.run(async () => {
      await api.configureBackup(preferences);
      // The next change builds on this one, even if the update is still on its way.
      if (connection === this.connection) this.status = { ...this.status, preferences };
    });
    if (connection === this.connection) this.saving = false;
  }

  /** Runs a command and shows what went wrong. Returns whether it worked. */
  private async run(command: () => Promise<void>): Promise<boolean> {
    const connection = this.connection;
    try {
      await command();
      return true;
    } catch (error) {
      if (connection === this.connection) app.fail(error);
      else void api.log(`download command failed after signing out: ${errorText(error)}`);
      return false;
    }
  }
}

export const archive = new CaptureArchive();
