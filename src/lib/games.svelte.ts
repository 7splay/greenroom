import { api, errorText, type Game } from "./api";
import { DEFAULT_QUERY, type GameQuery } from "./games";
import { GAMES_ART_PRELOAD, warmImages } from "./images";
import { app } from "./state.svelte";

const QUERY_KEY = "greenroom.games.query";
const LAYOUT_KEY = "greenroom.games.layout";

function savedQuery(): GameQuery {
  try {
    const saved = JSON.parse(globalThis.localStorage?.getItem(QUERY_KEY) ?? "{}") as Partial<GameQuery>;
    return { ...DEFAULT_QUERY, ...saved, search: "" };
  } catch {
    return { ...DEFAULT_QUERY };
  }
}

class GameStore {
  items = $state<Game[]>([]);
  playtime = $state<Record<string, number>>({});
  loading = $state(false);
  loaded = $state(false);
  /** The last load failed (the error banner says why). */
  failed = $state(false);
  playtimeLoading = $state(false);
  query = $state<GameQuery>(savedQuery());
  layout = $state<"grid" | "list">(globalThis.localStorage?.getItem(LAYOUT_KEY) === "list" ? "list" : "grid");
  /** Open detail page, by title id. */
  openId = $state<string | null>(null);
  private epoch = 0;
  private playtimeRun = 0;
  private pendingOpen: { titleId: string | null; name: string } | null = null;

  constructor() {
    app.onSignOut(() => {
      this.epoch++;
      this.items = [];
      this.playtime = {};
      this.loaded = false;
      this.loading = false;
      this.failed = false;
      this.playtimeLoading = false;
      this.openId = null;
    });
  }

  saveQuery() {
    const { search: _search, ...rest } = this.query;
    globalThis.localStorage?.setItem(QUERY_KEY, JSON.stringify(rest));
  }

  setLayout(layout: "grid" | "list") {
    this.layout = layout;
    globalThis.localStorage?.setItem(LAYOUT_KEY, layout);
  }

  async refresh() {
    if (this.loading) return;
    const epoch = this.epoch;
    this.loading = true;
    this.failed = false;
    try {
      const games = await api.listGames();
      if (epoch !== this.epoch) return;
      // First screen of covers only, with a timeout — never wait on the whole library.
      await warmImages(
        games.map((g) => g.cover ?? g.square),
        { limit: GAMES_ART_PRELOAD },
      );
      if (epoch !== this.epoch) return;
      this.items = games;
      this.loaded = true;
      if (!games.length) app.notify("No games returned.");
      this.resolvePendingOpen();
      void this.loadPlaytime(games);
    } catch (error) {
      if (epoch === this.epoch) {
        this.failed = true;
        app.fail(error);
        this.pendingOpen = null;
      }
    } finally {
      if (epoch === this.epoch) this.loading = false;
    }
  }

  private async loadPlaytime(games: Game[]) {
    const run = ++this.playtimeRun;
    const epoch = this.epoch;
    const current = () => run === this.playtimeRun && epoch === this.epoch;
    this.playtimeLoading = true;
    try {
      const minutes = await api.playtime(games.map((g) => g.titleId));
      if (current()) this.playtime = minutes;
    } catch (error) {
      void api.log(`playtime unavailable: ${errorText(error)}`);
    } finally {
      if (current()) this.playtimeLoading = false;
    }
  }

  ensure() {
    if (!this.loaded && !this.loading) void this.refresh();
  }

  get(titleId: string | null): Game | undefined {
    return this.items.find((g) => g.titleId === titleId);
  }

  /** Cross-link from a capture: switch to Games and open the title once it's loaded. */
  openFromCapture(titleId: string | null, name: string) {
    void api.log(`open game from capture titleId=${titleId ?? "-"}`);
    app.go("games");
    this.pendingOpen = { titleId, name };
    if (this.loaded) this.resolvePendingOpen();
    else this.ensure();
  }

  private resolvePendingOpen() {
    const pending = this.pendingOpen;
    if (!pending) return;
    this.pendingOpen = null;
    const match = this.items.find(
      (g) => (pending.titleId != null && g.titleId === pending.titleId) || g.name === pending.name,
    );
    if (match) this.openId = match.titleId;
    else app.fail(`${pending.name} isn't in your game history.`);
  }
}

export const games = new GameStore();
