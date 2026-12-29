import { beforeEach, expect, it, vi } from "vitest";
import { api, type Game, type GamePassNews } from "./api";
import { DEFAULT_QUERY, DEFAULT_SOURCES, filterGames } from "./games";
import { games } from "./games.svelte";
vi.hoisted(() => vi.stubGlobal("localStorage", { getItem: vi.fn(), setItem: vi.fn() }));

vi.mock("./state.svelte", () => ({ app: { onSignOut: vi.fn(), fail: vi.fn() } }));
vi.mock("./api", () => ({
  api: {
    gamePassDates: vi.fn(),
    gamePassNews: vi.fn(),
    gamePassProducts: vi.fn(),
    gamePassIds: vi.fn(),
    log: vi.fn(),
  },
  errorText: String,
}));

function game(id: string) {
  return { titleId: id, productId: id, name: id, isGame: true, platforms: ["Xbox Series"] } as Game;
}
function tier(...ids: string[]) {
  return {
    ids,
    items: ids.map(game),
    fetched: ids,
    loaded: true,
    loading: false,
    failed: false,
    hydrating: false,
  };
}
async function loadNews(news: GamePassNews) {
  games.loaded = true;
  vi.mocked(api.gamePassNews).mockResolvedValue(news);
  games.ensureSources();
  await vi.waitFor(() => expect(games.passListCount("added")).not.toBeNull());
}
const products = (rows: Game[]) => rows.map((row) => row.productId);
beforeEach(() => {
  vi.resetAllMocks();
  games.loaded = false;
  games.resetCatalog();
  games.items = [];
  games.query = {
    ...DEFAULT_QUERY,
    excludeLowerTiers: true,
    sources: { ...DEFAULT_SOURCES, played: false, gamePassUltimate: true },
  };
  games.essentialState = tier(" a ");
  games.premiumState = tier("B", "A");
  games.ultimateState = tier("A", "b", "C");
});
it("compares normalized products across tiers and restores the full list when disabled", () => {
  expect(games.libraryItems.map((g) => g.productId)).toEqual(["C"]);
  expect(games.sourceCount("gamePassUltimate")).toBe(1);
  expect(games.availableCount).toBe(1);
  games.query.excludeLowerTiers = false;
  expect(games.libraryItems).toHaveLength(3);
  expect(games.availableCount).toBe(3);
});
it("subtracts only Essential from Premium and ignores the preference on Essential", () => {
  games.query.sources = { ...DEFAULT_SOURCES, played: false, gamePassPremium: true };
  expect(games.libraryItems.map((g) => g.productId)).toEqual(["B"]);
  games.query.sources = { ...DEFAULT_SOURCES, played: false, gamePassEssential: true };
  expect(games.libraryItems).toHaveLength(1);
});
it("filters Played and Installed against full indexes before products load", () => {
  games.ultimateState.items = [];
  games.query.sources.played = true;
  games.items = [game("A"), game("C")];
  games.installedApps = ["A", "C"].map((id) => ({
    titleId: id,
    productId: id,
    name: id,
    isGame: true,
  })) as typeof games.installedApps;
  games.query.sources.installed = true;
  expect(games.libraryItems.map((g) => g.productId)).toEqual(["C"]);
});
it("samples only eligible ids beyond the loaded page", async () => {
  games.ultimateState.items = [game("A")];
  games.ultimateState.fetched = ["A"];
  vi.mocked(api.gamePassProducts).mockResolvedValue([game("C")]);
  expect((await games.pickTierGame(null, () => false))?.productId).toBe("C");
  expect(api.gamePassProducts).toHaveBeenCalledWith(["C"]);
});
it("withholds results and counts until lower tiers are available and retries a failed index", async () => {
  games.essentialState = { ...tier(), loaded: false, loading: true };
  expect(games.catalogLoading).toBe(true);
  expect(games.libraryItems).toEqual([]);
  expect(games.sourceCount("gamePassUltimate")).toBeNull();
  games.essentialState = { ...tier(), loaded: false, failed: true };
  expect(games.catalogFailed).toBe(true);
  expect(games.catalogReady).toBe(false);
  expect(games.libraryItems).toEqual([]);
  vi.mocked(api.gamePassIds).mockResolvedValue(["A"]);
  games.retrySelected();
  await vi.waitFor(() => expect(games.catalogReady).toBe(true));
  expect(api.gamePassIds).toHaveBeenCalledExactlyOnceWith("essential");
  expect(games.availableCount).toBe(1);
});

