import { describe, expect, it } from "vitest";
import type { Game, InstalledApp, InstallEvent } from "./api";
import {
  currentTransfer,
  installDrive,
  projectedStorage,
  storageBaseline,
  remainingTime,
  sampleDownload,
} from "./downloads";
import { defaultBindings } from "./keymap";
import {
  activeInstalls,
  cancelInstallPrompt,
  consoleInstallState,
  findPendingInstall,
  forgetPendingInstall,
  installKey,
  installButtonText,
  installedArt,
  installedLastPlayed,
  recentInstalledApps,
  installPrompt,
  installStatusText,
  manageBlocked,
  mapInput,
  pollOperation,
  PENDING_INSTALL_TIMEOUT,
  remoteHints,
  streamBlocked,
  uninstallPrompt,
} from "./remote";

const game = (partial: Partial<Game> & Pick<Game, "titleId" | "name">): Game => ({
  isGame: true,
  cover: null,
  square: null,
  hero: null,
  logo: null,
  platforms: [],
  isGamePass: null,
  lastPlayed: null,
  achievements: { current: 0, total: 0, currentGamerscore: 0, totalGamerscore: 0 },
  hasAchievements: false,
  progress: 0,
  completion: "none",
  ...partial,
});

describe("installedArt", () => {
  const library = [
    game({
      titleId: "10",
      name: "Halo",
      square: "https://example.invalid/sq.png",
      cover: "https://example.invalid/c.png",
    }),
    game({ titleId: "20", name: "Forza", cover: "https://example.invalid/forza.png" }),
  ];

  it("prefers square art matched by title id or name", () => {
    const byId: InstalledApp = {
      productId: "9A",
      titleId: "10",
      name: "Other",
      isGame: true,
      sizeBytes: null,
      lastActive: null,
      instanceId: null,
    };
    expect(installedArt(byId, library)).toBe("https://example.invalid/sq.png");
    const byName: InstalledApp = {
      productId: "9B",
      titleId: null,
      name: "Forza",
      isGame: true,
      sizeBytes: null,
      lastActive: null,
      instanceId: null,
    };
    expect(installedArt(byName, library)).toBe("https://example.invalid/forza.png");
  });

  it("returns null when the title isn't in the library", () => {
    const unknown: InstalledApp = {
      productId: "9C",
      titleId: "99",
      name: "YouTube",
      isGame: false,
      sizeBytes: null,
      lastActive: null,
      instanceId: null,
    };
    expect(installedArt(unknown, library)).toBeNull();
  });

  it("uses titlehub lastPlayed and ignores stale xccs lastActive", () => {
    const withDates = [
      game({ titleId: "10", name: "Halo", lastPlayed: "2026-12-10T00:00:00Z" }),
      game({ titleId: "20", name: "Forza", lastPlayed: null }),
    ];
    const halo: InstalledApp = {
      productId: "9A",
      titleId: "10",
      name: "Halo",
      isGame: true,
      sizeBytes: null,
      lastActive: "2019-01-01T00:00:00Z",
      instanceId: null,
    };
    const forza: InstalledApp = {
      productId: "9B",
      titleId: "20",
      name: "Forza",
      isGame: true,
      sizeBytes: null,
      lastActive: "2019-01-01T00:00:00Z",
      instanceId: null,
    };
    expect(installedLastPlayed(halo, withDates, Date.UTC(2026, 11, 25))).toBe("2026-12-10T00:00:00Z");
    expect(installedLastPlayed(forza, withDates)).toBeNull();
  });
});

