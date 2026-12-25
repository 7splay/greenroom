import { SvelteMap, SvelteSet } from "svelte/reactivity";
import {
  api,
  type CaptureKind,
  errorText,
  isCommandError,
  type BackupPreferences,
  type Capture,
  type PageCursor,
} from "./api";
import { app } from "./state.svelte";
import { captures } from "./captures.svelte";

export type CaptureScope = { kind: CaptureKind | null; game: string | null; titleId?: string };
type Selection = CaptureScope & { excluded: ReadonlySet<string> };

const defaults: BackupPreferences = {
  since: null,
  kind: null,
  parallel: 2,
  minutes: 5,
  folders: "flat",
  dateFirst: false,
  notify: true,
};

function uploaded(item: Capture) {
  return Date.parse(item.uploadedAt ?? item.date ?? "");
}

export function eligible(item: Capture, prefs: BackupPreferences) {
  return (
    prefs.since !== null &&
    (!prefs.kind || item.kind === prefs.kind) &&
    !item.state &&
    uploaded(item) >= prefs.since
  );
}

class Transfer {
  readonly transferId = crypto.randomUUID();
  status = $state<"queued" | "running" | "canceling" | "failed" | "canceled" | "saved">("queued");
  bytes = $state(0);
  total = $state<number | null>(null);
  rate = $state(0);
  error = $state("");
  finish!: (path: string | null) => void;
  result = new Promise<string | null>((resolve) => (this.finish = resolve));
  constructor(
    readonly item: Capture,
    readonly automatic: boolean,
  ) {}
}

class CaptureArchive {
  prefs = $state<BackupPreferences>({ ...defaults });
  files = new SvelteMap<string, string>();
  jobs = new SvelteMap<string, Transfer>();
  ready = $state(false);
  manualOnly = $state(false);
  saving = $state(false);
  scanning = $state(false);
  checkingHistory = $state(false);
  lastCheck = $state<number | null>(null);
  private generation = 0;
  private scanId = 0;
  private timer?: ReturnType<typeof setInterval>;
  private running = 0;
  private savedCount = 0;
  private failedCount = 0;

  private report() {
    if (this.running || this.scanning) return;
    if (this.failedCount) app.fail("Some captures couldn't be saved. Retry them in Captures.");
    else if (this.savedCount && this.prefs.notify)
      app.notify(this.savedCount === 1 ? "Capture saved." : `Saved ${this.savedCount} captures.`);
    this.savedCount = this.failedCount = 0;
  }

  constructor() {
    captures.onNewPage = (items) => this.observe(items);
    app.onSignOut(() => {
      this.generation++;
      this.cancelAll();
      this.jobs.clear();
      this.files.clear();
      this.running = this.savedCount = this.failedCount = 0;
      this.ready = false;
      this.manualOnly = false;
      this.saving = false;
      this.prefs = { ...defaults };
      this.lastCheck = null;
      clearInterval(this.timer);
    });
  }

  async init() {
    const generation = this.generation;
    try {
      const archive = await api.archive();
      if (generation !== this.generation) return;
      for (const [id, path] of Object.entries(archive.files)) this.files.set(id, path);
      this.prefs = archive.preferences ?? { ...defaults };
      this.manualOnly = false;
      this.ready = true;
      this.schedule();
    } catch (error) {
      if (generation !== this.generation) return;
      this.manualOnly = true;
      this.ready = true;
      app.fail(error);
    }
  }

  async configure(change: Partial<BackupPreferences>) {
    if (!this.ready || this.manualOnly || this.saving) return;
    const generation = this.generation;
    this.saving = true;
    try {
      const prefs = { ...this.prefs, ...change };
      await api.archive(prefs);
      if (generation !== this.generation) return;
      this.prefs = prefs;
      for (const job of this.jobs.values())
        if (job.automatic && job.status === "queued" && !eligible(job.item, prefs)) {
          this.cancel(job);
          // A settings change is temporary. Keep only explicit cancellations suppressed.
          this.jobs.delete(job.item.id);
        }
      this.schedule();
      this.pump();
    } catch (error) {
      if (generation === this.generation) app.fail(error);
    } finally {
      if (generation === this.generation) this.saving = false;
    }
  }

  private schedule() {
    clearInterval(this.timer);
    if (this.prefs.since === null) return;
    void this.scan();
    this.timer = setInterval(() => void this.scan(), this.prefs.minutes * 60000);
  }

  observe(items: Capture[]) {
    if (!this.ready || this.manualOnly || this.prefs.since === null) return;
    for (const c of items)
      if (
        eligible(c, this.prefs) &&
        (!this.jobs.has(c.id) || this.jobs.get(c.id)?.status === "failed") &&
        !this.files.has(c.id)
      )
        void this.enqueue(c, true);
  }