it("searches later tier pages without leaving Game Pass or losing exclusions", async () => {
  games.ultimateState.items = [game("A")];
  games.ultimateState.fetched = ["A"];
  games.query.search = "rally";
  games.query.platform = "Xbox Series";
  const rally = { ...game("C"), name: "Neon Drift Rally" };
  vi.mocked(api.gamePassProducts).mockResolvedValue([
    { ...game("b"), name: "Other Rally", titleId: "C" },
    rally,
  ]);
  expect(games.searchingStore).toBe(false);
  await games.searchNextPage();
  expect(filterGames(games.libraryItems, games.query, {})).toEqual([rally]);
  expect(games.hasMoreGamePass).toBe(false);
  games.query.sources = { ...DEFAULT_SOURCES };
  expect(games.searchingStore).toBe(true);
});

it("retries the same page when tier search fails", async () => {
  games.query.search = "C";
  games.ultimateState.items = [];
  games.ultimateState.fetched = ["A", "b"];
  vi.mocked(api.gamePassProducts)
    .mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValueOnce([game("C")]);
  await games.searchNextPage();
  expect(games.pageFailed).toBe(true);
  expect(games.ultimateState.fetched).toEqual(["A", "b"]);
  games.retrySelected();
  await vi.waitFor(() => expect(games.libraryItems).toHaveLength(1));
  expect(vi.mocked(api.gamePassProducts).mock.calls).toEqual([[["C"]], [["C"]]]);
});

it("skips excluded products before paging and reuses loaded tiers when switching back", async () => {
  games.ultimateState.items = [];
  games.ultimateState.fetched = [];
  vi.mocked(api.gamePassProducts).mockResolvedValueOnce([game("C")]);
  await games.searchNextPage();
  expect(api.gamePassProducts).toHaveBeenCalledExactlyOnceWith(["C"]);
  games.query.excludeLowerTiers = false;
  await games.searchNextPage();
  expect(api.gamePassProducts).toHaveBeenCalledTimes(1);
  expect(games.libraryItems).toHaveLength(3);
  expect(games.hasMoreGamePass).toBe(false);
});
it("shows matching Store hits from unread pages only when included in this tier", () => {
  games.ultimateState.items = [];
  games.ultimateState.fetched = [];
  games.query.search = "race";
  games.storeQuery = "race";
  games.storeResults = ["A", "B", "C", "D"].map((id) => ({ ...game(id), name: "Race " + id }));
  expect(games.searchLibrary.map((g) => g.productId)).toEqual(["C"]);
  games.query.search = "rally";
  expect(games.searchLibrary).toEqual([]);
});

it("shows never-played games on the first Ultimate page with Not started saved", async () => {
  const ids = Array.from({ length: 913 }, (_, i) => String(i + 1));
  games.query.status = "notStarted";
  games.query.sort = "timePlayed";
  games.query.excludeLowerTiers = false;
  games.ultimateState = { ...tier(...ids), items: [], fetched: [] };
  games.items = [
    { ...game("1"), completion: "completed", hasAchievements: true, lastPlayed: "2026-01-01" },
    { ...game("2"), completion: "notStarted", hasAchievements: true, lastPlayed: "2026-01-01" },
    { ...game("3"), completion: "none", hasAchievements: false, lastPlayed: "2026-01-01" },
  ];
  vi.mocked(api.gamePassProducts).mockImplementation(async (batch) =>
    batch.map((id) => ({
      ...game(id),
      isGamePass: true,
      completion: "none",
      hasAchievements: false,
      lastPlayed: null,
    })),
  );
  await games.loadMoreGamePass();
  const shown = filterGames(games.libraryItems, games.query, {});
  expect(shown).toHaveLength(38);
  expect(shown.map((g) => g.titleId)).toContain("2");
  expect(shown.map((g) => g.titleId)).not.toContain("3");
  expect(games.hasMoreGamePass).toBe(true);
  expect(api.gamePassProducts).toHaveBeenCalledTimes(1);
  await games.loadMoreGamePass();
  expect(filterGames(games.libraryItems, games.query, {})).toHaveLength(78);
});