describe("mapInput", () => {
  it("maps physical key codes to console buttons and ignores key repeat", () => {
    expect(mapInput({ source: "key", code: "ArrowLeft", key: "ArrowLeft" })).toEqual({
      action: "key.Left",
    });
    expect(mapInput({ source: "key", code: "KeyW", key: "w" })).toEqual({ action: "key.Up" });
    expect(mapInput({ source: "key", code: "Space", key: " " })).toEqual({ action: "key.A" });
    expect(mapInput({ source: "key", code: "KeyB", key: "b" })).toEqual({ action: "key.B" });
    expect(mapInput({ source: "key", code: "KeyX", key: "x" })).toEqual({ action: "key.X" });
    expect(mapInput({ source: "key", code: "KeyN", key: "n" })).toEqual({ action: "key.Nexus" });
    expect(mapInput({ source: "key", code: "Space", key: " ", repeat: true })).toEqual({ ignore: true });
    // Streaming-only bindings do not send remote InjectKey commands.
    expect(mapInput({ source: "key", code: "ShiftLeft", key: "Shift" })).toBeNull();
    expect(mapInput({ source: "key", code: "BracketLeft", key: "[" })).toBeNull();
    // Respects custom bindings.
    const custom = { ...defaultBindings(), a: "KeyQ" };
    expect(mapInput({ source: "key", code: "KeyQ", key: "q" }, custom)).toEqual({ action: "key.A" });
    expect(mapInput({ source: "key", code: "Space", key: " " }, custom)).toBeNull();
  });

  it("always lets Escape and LB stop passthrough", () => {
    expect(mapInput({ source: "key", code: "Escape", key: "Escape" })).toEqual({ exit: true });
    expect(mapInput({ source: "pad", action: { press: "lb" } })).toEqual({ exit: true });
  });

  it("maps controller buttons and leaves unknown keys alone", () => {
    expect(mapInput({ source: "pad", action: { move: "up" } })).toEqual({ action: "key.Up" });
    expect(mapInput({ source: "pad", action: { press: "guide" } })).toEqual({ action: "key.Nexus" });
    expect(mapInput({ source: "pad", action: { press: "start" } })).toEqual({ action: "key.Menu" });
    expect(mapInput({ source: "key", code: "F5", key: "F5" })).toBeNull();
  });
});

describe("remoteHints", () => {
  it("builds hints from live bindings", () => {
    const custom = { ...defaultBindings(), a: "KeyE", nexus: null };
    const hints = remoteHints(custom);
    expect(hints).toContainEqual(["E", "A"]);
    expect(hints.some(([, label]) => label === "Xbox button")).toBe(false);
    expect(hints[hints.length - 1]).toEqual(["Esc / LB", "Stop"]);
  });
});

describe("manageBlocked and streamBlocked", () => {
  it("allows on and standby, blocks off and disabled remote features", () => {
    expect(manageBlocked({ powerState: "On", remoteManagementEnabled: true })).toBeNull();
    expect(manageBlocked({ powerState: "ConnectedStandby", remoteManagementEnabled: true })).toBeNull();
    expect(manageBlocked({ powerState: "Off", remoteManagementEnabled: true })).toMatch(/Sleep/);
    expect(manageBlocked({ powerState: "On", remoteManagementEnabled: false })).toMatch(/remote features/);

    expect(streamBlocked({ powerState: "On", remoteManagementEnabled: true })).toBeNull();
    expect(streamBlocked({ powerState: "ConnectedStandby", remoteManagementEnabled: true })).toBeNull();
    expect(streamBlocked({ powerState: "Off", remoteManagementEnabled: true })).toMatch(/Sleep/);
    expect(streamBlocked({ powerState: null, remoteManagementEnabled: true })).toMatch(/standby/);
    expect(streamBlocked({ powerState: "On", remoteManagementEnabled: false })).toMatch(/remote features/);
  });
});

describe("prompts", () => {
  it("names the game, console and size", () => {
    const prompt = uninstallPrompt({ name: "Halo", sizeBytes: 42.5e9 }, "Living room");
    expect(prompt.title).toBe("Uninstall Halo from Living room?");
    expect(prompt.body).toContain("39.6 GB");
    expect(prompt.danger).toBe(true);
    expect(uninstallPrompt({ name: "Halo", sizeBytes: null }, "X").body).not.toContain("frees");
    expect(installPrompt("Halo", "Living room").title).toBe("Install Halo on Living room?");
  });
});

describe("pollOperation", () => {
  const sleep = () => Promise.resolve();

  it("returns the first settled status", async () => {
    const states = ["pending", "pending", "succeeded"] as const;
    let i = 0;
    const result = await pollOperation(async () => ({ state: states[i++]!, message: null }), { sleep });
    expect(result.state).toBe("succeeded");
    expect(i).toBe(3);
  });

  it("gives up as pending and stops when asked", async () => {
    let calls = 0;
    const check = async () => {
      calls++;
      return { state: "pending" as const, message: null };
    };
    expect((await pollOperation(check, { tries: 3, sleep })).state).toBe("pending");
    expect(calls).toBe(3);
    calls = 0;
    expect((await pollOperation(check, { stopped: () => true, sleep })).state).toBe("pending");
    expect(calls).toBe(0);
  });
});

