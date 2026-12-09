import type { Capture } from "./api";
import { formatDate } from "./format";

const time = (c: Capture) => (c.date ? new Date(c.date).getTime() || 0 : 0);

/** Newest first, without duplicates (later pages can repeat items). */
export function mergeCaptures(existing: Capture[], incoming: Capture[]): Capture[] {
  const seen = new Set(existing.map((c) => c.id));
  const merged = [...existing, ...incoming.filter((c) => !seen.has(c.id) && seen.add(c.id))];
  return merged.sort((a, b) => time(b) - time(a));
}

export function withoutIds(list: Capture[], ids: Iterable<string>): Capture[] {
  const drop = new Set(ids);
  return list.filter((c) => !drop.has(c.id));
}

/** `delete_captures` refuses more than 200 per call. */
export const DELETE_BATCH = 200;

export function batches<T>(list: T[], size: number): T[][] {
  const out: T[][] = [];
  for (let i = 0; i < list.length; i += size) out.push(list.slice(i, i + size));
  return out;
}

/** Title and body for the delete confirmation, naming what will be deleted. */
export function deleteConfirmation(items: Capture[]): { title: string; body: string } {
  const clips = items.filter((c) => c.kind === "clip").length;
  const shots = items.length - clips;
  if (items.length === 1) {
    const item = items[0]!;
    const what = item.kind === "clip" ? "clip" : "screenshot";
    return {
      title: `Delete this ${what}?`,
      body: `“${item.titleName}” ${what}${item.date ? ` from ${formatDate(item.date)}` : ""} will be permanently removed from Xbox cloud storage. Downloaded copies aren't affected.`,
    };
  }
  const parts = [
    clips ? `${clips} ${clips === 1 ? "clip" : "clips"}` : null,
    shots ? `${shots} ${shots === 1 ? "screenshot" : "screenshots"}` : null,
  ].filter(Boolean);
  const games = [...new Set(items.map((c) => c.titleName))];
  const from = games.length <= 3 ? games.map((g) => `“${g}”`).join(", ") : `${games.length} games`;
  return {
    title: `Delete ${items.length} captures?`,
    body: `${parts.join(" and ")} from ${from} will be permanently removed from Xbox cloud storage. Downloaded copies aren't affected.`,
  };
}
