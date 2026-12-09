import { describe, expect, it } from "vitest";
import type { Capture } from "./api";
import { batches, deleteConfirmation, mergeCaptures, withoutIds } from "./capture-list";

const cap = (id: string, date: string, extra: Partial<Capture> = {}): Capture => ({
  id,
  contentId: id,
  kind: "clip",
  titleId: "1",
  titleName: "Halo",
  date,
  durationSeconds: 30,
  width: null,
  height: null,
  thumbnail: null,
  media: null,
  mediaExpiry: null,
  state: null,
  restricted: false,
  views: null,
  likes: null,
  device: null,
  ...extra,
});

describe("capture lists", () => {
  const a = cap("a", "2026-12-01T00:00:00Z");
  const b = cap("b", "2026-12-05T00:00:00Z");
  const c = cap("c", "2026-11-01T00:00:00Z");

  it("merges pages newest first without duplicates", () => {
    expect(mergeCaptures([a], [b, a, c]).map((x) => x.id)).toEqual(["b", "a", "c"]);
  });

  it("removes and restores (rollback) by id", () => {
    const removed = withoutIds([a, b, c], ["b"]);
    expect(removed.map((x) => x.id)).toEqual(["a", "c"]);
    expect(mergeCaptures(removed, [b]).map((x) => x.id)).toEqual(["b", "a", "c"]);
  });

  it("splits deletes into batches the backend accepts", () => {
    const ids = Array.from({ length: 450 }, (_, i) => i);
    expect(batches(ids, 200).map((b) => b.length)).toEqual([200, 200, 50]);
    expect(batches([], 200)).toEqual([]);
  });
});

describe("deleteConfirmation", () => {
  it("names a single capture", () => {
    const text = deleteConfirmation([cap("a", "2026-12-01T12:00:00Z", { kind: "screenshot" })]);
    expect(text.title).toBe("Delete this screenshot?");
    expect(text.body).toContain("“Halo” screenshot");
    expect(text.body).toContain("permanently");
  });

  it("summarizes several", () => {
    const text = deleteConfirmation([
      cap("a", "2026-12-01T00:00:00Z"),
      cap("b", "2026-12-01T00:00:00Z", { kind: "screenshot", titleName: "Forza" }),
      cap("c", "2026-12-01T00:00:00Z"),
    ]);
    expect(text.title).toBe("Delete 3 captures?");
    expect(text.body).toContain("2 clips and 1 screenshot");
    expect(text.body).toContain("“Halo”, “Forza”");
  });
});