const installEvent = (partial: Partial<InstallEvent> & Pick<InstallEvent, "name">): InstallEvent => ({
  eventType: "InstallStarted",
  eventTime: "2026-12-13T04:00:00Z",
  productId: "9N1",
  instanceId: "{S}#{U}",
  titleId: "1",
  totalBytes: 50e9,
  streamedBytes: 25e9,
  readyToPlayBytes: null,
  transferState: "Downloading",
  progress: 0.5,
  ...partial,
});

describe("download estimates", () => {
  it("requires progress on the same transfer and hides stalled estimates", () => {
    const event = installEvent({ name: "Halo", totalBytes: 1200, streamedBytes: 100 });
    const first = sampleDownload(event, undefined, 0);
    expect(remainingTime(first)).toBeNull();
    const next = { ...event, streamedBytes: 200 };
    const sample = sampleDownload(next, first, 10_000);
    expect(remainingTime(sample)).toBe("About 2 min left");
    expect(remainingTime(sampleDownload(next, sample, 20_000))).toBeNull();
    expect(remainingTime(sampleDownload({ ...next, instanceId: "other" }, first, 10_000))).toBeNull();
    expect(sampleDownload({ ...next, transferState: "Paused" }, sample, 20_000)).toBeUndefined();
  });
});

describe("activeInstalls and installStatusText", () => {
  it("keeps latest active installs and hides completed or uninstalled entries", () => {
    const events: InstallEvent[] = [
      installEvent({ name: "Halo", productId: "9A", eventTime: "2026-12-13T03:00:00Z", progress: 0.2 }),
      installEvent({ name: "Halo", productId: "9A", eventTime: "2026-12-13T04:00:00Z", progress: 0.6 }),
      installEvent({
        name: "Forza",
        productId: "9B",
        eventTime: "2026-12-13T03:00:00Z",
        transferState: "Downloading",
      }),
      installEvent({
        name: "Forza",
        productId: "9B",
        eventTime: "2026-12-13T04:05:00Z",
        transferState: "Completed",
        progress: 1,
      }),
      installEvent({
        name: "Old",
        productId: "9C",
        eventType: "UninstallCompleted",
        transferState: null,
        progress: null,
      }),
    ];
    const active = activeInstalls(events);
    expect(active).toHaveLength(1);
    expect(active[0]?.name).toBe("Halo");
    expect(active[0]?.progress).toBe(0.6);
  });

  it("formats downloading, ready-to-start, and queued states cleanly", () => {
    expect(
      installStatusText(
        installEvent({
          name: "Halo",
          totalBytes: 50e9,
          streamedBytes: 25e9,
          progress: 0.5,
          transferState: "Downloading",
        }),
      ),
    ).toBe("Downloading · 50% · 23.3 GB / 46.6 GB");

    expect(
      installStatusText(
        installEvent({
          name: "Halo",
          totalBytes: 50e9,
          streamedBytes: 20e9,
          readyToPlayBytes: 15e9,
          progress: 0.4,
          transferState: "Downloading",
        }),
      ),
    ).toBe("Ready to start · 40% · 18.6 GB / 46.6 GB");

    expect(
      installStatusText(
        installEvent({
          name: "Starfield",
          totalBytes: null,
          streamedBytes: null,
          progress: null,
          transferState: "Queued",
        }),
      ),
    ).toBe("Queued");

    expect(
      installButtonText(
        installEvent({
          name: "Halo",
          progress: 0.42,
          transferState: "Running",
        }),
        "Xbox Series S",
      ),
    ).toBe("Downloading on Xbox Series S · 42%");

    expect(
      installButtonText(
        installEvent({
          name: "Starfield",
          progress: null,
          transferState: "Queued",
        }),
        "Xbox Series S",
      ),
    ).toBe("Queued on Xbox Series S");
  });

  it("finds active installs by product id or title id", () => {
    const events: InstallEvent[] = [
      installEvent({ name: "Halo", productId: "9NP1", titleId: "2043", progress: 0.25 }),
      installEvent({
        name: "Done",
        productId: "9DONE",
        titleId: "9999",
        eventType: "InstallCompleted",
        transferState: "Completed",
      }),
    ];
    expect(consoleInstallState("9np1", "0", [], events, undefined, 0)).toMatchObject({
      kind: "active",
      event: { name: "Halo" },
    });
    expect(consoleInstallState("other", "2043", [], events, undefined, 0)).toMatchObject({
      kind: "active",
      event: { name: "Halo" },
    });
    expect(consoleInstallState("9DONE", "9999", [], events, undefined, 0)).toEqual({ kind: "available" });
    expect(cancelInstallPrompt("Halo", "Xbox Series S")).toMatchObject({
      title: "Cancel Halo download?",
      action: "Cancel download",
      danger: true,
    });
  });
});

