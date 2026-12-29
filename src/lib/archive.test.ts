import { beforeEach, expect, it, vi } from "vitest";
import { archive, DEFAULT_PREFERENCES } from "./archive.svelte";
import {
  api,
  type BackupStatus,
  type Capture,
  type DownloadEvent,
  type DownloadJob,
  type SavedCapture,
} from "./api";
import { app } from "./state.svelte";

vi.mock("./api", () => ({
  api: {
    watchDownloads: vi.fn(),
    saveCaptures: vi.fn(),
    saveMatching: vi.fn(),
    configureBackup: vi.fn(),
    log: vi.fn(),
  },
  errorText: String,
}));
vi.mock("./state.svelte", () => ({ app: { onSignOut: vi.fn(), notify: vi.fn(), fail: vi.fn() } }));

const clip = (id: string) => ({ id, kind: "clip" }) as Capture;
const file = (id: string, date: string | null = null): SavedCapture => ({
  path: id + ".mp4",
  item: { ...clip(id), date },
});
const job = (id: string, status: DownloadJob["status"]): DownloadJob => ({
  item: clip(id),
  automatic: false,
  status,
  bytes: 0,
  total: null,
  rate: 0,
  error: null,
});
const status: BackupStatus = {
  ready: true,
  manualOnly: false,
  preferences: DEFAULT_PREFERENCES,
  checking: false,
  collecting: false,
  offline: false,
  lastCheck: null,
  problem: null,
};
const signOut = vi.mocked(app.onSignOut).mock.calls[0]![0];
/** What the Rust side sends to the newest connection. */
const send = (event: DownloadEvent) => vi.mocked(api.watchDownloads).mock.lastCall![0](event);
const statuses = () => [...archive.jobs].map(([id, { status }]) => [id, status]);

beforeEach(async () => {
  signOut();
  vi.resetAllMocks();
  await archive.init();
  send({ type: "snapshot", jobs: [job("broken", "failed")], files: { old: file("old") }, status });
});

it("shows downloads that ran before the window opened and follows them", () => {
  expect(archive.ready).toBe(true);
  expect(archive.files.get("old")?.path).toBe("old.mp4");
  send({ type: "jobs", jobs: [job("new", "running")] });
  send({ type: "progress", id: "new", bytes: 5, total: 10, rate: 2 });
  expect(archive.jobs.get("new")).toMatchObject({ status: "running", bytes: 5, total: 10, rate: 2 });
  send({ type: "status", status: { ...status, offline: true } });
  expect(archive.status.offline).toBe(true);
  // The file was deleted in Finder.
  send({ type: "files", files: { old: null } });
  expect(archive.files.size).toBe(0);
});

it("lists downloads only until they are saved or canceled", () => {
  send({ type: "jobs", jobs: [job("a", "queued"), job("b", "running"), job("c", "running")] });
  send({ type: "jobs", jobs: [job("b", "saved"), job("c", "canceled")] });
  expect(statuses()).toEqual([
    ["broken", "failed"],
    ["a", "queued"],
  ]);
  // Too late to bring it back.
  send({ type: "progress", id: "c", bytes: 9, total: 10, rate: 2 });
  send({ type: "removed", ids: ["broken"] });
  send({ type: "jobs", jobs: [job("a", "saved")] });
  expect(archive.jobs.size).toBe(0);
});

it("lists saved captures, newest first, for as long as their files are there", () => {
  const saved = () => archive.saved.map((item) => item.id);
  send({ type: "files", files: { older: file("older", "2026-01-01"), newer: file("newer", "2026-03-01") } });
  expect(saved()).toEqual(["newer", "older", "old"]);
  // Xbox told more about one of them, and the other one was deleted.
  const update = file("older", "2026-05-01");
  send({ type: "files", files: { older: update, newer: null } });
  expect(saved()).toEqual(["older", "old"]);
  expect(archive.saved[0]).toEqual(update.item);
});