it("orders the full catalog before paging and keeps unknown dates last in both directions", async () => {
  const ids = Array.from({ length: 90 }, (_, i) => String(i + 1));
  games.ultimateState = { ...tier(...ids), items: [game("1")], fetched: ["1"] };
  await games.ensureDates();
  expect(api.gamePassDates).not.toHaveBeenCalled();
  games.query.sort = "dateAdded";
  expect(games.catalogLoading).toBe(true);
  vi.mocked(api.gamePassDates).mockResolvedValue({
    dates: Object.fromEntries(ids.slice(0, -1).map((id) => [id, Number(id)])),
    titleIds: {},
  });
  await games.ensureDates();
  expect(games.libraryItems).toEqual([]);
  vi.mocked(api.gamePassProducts).mockImplementation(async (batch) => batch.map(game));
  await games.loadMoreGamePass();
  expect(vi.mocked(api.gamePassProducts).mock.calls[0]?.[0][0]).toBe("89");
  const order = () => filterGames(games.libraryItems, games.query, {}, games.dates).map((g) => g.productId);
  expect(order()[0]).toBe("89");
  await games.loadMoreGamePass();
  await games.loadMoreGamePass();
  expect(order()).toEqual([...ids.slice(0, -1).reverse(), "90"]);
  games.query.reverse = true;
  await games.ensureDates();
  expect(api.gamePassDates).toHaveBeenCalledTimes(1);
  expect(order()).toEqual(ids);
});
it("retries an Essential date request and keeps undated games", async () => {
  games.query.sources = { ...DEFAULT_SOURCES, played: false, gamePassEssential: true };
  games.query.sort = "dateAdded";
  vi.mocked(api.gamePassDates)
    .mockRejectedValueOnce(new Error())
    .mockResolvedValueOnce({ dates: {}, titleIds: {} });
  await games.ensureDates();
  expect(games.catalogFailed).toBe(true);
  games.retrySelected();
  await vi.waitFor(() => expect(games.catalogReady).toBe(true));
  expect(games.libraryItems).toHaveLength(1);
});

it("updates every tier count together even when another tier is selected", () => {
  expect(games.sourceCount("gamePassEssential")).toBe(1);
  expect(games.sourceCount("gamePassPremium")).toBe(1);
  games.query.sources = { ...DEFAULT_SOURCES, played: false, gamePassPremium: true };
  expect(games.sourceCount("gamePassUltimate")).toBe(1);
  games.query.excludeLowerTiers = false;
  expect(games.sourceCount("gamePassPremium")).toBe(2);
  expect(games.sourceCount("gamePassUltimate")).toBe(3);
});
it("loads progress matches and unknown editions without paging through 343 products", async () => {
  const ids = Array.from({ length: 343 }, (_, i) => String(i + 1));
  games.ultimateState = { ...tier(...ids), items: [], fetched: [] };
  games.query.sort = "dateAdded";
  games.query.status = "inProgress";
  games.loaded = true;
  games.items = [{ ...game("X"), titleId: "342", completion: "inProgress" }];
  vi.mocked(api.gamePassDates).mockResolvedValue({
    dates: { "342": 123 },
    titleIds: Object.fromEntries(ids.slice(0, -1).map((id) => [id, id])),
  });
  vi.mocked(api.gamePassProducts).mockImplementation(async (batch) => batch.map(game));
  await games.ensureDates();
  await games.loadMoreGamePass();
  expect(api.gamePassProducts).toHaveBeenCalledExactlyOnceWith(["342", "343"]);
  expect(games.hasMoreGamePass).toBe(false);
  expect(games.availableCount).toBe(343);
  games.query.status = "all";
  expect(games.hasMoreGamePass).toBe(true);
  games.loaded = false;
});