describe("consoleInstallState after sending an install", () => {
  const at = Date.parse("2026-12-13T04:00:00Z");
  const pending = {
    at,
    event: installEvent({ name: "Rematch", instanceId: null, transferState: "Queued", progress: null }),
  };
  const completed = installEvent({
    name: "Rematch",
    eventType: "InstallCompleted",
    transferState: "Completed",
    eventTime: new Date(at + 60_000).toISOString(),
  });

  it("keeps checking after the active event vanishes and the installed list is stale", () => {
    expect(consoleInstallState("9N1", "1", [], [], pending, at + 90_000)).toEqual({ kind: "pending" });
    expect(consoleInstallState("9N1", "1", null, [completed], pending, at + 120_000)).toEqual({
      kind: "pending",
    });
  });

  it("recognizes the installed game even if its Store product id differs or an active event lingers", () => {
    const installed: InstalledApp = {
      name: "Rematch",
      productId: "9EDITION",
      titleId: "1",
      instanceId: "{S}#{U}",
      isGame: true,
      sizeBytes: null,
      lastActive: null,
    };
    const stale = installEvent({ name: "Rematch", transferState: "Downloading" });
    expect(consoleInstallState("9N1", "1", [installed], [stale], pending, at + 180_000)).toEqual({
      kind: "installed",
      app: installed,
    });
  });

  it("clears the pending state only for a recent cancellation or failure", () => {
    const canceled = {
      ...completed,
      transferState: "Canceled",
      eventTime: new Date(at - 60_000).toISOString(),
    };
    expect(consoleInstallState("9N1", "1", [], [canceled], pending, at + 2_000)).toEqual({ kind: "pending" });
    const removing = { ...completed, eventType: "UninstallStarted", transferState: null };
    expect(consoleInstallState("9N1", "1", [], [removing], pending, at + 90_000)).toEqual({
      kind: "pending",
    });
    const failed = { ...completed, eventType: "InstallFailed", transferState: "Failed" };
    expect(consoleInstallState("9N1", "1", null, [failed], pending, at + 90_000)).toEqual({
      kind: "available",
    });
  });

  it("allows retry after the timeout when both lists confirm the game is absent", () => {
    expect(consoleInstallState("9N1", "1", [], null, pending, at + PENDING_INSTALL_TIMEOUT)).toEqual({
      kind: "pending",
    });
    expect(consoleInstallState("9N1", "1", [], [], pending, at + PENDING_INSTALL_TIMEOUT)).toEqual({
      kind: "available",
    });
  });
  it("does not establish absence when either Xbox lookup fails without a known submission", () => {
    expect(consoleInstallState("9N1", "1", null, [], undefined, at)).toBeNull();
    expect(consoleInstallState("9N1", "1", [], null, undefined, at)).toBeNull();
    expect(consoleInstallState("9N1", "1", [], [], undefined, at)).toEqual({ kind: "available" });
  });

  it("reserves the install while Xbox is still accepting the command", () => {
    expect(consoleInstallState("9N1", "1", [], [], { ...pending, sending: true }, at + 100)).toEqual({
      kind: "pending",
    });
  });

  it("finds another product ID on the same console and preserves a replacement submission", () => {
    const key = installKey("XboxA", "9n1");
    const submissions = new Map([[key, pending]]);
    const packageIdentity = { productId: "9EDITION", titleId: "1" };
    expect(findPendingInstall(submissions, "XboxB", packageIdentity)).toBeUndefined();
    const captured = findPendingInstall(submissions, "XboxA", packageIdentity);
    expect(captured).toEqual([key, pending]);

    const replacement = { ...pending, at: at + 30_000 };
    submissions.set(key, replacement);
    forgetPendingInstall(submissions, captured);
    expect(submissions.get(key)).toBe(replacement);

    forgetPendingInstall(submissions, findPendingInstall(submissions, "XboxA", packageIdentity));
    expect(submissions.size).toBe(0);
  });
});

