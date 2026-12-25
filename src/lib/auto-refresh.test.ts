import { afterEach, expect, it, vi } from "vitest";
import { autoRefresh } from "./auto-refresh";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("refreshes visible pages, coalesces resume events, and stops on unmount", () => {
  vi.useFakeTimers();
  const win = Object.assign(new EventTarget(), { setInterval, clearInterval });
  const doc = Object.assign(new EventTarget(), { hidden: false, querySelector: vi.fn() });
  const network = { onLine: true };
  vi.stubGlobal("window", win);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("navigator", network);
  const refresh = vi.fn();
  const stop = autoRefresh(30000, refresh);
  vi.advanceTimersByTime(30000);
  expect(refresh).toHaveBeenCalledTimes(1);
  doc.hidden = true;
  vi.advanceTimersByTime(30000);
  expect(refresh).toHaveBeenCalledTimes(1);
  doc.hidden = false;
  doc.dispatchEvent(new Event("visibilitychange"));
  win.dispatchEvent(new Event("focus"));
  expect(refresh).toHaveBeenCalledTimes(2);
  doc.querySelector.mockReturnValueOnce({});
  vi.advanceTimersByTime(30000);
  network.onLine = false;
  vi.advanceTimersByTime(30000);
  expect(refresh).toHaveBeenCalledTimes(2);
  network.onLine = true;
  win.dispatchEvent(new Event("online"));
  expect(refresh).toHaveBeenCalledTimes(3);
  stop();
  vi.advanceTimersByTime(60000);
  win.dispatchEvent(new Event("focus"));
  win.dispatchEvent(new Event("online"));
  expect(refresh).toHaveBeenCalledTimes(3);
});
