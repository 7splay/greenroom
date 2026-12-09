import { describe, expect, it } from "vitest";
import { errorText, mediaExpired, type Capture } from "./api";

const capture = (mediaExpiry: string | null): Capture => ({
  id: "gameclips:1",
  contentId: "1",
  kind: "clip",
  titleId: null,
  titleName: "Game",
  date: null,
  durationSeconds: null,
  width: null,
  height: null,
  thumbnail: null,
  media: "https://x.invalid/a.mp4",
  mediaExpiry,
  state: null,
  restricted: false,
  views: null,
  likes: null,
  device: null,
});

describe("mediaExpired", () => {
  const now = new Date("2026-12-09T12:00:00Z");
  it("treats links within a minute of expiry as expired", () => {
    expect(mediaExpired(capture(null), now)).toBe(false);
    expect(mediaExpired(capture("2026-12-09T12:00:30Z"), now)).toBe(true);
    expect(mediaExpired(capture("2026-12-09T13:00:00Z"), now)).toBe(false);
  });
});

describe("errorText", () => {
  it("reads command errors", () => {
    expect(errorText({ kind: "message", message: "Nope." })).toBe("Nope.");
    expect(errorText({ kind: "canceled" })).toBe("Canceled.");
    expect(errorText(new Error("x"))).toBe("x");
  });
});
