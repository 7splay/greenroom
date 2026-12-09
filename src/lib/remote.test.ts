import { describe, expect, it } from "vitest";
import type { Game, InstalledApp } from "./api";
import {
  installedArt,
  installPrompt,
  manageBlocked,
  mapInput,
  pollOperation,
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
});

describe("mapInput", () => {
  it("maps keys to console buttons", () => {
    expect(mapInput({ source: "key", key: "ArrowLeft" })).toEqual({ action: "key.Left" });
    expect(mapInput({ source: "key", key: "Enter" })).toEqual({ action: "key.A" });
    expect(mapInput({ source: "key", key: "Backspace" })).toEqual({ action: "key.B" });
    expect(mapInput({ source: "key", key: "X" })).toEqual({ action: "key.X" });
    expect(mapInput({ source: "key", key: "=" })).toEqual({ action: "audio.volumeUp" });
  });

  it("always lets Escape and LB stop passthrough", () => {
    expect(mapInput({ source: "key", key: "Escape" })).toEqual({ exit: true });
    expect(mapInput({ source: "pad", action: { press: "lb" } })).toEqual({ exit: true });
  });

  it("maps controller buttons and leaves unknown keys alone", () => {
    expect(mapInput({ source: "pad", action: { move: "up" } })).toEqual({ action: "key.Up" });
    expect(mapInput({ source: "pad", action: { press: "guide" } })).toEqual({ action: "key.Nexus" });
    expect(mapInput({ source: "pad", action: { press: "start" } })).toEqual({ action: "key.Menu" });
    expect(mapInput({ source: "key", key: "F5" })).toBeNull();
  });
});

describe("manageBlocked", () => {
  it("allows on and standby, blocks off and disabled remote features", () => {
    expect(manageBlocked({ powerState: "On", remoteManagementEnabled: true })).toBeNull();
    expect(manageBlocked({ powerState: "ConnectedStandby", remoteManagementEnabled: true })).toBeNull();
    expect(manageBlocked({ powerState: "Off", remoteManagementEnabled: true })).toMatch(/Sleep/);
    expect(manageBlocked({ powerState: "On", remoteManagementEnabled: false })).toMatch(/remote features/);
  });
});

describe("prompts", () => {
  it("names the game, console and size", () => {
    const prompt = uninstallPrompt({ name: "Halo", sizeBytes: 42.5e9 }, "Living room");
    expect(prompt.title).toBe("Uninstall Halo from Living room?");
    expect(prompt.body).toContain("42.5 GB");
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
