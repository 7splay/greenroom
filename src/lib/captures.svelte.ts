import { api, errorText, type Capture, type CaptureKind, type PageCursor } from "./api";
import { batches, DELETE_BATCH, mergeCaptures, withoutIds } from "./capture-list";
import { app } from "./state.svelte";

/**
 * Xbox sometimes leaves a capture out of its list for a moment, often right after it was used. It is
 * only gone when it stays away for this long.
 */
const GRACE_MS = 20_000;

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
  private paging = false;
  private refreshAfterPage = false;
  /** Since when Xbox has left out captures that are still shown. */
  private missing: Record<CaptureKind, Map<string, number>> = { clip: new Map(), screenshot: new Map() };
  /** Invalidate pending reads and writes on sign-out. */
  private session = 0;
  /** Ids being deleted right now; pages loaded meanwhile leave them out. */
  private deleting = new Set<string>();
  // A delete can finish while an older read is still in flight.
  private readExclusions?: Set<string>;

  constructor() {
    app.onSignOut(() => {
      this.session++;
      this.deleting.clear();
      this.readExclusions = undefined;
      this.items = [];
      this.feeds = fresh();
      this.loaded = false;
      this.loading = false;
      this.paging = this.refreshAfterPage = false;
    });
  }

  get hasMore(): boolean {
    return KINDS.some((k) => !this.feeds[k].done);
  }

  /** In the background, errors aren't shown and captures don't vanish before `GRACE_MS`. */
  async refresh(background = false) {
    if (background && this.deleting.size) return;
    if (this.loading) {
      // A first-page request already in flight can serve multiple tab changes.
      if (this.paging) this.refreshAfterPage = true;
      return;
    }
    await this.load("refresh", background);
  }

  /** Next page of each kind that has more. */
  async loadMore() {
    if (this.loading || !this.hasMore) return;
    await this.load("more");
  }

  private async load(mode: "refresh" | "more", background = false) {
    const reset = mode === "refresh";
    const feeds = reset ? fresh() : this.feeds;
    this.paging = !reset;
    const epoch = this.session;
    const excluded = new Set(this.deleting);
    this.readExclusions = excluded;
    this.loading = true;
    const failures: string[] = [];
    try {
      const results = await Promise.all(
        KINDS.filter((k) => !feeds[k].done).map(async (kind) => {
          try {
            return { kind, chunk: await api.capturePage(kind, feeds[kind].cursor) };
          } catch (error) {
            if (typeof error === "object" && error && "kind" in error && error.kind !== "message")
              throw error;
            failures.push(`${kind === "clip" ? "Clips" : "Screenshots"}: ${errorText(error)}`);
            return null;
          }
        }),
      );
      if (epoch !== this.session) return;
      let items = this.items;
      for (const result of results) {
        if (!result) continue;
        const incoming = result.chunk.items.filter((c) => !excluded.has(c.id));
        const next = result.chunk.items.length ? result.chunk.next : null;
        if (reset) {
          // Keep the loaded tail and its cursor only when the new page overlaps it.
          const ids = new Set(incoming.map((c) => c.id));
          const previous = items.filter((c) => c.kind === result.kind);
          let overlap = previous.length - 1;
          while (overlap >= 0 && !ids.has(previous[overlap]!.id)) overlap--;
          // What the new page should have had stays for now, unless the user asked for this refresh.
          const now = Date.now();
          const since = (c: Capture) => this.missing[result.kind].get(c.id) ?? now;
          const covered = next ? previous.slice(0, overlap + 1) : previous;
          const missing = covered.filter((c) => background && !ids.has(c.id) && now - since(c) < GRACE_MS);
          this.missing[result.kind] = new Map(missing.map((c) => [c.id, since(c)]));
          incoming.push(...missing);
          items = items.filter((c) => c.kind !== result.kind);
          if (next && overlap >= 0 && overlap + 1 < previous.length) {
            items = mergeCaptures(items, mergeCaptures(incoming, previous.slice(overlap + 1)));
            // The retained cursor can point past items removed since it was issued.
            // Skip offsets count the captures still listed, so continue after the
            // captures of this kind that are still loaded.
            const kept = items.filter((c) => c.kind === result.kind).length - missing.length;
            const previousFeed = this.feeds[result.kind];
            this.feeds[result.kind] = {
              cursor: previousFeed.cursor
                ? { ...previousFeed.cursor, skip: kept }
                : { continuation: null, skip: kept },
              done: previousFeed.done,
            };
            continue;
          }
        }
        items = mergeCaptures(items, incoming);
        this.feeds[result.kind] = { cursor: next, done: !next };
      }
      this.items = items;
      const firstLoad = !this.loaded;
      this.loaded = true;
      if (failures.length) {
        if (!background) app.fail(failures.join("\n"));
      } else if (reset && !items.length && firstLoad)
        app.notify("No captures returned. Clips that were never uploaded from the console can't be shown.");
    } catch (error) {
      if (epoch === this.session) app.fail(error);
    } finally {
      if (epoch === this.session) {
        this.readExclusions = undefined;
        this.loading = this.paging = false;
        if (this.refreshAfterPage) {
          this.refreshAfterPage = false;
          await this.refresh();
        }
      }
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
    for (const c of targets) {
      this.deleting.add(c.id);
      this.readExclusions?.add(c.id);
    }
    this.items = withoutIds(this.items, this.deleting);
    const deletedIds: string[] = [];
    const messages: string[] = [];
    let thrown: unknown = null;
    try {
      for (const batch of batches(targets, DELETE_BATCH)) {
        // The rest is none of the next account's business.
        if (session !== this.session) break;
        const outcome = await api.deleteCaptures(batch);
        deletedIds.push(...outcome.deleted);
        messages.push(...outcome.failed.map((f) => f.message));
      }
    } catch (error) {
      thrown = error;
    } finally {
      if (session === this.session) for (const c of targets) this.deleting.delete(c.id);
    }
    if (thrown && session === this.session) app.fail(thrown);
    const deleted = new Set(deletedIds);
    if (session !== this.session) return deleted.size;
    const kept = targets.filter((c) => !deleted.has(c.id));
    for (const c of kept) this.readExclusions?.delete(c.id);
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