describe("console storage", () => {
  const drive = { name: "Internal", isDefault: true, totalBytes: 364e9, freeBytes: 128.4e9 };
  const active = installEvent({ name: "Split Fiction", totalBytes: 91.1e9, streamedBytes: 1.6e9 });
  it("uses the full size even as the transfer advances and counts a reservation only once", () => {
    const idle = storageBaseline(undefined, drive, undefined);
    const start = storageBaseline(idle, drive, active);
    expect(projectedStorage(drive, start, active)).toEqual({
      after: 37.3e9,
      additional: 91.1e9,
      uncertain: false,
    });
    const later = { ...active, streamedBytes: 90e9 };
    const updated = { ...drive, freeBytes: 37.3e9 };
    expect(projectedStorage(updated, storageBaseline(start, updated, later), later)).toEqual({
      after: 37.3e9,
      additional: 0,
      uncertain: false,
    });
  });
  it("marks estimates first seen mid-transfer and discards stale idle readings", () => {
    const idle = storageBaseline(undefined, drive, undefined, 0);
    const start = storageBaseline(idle, drive, active, 600000);
    expect(projectedStorage(drive, start, active)?.uncertain).toBe(true);
    expect(projectedStorage(drive, start, { ...active, totalBytes: null })).toBeUndefined();
    expect(projectedStorage(drive, start, undefined)).toBeUndefined();
  });
  it("ignores waiting items and avoids projecting onto ambiguous drives", () => {
    const queued = installEvent({ name: "Later", transferState: "Queued" });
    expect(currentTransfer([queued, active])).toBe(active);
    expect(currentTransfer([queued])).toBeUndefined();
    const card = { ...drive, name: "Card", isDefault: false };
    expect(installDrive([card, drive])).toBe(drive);
    expect(installDrive([card, { ...drive, isDefault: false }])).toBeUndefined();
    expect(projectedStorage(card, storageBaseline(undefined, drive, active), active)).toBeUndefined();
  });
  it("caps the bar at the free space when the install would exceed capacity", () => {
    const small = { ...drive, freeBytes: 50e9 };
    expect(projectedStorage(small, storageBaseline(undefined, small, active), active)).toMatchObject({
      after: -41.1e9,
      additional: 50e9,
    });
  });
});

it("uses the same newest valid activity for ordering and labeling installed games", () => {
  const now = Date.UTC(2026, 11, 25);
  const animal = {
    name: "Party Animals",
    titleId: "10",
    isGame: true,
    productId: null,
    sizeBytes: null,
    instanceId: null,
    lastActive: "2026-12-24T23:59:00Z",
  };
  const other = { ...animal, name: "Other", titleId: "11", lastActive: "2026-12-01T00:00:00Z" };
  const history = [
    game({ ...animal, lastPlayed: "2026-12-10T00:00:00Z" }),
    game({ ...other, lastPlayed: "2026-12-22T00:00:00Z" }),
  ];
  expect(recentInstalledApps([other, animal], history, now).map((row) => row.played)).toEqual([
    animal.lastActive,
    history[1]!.lastPlayed,
  ]);
  for (const lastActive of ["invalid", "2099-01-01", "2019-01-01"])
    expect(installedLastPlayed({ ...animal, lastActive }, history, now)).toBe(history[0]!.lastPlayed);
});

describe("storage freed during an install", () => {
  const drive = { name: "Internal", isDefault: true, totalBytes: 364e9, freeBytes: 100e9 };
  const active = installEvent({ name: "Game", totalBytes: 60e9, streamedBytes: 1e9 });
  it("does not count space freed by an uninstall as reserved", () => {
    const idle = storageBaseline(undefined, drive, undefined, 0);
    const start = storageBaseline(idle, drive, active, 1);
    const reserved = { ...drive, freeBytes: 40e9 };
    const during = storageBaseline(start, reserved, active, 2);
    const freed = { ...drive, freeBytes: 60e9 };
    const after = storageBaseline(during, freed, active, 3);
    expect(projectedStorage(freed, after, active)).toMatchObject({ after: 60e9, additional: 0 });
  });
});