  async scan(selection?: Selection) {
    const all = !!selection;
    if (!this.ready || this.scanning || (!all && this.prefs.since === null)) return;
    const id = ++this.scanId;
    this.scanning = true;
    this.checkingHistory = all;
    try {
      const known = [...this.files.keys()];
      const archive = this.manualOnly ? { files: Object.fromEntries(this.files) } : await api.archive();
      if (id !== this.scanId) return;
      for (const key of known) {
        if (!archive.files[key]) {
          this.files.delete(key);
          if (this.jobs.get(key)?.status === "saved") this.jobs.delete(key);
        }
      }
      const seen = new SvelteSet<string>();
      for (const kind of ["clip", "screenshot"] as const) {
        const filter = selection ? selection.kind : this.prefs.kind;
        if (filter && filter !== kind) continue;
        let cursor: PageCursor | null = null;
        const cursors = new SvelteSet<string>();
        do {
          if (id !== this.scanId || (!all && this.prefs.since === null)) return;
          const chunk = await api.capturePage(kind, cursor);
          if (id !== this.scanId) return;
          for (const c of chunk.items) {
            if (seen.has(c.id)) continue;
            seen.add(c.id);
            if (!selection || c.state || this.files.has(c.id) || selection.excluded.has(c.id)) continue;
            if (
              selection.game !== null &&
              c.titleName !== selection.game &&
              !(selection.titleId && c.titleId === selection.titleId)
            )
              continue;
            void this.enqueue(c);
          }
          if (!all) this.observe(chunk.items);
          // Adjacent pages can overlap completely during concurrent uploads.
          cursor = chunk.next;
          if (cursor) {
            const key = cursor.continuation ?? "skip:" + cursor.skip;
            if (cursors.has(key) || cursors.size >= 1000)
              throw new Error("Xbox paging stalled. Try again later.");
            cursors.add(key);
          }
        } while (cursor);
      }
      if (!all) this.lastCheck = Date.now();
      else app.notify("Finished checking selected captures.");
    } catch (error) {
      if (id === this.scanId) app.fail(error);
    } finally {
      if (id === this.scanId) {
        this.scanning = this.checkingHistory = false;
        this.report();
      }
    }
  }

  enqueue(item: Capture, automatic = false): Promise<string | null> {
    if (!this.ready) {
      app.fail("Capture history isn't ready. Try again shortly.");
      return Promise.resolve(null);
    }
    const old = this.jobs.get(item.id);
    if (old && ["queued", "canceling", "running"].includes(old.status)) return old.result;
    const job = new Transfer(item, automatic);
    this.jobs.set(item.id, job);
    this.pump();
    return job.result;
  }

  private pump() {
    for (const job of this.jobs.values()) {
      if (this.running >= this.prefs.parallel) break;
      if (job.status === "queued") void this.run(job);
    }
  }

  private async run(job: Transfer) {
    const generation = this.generation;
    this.running++;
    job.status = "running";
    const start = performance.now();
    try {
      const result = await api.downloadCapture(
        job.item,
        (bytes, total) => {
          job.bytes = bytes;
          job.total = total;
          job.rate = (bytes * 1000) / Math.max(1, performance.now() - start);
        },
        job.automatic,
        job.transferId,
      );
      if (generation !== this.generation) return;
      job.status = "saved";
      if (!this.files.has(job.item.id)) this.savedCount++;
      this.files.set(job.item.id, result.path);
      job.finish(result.path);
    } catch (error) {
      if (generation !== this.generation) return;
      const userCanceled = this.jobs.get(job.item.id)?.status === "canceling";
      job.status = isCommandError(error) && error.kind === "canceled" ? "canceled" : "failed";
      if (job.status === "canceled" && job.automatic && !userCanceled) this.jobs.delete(job.item.id);
      if (job.status === "failed") this.failedCount++;
      job.error = errorText(error);
      if (isCommandError(error) && error.kind === "signInRequired") app.fail(error);
    } finally {
      job.finish(null);
      if (generation === this.generation) {
        this.running--;
        this.pump();
        this.report();
      }
    }
  }

  cancel(job: Transfer) {
    if (job.status === "queued") {
      job.status = "canceled";
      job.finish(null);
    } else if (job.status === "running") {
      job.status = "canceling";
      void api.cancelCapture(job.item.id, job.transferId).catch((error) => {
        if (job.status === "canceling") {
          job.status = "running";
          app.fail(error);
        }
      });
    }
  }
  cancelAll() {
    this.scanId++;
    this.scanning = this.checkingHistory = false;
    for (const job of this.jobs.values()) this.cancel(job);
  }
}

export const archive = new CaptureArchive();
