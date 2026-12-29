import { expect, it, vi } from "vitest";
import type { Capture, DownloadEvent } from "./api";
import { DemoDownloads } from "./demo-downloads";

it("knows what was saved earlier, without what only Xbox can tell", () => {
  const events: DownloadEvent[] = [];
  const old = { id: "old", kind: "screenshot", titleName: "Halo", views: 3, likes: 1 } as Capture;
  new DemoDownloads([old]).watch((event) => events.push(event));
  const item = { ...old, views: null, likes: null };
  expect(events[0]).toMatchObject({ files: { old: { path: "old.png", item } } });
});

it("starts over after canceling and ends when the user signs out", () => {
  vi.useFakeTimers();
  const downloads = new DemoDownloads();
  let events: DownloadEvent[] = [];
  downloads.watch((event) => events.push(event));
  const status = () => events.flatMap((e) => (e.type === "jobs" ? e.jobs : [])).at(-1)?.status;
  const clip = { id: "a", kind: "clip" } as Capture;
  downloads.save([clip]);
  // Almost done.
  vi.advanceTimersByTime(1900);
  downloads.cancel("a");
  downloads.save([clip]);
  vi.advanceTimersByTime(1900);
  expect(status()).toBe("running");
  downloads.check();
  downloads.stop();
  events = [];
  vi.advanceTimersByTime(5000);
  expect(events).toEqual([]);
  downloads.watch((event) => events.push(event));
  const nothing = { jobs: [], files: {}, status: { checking: false, lastCheck: null } };
  expect(events[0]).toMatchObject(nothing);
  vi.useRealTimers();
});
