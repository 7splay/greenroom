import { beforeEach, expect, it, vi } from "vitest";
import { archive, eligible } from "./archive.svelte";
import { api, type Capture } from "./api";
import { app } from "./state.svelte";

vi.mock("./api", () => ({
  demoMode: false,
  api: { archive: vi.fn(), capturePage: vi.fn(), downloadCapture: vi.fn(), cancelCapture: vi.fn() },
  errorText: String,
  isCommandError: (e: { kind?: string }) => !!e.kind,
}));
vi.mock("./state.svelte", () => ({
  app: { onSignOut: vi.fn(), confirm: vi.fn(), notify: vi.fn(), fail: vi.fn() },
}));
vi.mock("./captures.svelte", () => ({ captures: {} }));
const clip = (id: string) => ({ id, kind: "clip", date: "2026-12-10" }) as Capture;
const reset = vi.mocked(app.onSignOut).mock.calls[0]![0];
beforeEach(async () => {
  reset();
  vi.resetAllMocks();
  vi.mocked(api.archive).mockResolvedValue({ files: { saved: "saved.mp4" }, preferences: null });
  vi.mocked(api.downloadCapture).mockImplementation(async (capture) => ({
    capture,
    path: capture.id + ".mp4",
  }));
  await archive.init();
});

it("only backs up new published uploads of the chosen type", () => {
  const c = { ...clip("a"), uploadedAt: "2026-12-15" };
  expect(eligible(c, archive.prefs)).toBe(false);
  const prefs = { ...archive.prefs, since: Date.parse("2026-12-12"), kind: "clip" as const };
  expect(eligible(c, prefs)).toBe(true);
  expect(eligible({ ...c, state: "PendingUpload" }, prefs)).toBe(false);
  expect(eligible({ ...c, kind: "screenshot" }, prefs)).toBe(false);
  expect(eligible(clip("old"), prefs)).toBe(false);
});
it("shares an active download, honors the concurrency cap and cancels queued jobs", async () => {
  archive.prefs.parallel = 1;
  const first = archive.enqueue(clip("1"));
  expect(archive.enqueue(clip("1"))).toBe(first);
  const second = archive.enqueue(clip("2"));
  archive.cancel(archive.jobs.get("2")!);
  expect(await Promise.all([first, second])).toEqual(["1.mp4", null]);
  expect(api.downloadCapture).toHaveBeenCalledTimes(1);
});
it("discovers all pages and skips previously saved captures", async () => {
  vi.mocked(api.capturePage)
    .mockResolvedValueOnce({ items: [clip("saved")], next: { skip: 1, continuation: null } })
    .mockResolvedValueOnce({ items: [clip("new")], next: null })
    .mockResolvedValueOnce({ items: [], next: null });
  await archive.scan({ kind: null, game: null, excluded: new Set() });
  expect(api.capturePage).toHaveBeenCalledTimes(3);
  expect(api.downloadCapture).toHaveBeenCalledTimes(1);
  expect(archive.files.get("new")).toBe("new.mp4");
});
it("retries a failed download without recording it as saved first", async () => {
  vi.mocked(api.downloadCapture).mockRejectedValueOnce(new Error("offline"));
  expect(await archive.enqueue(clip("1"))).toBeNull();
  expect(archive.files.has("1")).toBe(false);
  expect(await archive.enqueue(clip("1"))).toBe("1.mp4");
});
it("queues a newly refreshed capture immediately and only once", async () => {
  archive.prefs.since = 1;
  archive.observe([clip("saved"), clip("1")]);
  archive.observe([clip("1")]);
  await archive.jobs.get("1")?.result;
  expect(api.downloadCapture).toHaveBeenCalledTimes(1);
});

it("cancels a running transfer and frees the slot for the next job", async () => {
  archive.prefs.parallel = 1;
  vi.mocked(api.downloadCapture).mockImplementationOnce(
    () =>
      new Promise((_, reject) => {
        vi.mocked(api.cancelCapture).mockImplementationOnce(async () => reject({ kind: "canceled" }));
      }),
  );
  const first = archive.enqueue(clip("first"));
  const next = archive.enqueue(clip("next"));
  archive.cancel(archive.jobs.get("first")!);
  expect(await Promise.all([first, next])).toEqual([null, "next.mp4"]);
  expect(api.cancelCapture).toHaveBeenCalledWith("first", archive.jobs.get("first")!.transferId);
  expect(archive.jobs.get("first")?.status).toBe("canceled");
  expect(app.fail).not.toHaveBeenCalled();
});
it("ignores a completion after signing out", async () => {
  const result = archive.enqueue(clip("old"));
  vi.mocked(api.cancelCapture).mockResolvedValue(undefined);
  reset();
  expect(await result).toBeNull();
  expect(archive.files.size).toBe(0);
  expect(archive.jobs.size).toBe(0);
});

