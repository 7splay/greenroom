import { beforeEach, expect, it, vi } from "vitest";
import { archive, DEFAULT_PREFERENCES } from "./archive.svelte";
import { api, type BackupStatus, type Capture, type DownloadEvent, type DownloadJob } from "./api";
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
  send({ type: "snapshot", jobs: [job("old", "saved")], files: { old: "old.mp4" }, status });
});

it("shows downloads that ran before the window opened and follows them", () => {
  expect(archive.ready).toBe(true);
  expect(archive.files.get("old")).toBe("old.mp4");
  send({ type: "jobs", jobs: [job("new", "running")] });
  send({ type: "progress", id: "new", bytes: 5, total: 10, rate: 2 });
  expect(archive.jobs.get("new")).toMatchObject({ status: "running", bytes: 5, total: 10, rate: 2 });
  send({ type: "jobs", jobs: [job("new", "canceled")] });
  send({ type: "progress", id: "new", bytes: 9, total: 10, rate: 2 });
  expect(archive.jobs.get("new")?.bytes).toBe(0);
  send({ type: "status", status: { ...status, offline: true } });
  expect(archive.status.offline).toBe(true);
  // The file was deleted in Finder.
  send({ type: "files", files: { old: null } });
  send({ type: "removed", ids: ["old"] });
  expect(archive.files.size).toBe(0);
  expect(statuses()).toEqual([["new", "canceled"]]);
});

it("resolves with the file once a download ends, however many wait for it", async () => {
  // The first update arrives while the command is still running.
  vi.mocked(api.saveCaptures).mockImplementation(async () => {
    send({ type: "jobs", jobs: [job("a", "queued")] });
  });
  const waiting = [archive.save(clip("a")), archive.save(clip("a"))];
  send({ type: "jobs", jobs: [job("a", "running")] });
  send({ type: "files", files: { a: "a.mp4" } });
  send({ type: "jobs", jobs: [job("a", "saved")] });
  expect(await Promise.all(waiting)).toEqual(["a.mp4", "a.mp4"]);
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
