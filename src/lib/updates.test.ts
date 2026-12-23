import { expect, it, vi } from "vitest";
import { relaunch } from "@tauri-apps/plugin-process";
import type { Update } from "@tauri-apps/plugin-updater";
import { app } from "./state.svelte";
import { updates } from "./updates.svelte";

vi.mock("./state.svelte", () => ({ app: { confirm: vi.fn() } }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn() }));

it("keeps a failed update available until a confirmed retry succeeds", async () => {
  const update = {
    version: "0.2.0",
    downloadAndInstall: vi.fn().mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce(undefined),
    close: vi.fn().mockResolvedValue(undefined),
  };
  updates.available = update as unknown as Update;
  vi.mocked(app.confirm).mockResolvedValueOnce(true).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await updates.install();
  expect(updates.available).toBe(update);
  expect(updates.busy).toBe(false);
  expect(update.close).not.toHaveBeenCalled();
  expect(relaunch).not.toHaveBeenCalled();

  await updates.install();
  expect(update.downloadAndInstall).toHaveBeenCalledTimes(1);
  expect(updates.available).toBe(update);

  await updates.install();
  expect(update.downloadAndInstall).toHaveBeenCalledTimes(2);
  expect(update.close).toHaveBeenCalledOnce();
  expect(relaunch).toHaveBeenCalledOnce();
  expect(updates.available).toBeNull();
});