it("routes automatic saves to the backup folder and manual saves to downloads", async () => {
  archive.prefs.since = 1;
  archive.observe([clip("automatic")]);
  await archive.jobs.get("automatic")!.result;
  await archive.enqueue(clip("manual"));
  expect(
    vi.mocked(api.downloadCapture).mock.calls.map(([item, , automatic]) => [item.id, automatic]),
  ).toEqual([
    ["automatic", true],
    ["manual", false],
  ]);
});
it("selects clips on later pages while respecting game filters and deselections", async () => {
  const halo = (id: string) => ({ ...clip(id), titleName: "Halo" });
  vi.mocked(api.capturePage)
    .mockResolvedValueOnce({
      items: [halo("skip"), { ...clip("other"), titleName: "Forza" }],
      next: { skip: 2, continuation: null },
    })
    .mockResolvedValueOnce({ items: [halo("older")], next: null });
  await archive.scan({ kind: "clip", game: "Halo", excluded: new Set(["skip"]) });
  expect(vi.mocked(api.capturePage).mock.calls.map(([kind]) => kind)).toEqual(["clip", "clip"]);
  expect(vi.mocked(api.downloadCapture).mock.calls.map(([c]) => c.id)).toEqual(["older"]);
});

it("keeps scanning backup pages after a page of older uploads", async () => {
  archive.prefs.since = Date.parse("2026-12-12");
  const older = { ...clip("old"), uploadedAt: "2026-12-01" };
  const newer = { ...clip("later"), uploadedAt: "2026-12-20" };
  vi.mocked(api.capturePage)
    .mockResolvedValueOnce({ items: [older], next: { skip: 1, continuation: null } })
    .mockResolvedValueOnce({ items: [newer], next: null })
    .mockResolvedValueOnce({ items: [], next: null });
  await archive.scan();
  expect(vi.mocked(api.downloadCapture).mock.calls.map(([item]) => item.id)).toContain("later");
});

it("retries a failed automatic save on the next scan", async () => {
  archive.prefs.since = 1;
  vi.mocked(api.downloadCapture).mockRejectedValueOnce(new Error("offline"));
  archive.observe([clip("1")]);
  await archive.jobs.get("1")!.result;
  archive.observe([clip("1")]);
  expect(await archive.jobs.get("1")!.result).toBe("1.mp4");
});
it("allows manual downloads while the archive is unreadable", async () => {
  reset();
  vi.mocked(api.archive).mockRejectedValueOnce(new Error("unreadable"));
  await archive.init();
  expect(archive.manualOnly).toBe(true);
  expect(await archive.enqueue(clip("manual"))).toBe("manual.mp4");
  await archive.init();
  expect(archive.manualOnly).toBe(false);
});

it("requeues settings-canceled captures but keeps user cancellations", async () => {
  archive.prefs.since = 1;
  archive.prefs.parallel = 1;
  vi.mocked(api.capturePage).mockResolvedValue({ items: [], next: null });
  let release!: () => void;
  vi.mocked(api.downloadCapture).mockImplementationOnce(
    (capture) =>
      new Promise((resolve) => {
        release = () => resolve({ capture, path: "busy.mp4" });
      }),
  );
  const busy = archive.enqueue(clip("busy"));
  archive.observe([clip("manualCancel"), clip("settingsCancel")]);
  archive.cancel(archive.jobs.get("manualCancel")!);
  const old = archive.jobs.get("settingsCancel")!.result;
  await archive.configure({ kind: "screenshot" });
  expect(await old).toBeNull();
  await archive.configure({ kind: null });
  archive.observe([clip("manualCancel"), clip("settingsCancel")]);
  expect(archive.jobs.get("manualCancel")?.status).toBe("canceled");
  expect(archive.jobs.get("settingsCancel")?.status).toBe("queued");
  release();
  await busy;
  expect(await archive.jobs.get("settingsCancel")!.result).toBe("settingsCancel.mp4");
  reset();
});

it("allows a later scan after native cancellation of a running backup", async () => {
  archive.prefs.since = 1;
  vi.mocked(api.downloadCapture).mockRejectedValueOnce({ kind: "canceled" });
  expect(await archive.enqueue(clip("changed"), true)).toBeNull();
  archive.observe([clip("changed")]);
  expect(await archive.jobs.get("changed")?.result).toBe("changed.mp4");
});

it("continues after an entirely overlapping page with a new cursor", async () => {
  archive.prefs.since = 1;
  vi.mocked(api.capturePage)
    .mockResolvedValueOnce({ items: [clip("saved")], next: { skip: 1, continuation: "a" } })
    .mockResolvedValueOnce({ items: [clip("saved")], next: { skip: 2, continuation: "b" } })
    .mockResolvedValueOnce({ items: [clip("new")], next: null })
    .mockResolvedValueOnce({ items: [], next: null });
  await archive.scan();
  expect(archive.files.has("new")).toBe(true);
});