it("resolves with the file once a download ends, however many wait for it", async () => {
  // The first update arrives while the command is still running.
  vi.mocked(api.saveCaptures).mockImplementation(async () => {
    send({ type: "jobs", jobs: [job("a", "queued")] });
  });
  const waiting = [archive.save(clip("a")), archive.save(clip("a"))];
  send({ type: "jobs", jobs: [job("a", "running")] });
  send({ type: "files", files: { a: file("a") } });
  send({ type: "jobs", jobs: [job("a", "saved")] });
  expect(await Promise.all(waiting)).toEqual(["a.mp4", "a.mp4"]);
});

it("finds out from a new connection how a download ended", async () => {
  const waiting = ["a", "b", "broken"].map((id) => archive.save(clip(id)));
  send({ type: "snapshot", jobs: [job("broken", "failed")], files: { a: file("a") }, status });
  expect(await Promise.all(waiting)).toEqual(["a.mp4", null, null]);
});

it("resolves with nothing when a download fails, is canceled, disappears or never starts", async () => {
  const failed = archive.save(clip("a"));
  send({ type: "jobs", jobs: [job("a", "failed")] });
  const canceled = archive.save(clip("b"));
  send({ type: "jobs", jobs: [job("b", "canceled")] });
  const removed = archive.save(clip("c"));
  send({ type: "removed", ids: ["c"] });
  vi.mocked(api.saveCaptures).mockRejectedValueOnce(new Error("Not ready."));
  const refused = archive.save(clip("d"));
  expect(await Promise.all([failed, canceled, removed, refused])).toEqual([null, null, null, null]);
  expect(app.fail).toHaveBeenCalledTimes(1);
});

it("forgets everything on sign-out and ignores late updates", async () => {
  const pending = archive.save(clip("a"));
  const late = vi.mocked(api.watchDownloads).mock.lastCall![0];
  signOut();
  late({ type: "jobs", jobs: [job("a", "saved")] });
  late({ type: "notice", kind: "saved", text: "Saved 1 capture." });
  expect(await pending).toBeNull();
  expect([archive.ready, archive.jobs.size, archive.files.size]).toEqual([false, 0, 0]);
  expect(app.notify).not.toHaveBeenCalled();
});

it("shows notices the way the rest of the app does", () => {
  send({ type: "notice", kind: "saved", text: "Saved 2 captures." });
  expect(app.notify).toHaveBeenCalledWith("Saved 2 captures.");
  send({ type: "notice", kind: "failed", text: "Couldn't save 1 capture." });
  expect(app.fail).toHaveBeenCalledWith("Couldn't save 1 capture.");
  send({ type: "notice", kind: "signInRequired", text: "Sign in again." });
  expect(app.fail).toHaveBeenLastCalledWith({ kind: "signInRequired", message: "Sign in again." });
});

it("builds each settings change on the last one", async () => {
  await archive.configure({ since: 1 });
  await archive.configure({ restoreDeleted: true });
  const saved = { ...DEFAULT_PREFERENCES, since: 1, restoreDeleted: true };
  expect(api.configureBackup).toHaveBeenLastCalledWith(saved);
  vi.mocked(api.configureBackup).mockRejectedValueOnce(new Error("Disk full."));
  await archive.configure({ since: null });
  expect(archive.prefs).toEqual(saved);
  expect(app.fail).toHaveBeenCalled();
  send({ type: "status", status: { ...status, manualOnly: true } });
  await archive.configure({ since: 2 });
  expect(api.configureBackup).toHaveBeenCalledTimes(3);
});

it("says when a selection was saved already", async () => {
  vi.mocked(api.saveMatching).mockResolvedValueOnce(3).mockResolvedValueOnce(0);
  const scope = { kind: "clip" as const, game: "Halo" };
  await archive.saveMatching(scope, new Set(["skip"]));
  expect(api.saveMatching).toHaveBeenCalledWith({ ...scope, excluded: ["skip"] });
  expect(app.notify).not.toHaveBeenCalled();
  await archive.saveMatching(scope, []);
  expect(app.notify).toHaveBeenCalledTimes(1);
});
