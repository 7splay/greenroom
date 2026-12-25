import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatDuration,
  formatPlaytime,
  formatStoreMsrp,
  formatStorePrice,
  powerLabel,
  relativeTime,
  safeUrl,
} from "./format";

describe("formatStorePrice", () => {
  it("formats currency and free titles", () => {
    expect(formatStorePrice(null)).toBeNull();
    expect(formatStorePrice({ currencyCode: "USD", listPrice: 14.99 })).toBe("$14.99");
    expect(formatStorePrice({ currencyCode: "EUR", listPrice: 23.09, msrp: 69.99 })).toBe("€23.09");
    expect(formatStorePrice({ currencyCode: "USD", listPrice: 0, msrp: 0 })).toBe("Free");
    expect(formatStoreMsrp({ currencyCode: "EUR", listPrice: 23.09, msrp: 69.99 })).toBe("€69.99");
    expect(formatStoreMsrp({ currencyCode: "USD", listPrice: 14.99, msrp: 14.99 })).toBeNull();
  });
});

describe("formatPlaytime", () => {
  it("formats minutes and hours", () => {
    expect(formatPlaytime(null)).toBeNull();
    expect(formatPlaytime(45)).toBe("45 min");
    expect(formatPlaytime(90)).toBe("1.5 h");
    expect(formatPlaytime(7429)).toBe("124 h");
    expect(formatPlaytime(60 * 1500)).toBe("1,500 h");
  });
});

describe("formatDuration", () => {
  it("formats m:ss", () => {
    expect(formatDuration(75)).toBe("1:15");
    expect(formatDuration(0)).toBeNull();
  });
});

describe("relativeTime", () => {
  const now = new Date("2026-12-09T12:00:00Z");
  it("uses the largest unit", () => {
    expect(relativeTime("2026-12-04T12:00:00Z", now)).toBe("5 days ago");
    expect(relativeTime("2026-12-09T11:59:50Z", now)).toBe("just now");
    expect(relativeTime("2025-12-01T00:00:00Z", now)).toBe("last year");
    expect(relativeTime(null, now)).toBe("");
  });
});

describe("safeUrl", () => {
  it("drops the query", () => {
    expect(safeUrl("https://a.invalid/x.mp4?sig=secret")).toBe("https://a.invalid/x.mp4?…");
    expect(safeUrl("nope")).toBe("-");
  });
});

describe("console labels", () => {
  it("formats bytes and power states", () => {
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1.0 KB");
    expect(formatBytes(391_000_000_000)).toBe("364 GB");
    expect(formatBytes(13_800_000_000)).toBe("12.9 GB");
    expect(formatBytes(1024 ** 4)).toBe("1.0 TB");
    expect(formatBytes(512_000_000)).toBe("488 MB");
    expect(formatBytes(null)).toBeNull();
    expect(powerLabel("ConnectedStandby")).toBe("Standby");
    expect(powerLabel("SystemUpdate")).toBe("System Update");
    expect(powerLabel(null)).toBe("Unknown");
  });
});
