import { afterEach, expect, it, vi } from "vitest";
import { api, demoMode } from "./api";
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

it("reports progress, cancels cleanly and saves only the finished retry", async () => {
  const capture = (await api.capturePage("clip", null)).items[0]!;
  vi.useFakeTimers();
  const report = vi.fn();
  const canceled = expect(api.downloadCapture(capture, report)).rejects.toMatchObject({ kind: "canceled" });
  await vi.advanceTimersByTimeAsync(500);
  expect(report).toHaveBeenCalled();
  const cancel = api.cancelCapture(capture.id);
  await vi.advanceTimersByTimeAsync(500);
  await Promise.all([cancel, canceled]);
  const before = api.archive();
  await vi.advanceTimersByTimeAsync(500);
  expect((await before).files[capture.id]).toBeUndefined();
  const retry = api.downloadCapture(capture, report);
  await vi.advanceTimersByTimeAsync(2500);
  const after = api.archive();
  await vi.advanceTimersByTimeAsync(500);
  expect((await after).files[capture.id]).toBe((await retry).path);
});
