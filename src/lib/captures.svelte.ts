import { api, errorText, type Capture, type CaptureKind, type PageCursor } from "./api";
import { batches, DELETE_BATCH, mergeCaptures, withoutIds } from "./capture-list";
import { app } from "./state.svelte";

type Feed = { cursor: PageCursor | null; done: boolean };
const KINDS: CaptureKind[] = ["clip", "screenshot"];
const fresh = (): Record<CaptureKind, Feed> => ({
  clip: { cursor: null, done: false },
  screenshot: { cursor: null, done: false },
});

/** Clips and screenshots, loaded a page (100 per kind) at a time. */
class CaptureStore {
  items = $state<Capture[]>([]);
  loading = $state(false);
  loaded = $state(false);
  feeds = $state(fresh());
  private epoch = 0;
  /** Bumped on sign-out only; a refresh doesn't cancel deletes. */
  private session = 0;
  /** Ids being deleted right now; pages loaded meanwhile leave them out. */
  private deleting = new Set<string>();

  constructor() {
    app.onSignOut(() => {
      this.epoch++;
      this.session++;
      this.items = [];
      this.feeds = fresh();
      this.loaded = false;
      this.loading = false;
    });
  }

  get hasMore(): boolean {
    return KINDS.some((k) => !this.feeds[k].done);
  }

  async refresh() {
    if (this.loading) return;
    this.epoch++;
    this.feeds = fresh();
    await this.load(true);
  }

  /** Next page of each kind that has more. */
  async loadMore() {
    if (this.loading || !this.hasMore) return;
    await this.load(false);
  }

  private async load(reset: boolean) {
    const epoch = this.epoch;
    this.loading = true;
    const failures: string[] = [];
    try {
      const results = await Promise.all(
        KINDS.filter((k) => !this.feeds[k].done).map(async (kind) => {
          try {
            return { kind, chunk: await api.capturePage(kind, this.feeds[kind].cursor) };
          } catch (error) {
            if (typeof error === "object" && error && "kind" in error && error.kind !== "message")
              throw error;
            failures.push(`${kind === "clip" ? "Clips" : "Screenshots"}: ${errorText(error)}`);
            return null;
          }
        }),
      );
      if (epoch !== this.epoch) return;
      let items = reset ? [] : this.items;
      for (const result of results) {
        if (!result) continue;
        items = mergeCaptures(
          items,
          result.chunk.items.filter((c) => !this.deleting.has(c.id)),
        );
        // Empty page = end, even if a stale continuation token sneaks through.
        const next = result.chunk.items.length ? result.chunk.next : null;
        this.feeds[result.kind] = { cursor: next, done: !next };
      }
      this.items = items;
      this.loaded = true;
      if (failures.length) app.fail(failures.join("\n"));
      else if (reset && !items.length)
        app.notify("No captures returned. Clips that were never uploaded from the console can't be shown.");
    } catch (error) {
      if (epoch === this.epoch) app.fail(error);
    } finally {
      if (epoch === this.epoch) this.loading = false;
    }
  }

  ensure() {
    if (!this.loaded && !this.loading) void this.refresh();
  }

  forGame(titleId: string, name: string): Capture[] {
    return this.items.filter((c) => (c.titleId != null && c.titleId === titleId) || c.titleName === name);
  }

  replace(updated: Capture) {
    this.items = this.items.map((c) => (c.id === updated.id ? updated : c));
  }

  /**
   * Removes captures right away and deletes them on Xbox in batches; anything that
   * wasn't deleted comes back. Callers must have asked the user to confirm first.
   */
  async remove(targets: Capture[]): Promise<number> {
    if (!targets.length) return 0;
    const session = this.session;
    for (const c of targets) this.deleting.add(c.id);
    this.items = withoutIds(this.items, this.deleting);
    const deletedIds: string[] = [];
    const messages: string[] = [];
    let thrown: unknown = null;
    try {
      for (const batch of batches(targets, DELETE_BATCH)) {
        const outcome = await api.deleteCaptures(batch);
        deletedIds.push(...outcome.deleted);
        messages.push(...outcome.failed.map((f) => f.message));
      }
    } catch (error) {
      thrown = error;
    } finally {
      for (const c of targets) this.deleting.delete(c.id);
    }
    if (thrown) app.fail(thrown);
    const deleted = new Set(deletedIds);
    if (session !== this.session) return deleted.size;
    const kept = targets.filter((c) => !deleted.has(c.id));
    if (kept.length) {
      this.items = mergeCaptures(this.items, kept);
      if (!thrown)
        app.fail(
          `${kept.length} of ${targets.length} couldn't be deleted: ${messages[0] ?? "unknown error"}`,
        );
    }
    if (deleted.size)
      app.notify(deleted.size === 1 ? "Deleted from Xbox." : `Deleted ${deleted.size} captures.`);
    return deleted.size;
  }
}

export const captures = new CaptureStore();
