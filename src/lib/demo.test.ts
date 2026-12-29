import { afterEach, expect, it, vi } from "vitest";
import { api, demoMode, type DownloadEvent } from "./api";
import { version } from "../../package.json";

afterEach(() => vi.useRealTimers());

it("boots without a desktop bridge and uses the package version and playable sample media", async () => {
  expect(demoMode).toBe(true);
  const [account, settings, clips, results] = await Promise.all([
    api.restore(),
    api.settings(),
    api.capturePage("clip", null),
    api.searchStore("Halo"),
  ]);
  expect(account?.gamertag).toBe("GreenroomDemo");
  expect(settings.version).toBe(version + "-demo");
  expect(clips.items[0]?.media).toContain(".webm");
  expect(results).toHaveLength(1);
});

it("simulates downloads that can be canceled, started again and found again", async () => {
  const [first, second, third] = (await api.capturePage("clip", null)).items;
  vi.useFakeTimers();
  const events: DownloadEvent[] = [];
  const run = async (command: Promise<unknown>, ms = 300) => {
    await Promise.all([command, vi.advanceTimersByTimeAsync(ms)]);
  };
  const last = (id: string) =>
    events
      .flatMap((e) => (e.type === "jobs" ? e.jobs : []))
      .filter((j) => j.item.id === id)
      .at(-1)?.status;
  const savedFiles = () => {
    const snapshot = events.at(-1);
    return snapshot?.type === "snapshot" ? Object.keys(snapshot.files) : [];
  };
  await run(api.watchDownloads((event) => events.push(event)));
  const before = savedFiles();
  await run(api.saveCaptures([first!, second!, third!]));
  expect([first!, second!, third!].map((c) => last(c.id))).toEqual(["running", "running", "queued"]);
  expect(events.some((e) => e.type === "progress" && e.id === first!.id && e.bytes > 0)).toBe(true);
  await run(api.cancelDownloads(first!.id));
  expect([last(first!.id), last(third!.id)]).toEqual(["canceled", "running"]);
  await run(api.saveCaptures([first!]), 5000);
  expect([first!, second!, third!].map((c) => last(c.id))).toEqual(["saved", "saved", "saved"]);
  expect(events.filter((e) => e.type === "notice")).toHaveLength(1);
  // A new window starts from what is there.
  await run(api.watchDownloads((event) => events.push(event)));
  expect(events.at(-1)).toMatchObject({ type: "snapshot", jobs: [] });
  expect(savedFiles().sort()).toEqual([...before, first!.id, second!.id, third!.id].sort());
});

it("selects older captures by game and skips saved and deselected ones", async () => {
  vi.useFakeTimers();
  const run = async <T>(command: Promise<T>) => {
    const [result] = await Promise.all([command, vi.advanceTimersByTimeAsync(60_000)]);
    return result;
  };
  const selection = { kind: "clip" as const, game: "Halo Infinite", excluded: [] as string[] };
  const count = await run(api.saveMatching(selection));
  expect(count).toBeGreaterThan(1);
  expect(await run(api.saveMatching(selection))).toBe(0);
  const every = await run(api.saveMatching({ kind: null, game: null, excluded: ["demo-3"] }));
  expect(await run(api.saveMatching({ kind: null, game: null, excluded: [] }))).toBe(1);
  expect(every).toBeGreaterThan(count);
});
