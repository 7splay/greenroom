import type { Achievement } from "./api";

export type AchievementFilter = "all" | "unlocked" | "locked";
export type AchievementSort = "default" | "unlockDate" | "rarity" | "gamerscore";

const time = (iso: string | null) => (iso ? new Date(iso).getTime() || 0 : 0);
const rarity = (a: Achievement) => a.rarity?.percentage ?? 101;

/** Default order: unlocked first (newest first), then locked in the game's own order. */
export function arrangeAchievements(
  list: Achievement[],
  filter: AchievementFilter,
  sort: AchievementSort,
): Achievement[] {
  const indexed = list
    .map((a, index) => ({ a, index }))
    .filter(({ a }) => filter === "all" || (filter === "unlocked" ? a.unlocked : !a.unlocked));
  const compare: Record<AchievementSort, (x: (typeof indexed)[0], y: (typeof indexed)[0]) => number> = {
    default: (x, y) =>
      Number(y.a.unlocked) - Number(x.a.unlocked) ||
      time(y.a.unlockDate) - time(x.a.unlockDate) ||
      x.index - y.index,
    unlockDate: (x, y) => time(y.a.unlockDate) - time(x.a.unlockDate) || x.index - y.index,
    rarity: (x, y) => rarity(x.a) - rarity(y.a) || x.index - y.index,
    gamerscore: (x, y) => y.a.gamerscore - x.a.gamerscore || x.index - y.index,
  };
  return indexed.sort(compare[sort]).map(({ a }) => a);
}

export function rarityLabel(a: Achievement): string | null {
  const pct = a.rarity?.percentage;
  if (pct == null) return null;
  const shown = pct < 1 ? pct.toFixed(1) : Math.round(pct).toString();
  const category = a.rarity?.category;
  return category && category !== "Common" ? `${category} · ${shown}%` : `${shown}%`;
}

export function progressText(a: Achievement): string | null {
  if (a.unlocked || !a.progressTarget) return null;
  const current = Number(a.progressCurrent ?? 0);
  const target = Number(a.progressTarget);
  if (!Number.isFinite(current) || !Number.isFinite(target) || target <= 1) return null;
  return `${current}/${target}`;
}

export function isSecretHidden(a: Achievement, revealed: ReadonlySet<string>): boolean {
  return a.isSecret && !a.unlocked && !revealed.has(a.id);
}

/**
 * Achievement requirement text. For revealed secret achievements, prefers `description` because
 * Xbox's `lockedDescription` on secrets is usually a spoiler-free placeholder.
 */
export function achievementDescription(a: Achievement, hidden: boolean): string {
  if (hidden) return "Secret achievement. Select to reveal.";
  if (a.unlocked || a.isSecret) return a.description ?? a.lockedDescription ?? "";
  return a.lockedDescription ?? a.description ?? "";
}
