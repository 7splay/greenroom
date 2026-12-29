import { beforeEach, expect, it, vi } from "vitest";
import { api, type Capture, type CaptureChunk } from "./api";
import { DELETE_BATCH } from "./capture-list";
import { captures } from "./captures.svelte";
import { app } from "./state.svelte";

vi.mock("./api", () => ({
  api: { capturePage: vi.fn(), deleteCaptures: vi.fn() },
  errorText: String,
}));
vi.mock("./state.svelte", () => ({
  app: { onSignOut: vi.fn(), fail: vi.fn(), notify: vi.fn() },
}));

const page = vi.mocked(api.capturePage);
const cursor = { skip: 1, continuation: "next" };
const clip = (day: number) =>
  ({
    id: String(day),
    kind: "clip",
    date: `2026-12-0${day}`,
  }) as Capture;
const empty = { items: [], next: null };
const signOut = vi.mocked(app.onSignOut).mock.calls[0]![0];
beforeEach(() => {
  signOut();
  page.mockReset();
  vi.clearAllMocks();
});

it("keeps older pages and a cached screenshot when only clips refresh", async () => {
  const shot = { ...clip(1), kind: "screenshot" as const };
  page
    .mockResolvedValueOnce({ items: [clip(3)], next: cursor })
    .mockResolvedValueOnce({ items: [shot], next: null });
  await captures.refresh();
  page.mockResolvedValueOnce({ items: [clip(2)], next: null });
  await captures.loadMore();
  page
    .mockResolvedValueOnce({ items: [clip(4), clip(3)], next: cursor })
    .mockRejectedValueOnce(new Error("offline"));
  await captures.refresh(true);
  expect(captures.items.map((c) => c.id)).toEqual(["4", "3", "2", "1"]);
  expect(captures.hasMore).toBe(false);
  expect(app.fail).not.toHaveBeenCalled();
});

it("doesn't lose a capture that Xbox leaves out for a moment", async () => {
  vi.useFakeTimers();
  const shown = async (days: number[], seconds: number, background = true) => {
    vi.advanceTimersByTime(seconds * 1000);
    page.mockResolvedValueOnce({ items: days.map(clip), next: null }).mockResolvedValueOnce(empty);
    await captures.refresh(background);
    return captures.items.map((c) => c.id).join("");
  };
  expect(await shown([3, 2, 1], 0)).toBe("321");
  expect(await shown([3, 1], 30)).toBe("321");
  expect(await shown([3, 1], 7)).toBe("321");
  // It was there again meanwhile, so the wait starts over.
  expect(await shown([3, 2, 1], 7)).toBe("321");
  expect(await shown([4, 3, 1], 7)).toBe("4321");
  expect(await shown([4, 3, 1], 30)).toBe("431");
  // Someone who asks for a refresh wants to know what is there right now.
  expect(await shown([4, 3], 30, false)).toBe("43");
  vi.useRealTimers();
});

it("doesn't skip older captures because of one that Xbox left out", async () => {
  page.mockResolvedValueOnce({ items: [4, 3, 2].map(clip), next: cursor }).mockResolvedValueOnce(empty);
  await captures.refresh();
  page.mockResolvedValueOnce({ items: [clip(1)], next: cursor });
  await captures.loadMore();
  page.mockResolvedValueOnce({ items: [4, 2].map(clip), next: cursor }).mockResolvedValueOnce(empty);
  await captures.refresh(true);
  expect(captures.items.map((c) => c.id)).toEqual(["4", "3", "2", "1"]);
  // Xbox has three of them now, and the fourth can't be missed: duplicates are dropped.
  expect(captures.feeds.clip.cursor?.skip).toBe(3);
});

it("refreshes once after paging even if multiple tabs request it", async () => {
  page.mockResolvedValueOnce({ items: [clip(2)], next: cursor }).mockResolvedValueOnce(empty);
  await captures.refresh();
  page
    .mockResolvedValueOnce({ items: [clip(1)], next: null })
    .mockResolvedValueOnce({ items: [clip(3), clip(2)], next: cursor })
    .mockResolvedValueOnce(empty);
  const paging = captures.loadMore();
  await Promise.all([captures.refresh(), captures.refresh(), paging]);
  expect(page).toHaveBeenCalledTimes(5);
  expect(captures.items.map((c) => c.id)).toEqual(["3", "2", "1"]);
});

it("doesn't restore a deleted clip from an older response", async () => {
  const old = clip(1);
  let resolve!: (page: CaptureChunk) => void;
  const delayed = new Promise<CaptureChunk>((done) => {
    resolve = done;
  });
  page.mockReturnValueOnce(delayed).mockResolvedValueOnce(empty);
  const pending = captures.refresh();
  vi.mocked(api.deleteCaptures).mockResolvedValueOnce({ deleted: [old.id], failed: [] });
  await captures.remove([old]);
  resolve({ items: [old], next: null });
  await pending;
  expect(captures.items).toEqual([]);
});

it("leaves the next account alone when someone signs out during a deletion", async () => {
  const many = Array.from({ length: DELETE_BATCH + 1 }, (_, i) => ({ ...clip(1), id: String(i) }));
  const remove = vi.mocked(api.deleteCaptures);
  remove.mockImplementationOnce(async () => {
    signOut();
    return { deleted: [], failed: [] };
  });
  await captures.remove(many);
  expect(remove).toHaveBeenCalledTimes(1);
  remove.mockImplementationOnce(async () => {
    signOut();
    throw { kind: "signInRequired", message: "Sign in again." };
  });
  await captures.remove([clip(1)]);
  expect(app.fail).not.toHaveBeenCalled();
});

it("ignores an old session's response after sign-out", async () => {
  page.mockResolvedValueOnce({ items: [clip(1)], next: null }).mockResolvedValueOnce(empty);
  const pending = captures.refresh();
  signOut();
  await pending;
  expect(captures.loaded).toBe(false);
  expect(captures.items).toEqual([]);
});

it("reconciles a retained skip cursor after a refresh", async () => {
  page
    .mockResolvedValueOnce({ items: [clip(3), clip(2)], next: { skip: 2, continuation: null } })
    .mockResolvedValueOnce(empty);
  await captures.refresh();
  page.mockResolvedValueOnce({ items: [clip(1)], next: { skip: 3, continuation: null } });
  await captures.loadMore();
  expect(captures.items.map((c) => c.id)).toEqual(["3", "2", "1"]);
  page
    .mockResolvedValueOnce({ items: [clip(4), clip(3)], next: { skip: 2, continuation: null } })
    .mockResolvedValueOnce(empty);
  await captures.refresh(true);
  expect(captures.items.map((c) => c.id)).toEqual(["4", "3", "2", "1"]);
  page.mockResolvedValueOnce({ items: [], next: null });
  await captures.loadMore();
  const calls = page.mock.calls.filter(([kind]) => kind === "clip");
  expect(calls.at(-1)?.[1]).toMatchObject({ skip: 4 });
});