it.each(["lastPlayed", "timePlayed", "name", "completion", "achievements"] as const)(
  "shows progress immediately while resolving editions for %s",
  async (sort) => {
    const ids = Array.from({ length: 343 }, (_, i) => String(i + 1));
    games.ultimateState = { ...tier(...ids), items: [], fetched: [] };
    games.query.sort = sort;
    games.query.status = "inProgress";
    games.loaded = true;
    games.items = [
      { ...game("340"), completion: "inProgress" },
      { ...game("X"), titleId: "342", completion: "inProgress" },
    ];
    vi.mocked(api.gamePassDates).mockResolvedValue({
      dates: {},
      titleIds: Object.fromEntries(ids.map((id) => [id, id])),
    });
    vi.mocked(api.gamePassProducts).mockImplementation(async (batch) => batch.map(game));
    const pending = games.ensureDates();
    expect(games.libraryItems.map((g) => g.titleId)).toEqual(["340"]);
    expect(games.checkingEditions).toBe(true);
    await games.loadMoreGamePass();
    await pending;
    expect(api.gamePassProducts).toHaveBeenNthCalledWith(1, ["340"]);
    await games.loadMoreGamePass();
    expect(api.gamePassProducts).toHaveBeenNthCalledWith(2, ["342"]);
    expect(games.libraryItems.map((g) => g.titleId)).toEqual(["340", "342"]);
    expect(games.hasMoreGamePass).toBe(false);
    games.loaded = false;
  },
);

it("shows what is new and what leaves in the selected tier, in the order of the dates", async () => {
  games.query.excludeLowerTiers = false;
  games.query.sort = "name";
  games.query.reverse = true;
  await loadNews({ added: { c: 10, b: 30, a: 20, other: 40 }, leaving: { b: 200, a: 100 } });
  expect(games.passListCount("all")).toBeNull();
  expect(games.passListCount("added")).toBe(3);
  expect(products(games.arrange(games.libraryItems))).toEqual(["C", "b", "A"]);

  games.query.passList = "added";
  expect(products(games.arrange(games.libraryItems))).toEqual(["b", "A", "C"]);
  expect(games.availableCount).toBe(3);
  games.query.passList = "leaving";
  expect(products(games.arrange(games.libraryItems))).toEqual(["A", "b"]);
  expect(games.availableCount).toBe(2);
  expect(games.listDates.a).toBe(100);

  games.query.sources = { ...DEFAULT_SOURCES, played: false, gamePassEssential: true };
  expect(games.passListCount("added")).toBe(1);
  expect(products(games.libraryItems)).toEqual([" a "]);
  games.query.sources = { ...DEFAULT_SOURCES, played: false, gamePassUltimate: true };
  games.query.excludeLowerTiers = true;
  expect(games.passListCount("leaving")).toBe(0);
  expect(games.libraryItems).toEqual([]);
  expect(games.catalogReady).toBe(true);

  games.query.passList = "all";
  expect(games.order).toEqual({ sort: "name", reverse: true });
  expect(products(games.libraryItems)).toEqual(["C"]);
});

it("loads only the products on the short list", async () => {
  const ids = Array.from({ length: 300 }, (_, i) => String(i + 1));
  games.ultimateState = { ...tier(...ids), items: [], fetched: ["1"] };
  games.query.excludeLowerTiers = false;
  await loadNews({ added: { "250": 1, "299": 2 }, leaving: { "9": 1 } });
  games.query.passList = "added";
  expect(games.hasMoreGamePass).toBe(true);
  vi.mocked(api.gamePassProducts).mockImplementation(async (batch) => batch.map(game));
  await games.loadMoreGamePass();
  expect(api.gamePassProducts).toHaveBeenCalledExactlyOnceWith(["299", "250"]);
  expect(games.hasMoreGamePass).toBe(false);
  expect((await games.pickTierGame("250", () => false))?.productId).toBe("299");
  expect(api.gamePassDates).not.toHaveBeenCalled();

  // Other filters still work: which games in progress leave soon?
  games.query.passList = "leaving";
  games.query.status = "inProgress";
  games.items = ["9", "10"].map((id) => ({ ...game(id), completion: "inProgress" }) as Game);
  expect(products(games.libraryItems)).toEqual(["9"]);
  games.items = [];
  expect(games.libraryItems).toEqual([]);
});

it("waits for the short lists only when one is open, and retries them", async () => {
  games.loaded = true;
  vi.mocked(api.gamePassNews).mockRejectedValueOnce(new Error("offline"));
  games.ensureSources();
  expect(games.catalogReady).toBe(true);
  games.query.passList = "leaving";
  expect(games.catalogLoading).toBe(true);
  expect(games.passListCount("leaving")).toBeNull();
  await vi.waitFor(() => expect(games.catalogFailed).toBe(true));
  expect(games.passListFailed).toBe(true);
  games.query.passList = "all";
  expect(games.catalogFailed).toBe(false);

  // Coming back to the page doesn't ask again right away, but "Try again" does.
  games.ensureSources();
  expect(api.gamePassNews).toHaveBeenCalledTimes(1);
  games.query.passList = "leaving";
  vi.mocked(api.gamePassNews).mockResolvedValueOnce({ added: {}, leaving: { c: 1 } });
  games.retrySelected();
  await vi.waitFor(() => expect(products(games.libraryItems)).toEqual(["C"]));
  expect(games.catalogFailed).toBe(false);
  // The tier itself was fine, so it isn't loaded again.
  expect(api.gamePassIds).not.toHaveBeenCalled();
});

it("updates the lists and the tiers behind the scenes when the window stays open", async () => {
  games.query.excludeLowerTiers = false;
  await loadNews({ added: { a: 1 }, leaving: {} });
  games.query.passList = "added";
  const start = Date.now();
  const now = vi.spyOn(Date, "now").mockReturnValue(start + 5 * 3600_000);
  games.ensureSources();
  expect(api.gamePassNews).toHaveBeenCalledTimes(1);
  now.mockReturnValue(start + 7 * 3600_000);
  vi.mocked(api.gamePassNews).mockResolvedValue({ added: { a: 1, new: 2 }, leaving: {} });
  vi.mocked(api.gamePassIds).mockImplementation(async (name) => {
    if (name === "essential") throw new Error("offline");
    return ["A", "b", "C", "NEW"];
  });
  games.ensureSources();
  // Nothing disappears meanwhile.
  expect(products(games.libraryItems)).toEqual(["A"]);
  expect(games.catalogLoading).toBe(false);
  await vi.waitFor(() => expect(games.passListCount("added")).toBe(2));
  expect(games.hasMoreGamePass).toBe(true);
  expect(games.essentialState).toMatchObject({ ids: [" a "], loaded: true, loading: false, failed: false });
  now.mockRestore();
});

it("goes back to the whole tier when Game Pass is turned off, and never saves a short list", async () => {
  games.query.passList = "leaving";
  games.query.sort = "name";
  games.saveQuery();
  const saved = JSON.parse(vi.mocked(localStorage.setItem).mock.lastCall![1]);
  expect(saved).toMatchObject({ sort: "name", sources: { gamePassUltimate: true } });
  expect(saved).not.toHaveProperty("passList");
  games.loaded = true;
  vi.mocked(api.gamePassNews).mockResolvedValue({ added: {}, leaving: {} });
  games.toggleSource("gamePassPremium");
  expect(games.query.passList).toBe("leaving");
  games.toggleSource("gamePassPremium");
  expect(games.query.sources.played).toBe(true);
  expect(games.query.passList).toBe("all");
});
