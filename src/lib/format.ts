import type { StorePrice } from "./api";

/** Playtime: "45 min", "4.5 h", "124 h"; null when unknown. */
export function formatPlaytime(minutes: number | null | undefined): string | null {
  if (minutes == null || minutes < 0) return null;
  if (minutes < 60) return `${minutes} min`;
  const hours = minutes / 60;
  return hours < 10 ? `${hours.toFixed(1)} h` : `${Math.round(hours).toLocaleString("en-US")} h`;
}

/** Microsoft Store price for the configured market; "Free" when list and MSRP are zero. */
export function formatStorePrice(price: StorePrice | null | undefined): string | null {
  if (!price) return null;
  if (price.listPrice === 0 && (!price.msrp || price.msrp === 0)) return "Free";
  if (!price.currencyCode) return null;
  const fractionDigits = Number.isInteger(price.listPrice) ? 0 : 2;
  return new Intl.NumberFormat("en-US", {
    style: "currency",
    currency: price.currencyCode,
    maximumFractionDigits: fractionDigits,
    minimumFractionDigits: fractionDigits,
  }).format(price.listPrice);
}

/** Original MSRP when the list price is lower (sale). */
export function formatStoreMsrp(price: StorePrice | null | undefined): string | null {
  if (!price?.currencyCode || !price.msrp || price.msrp <= price.listPrice + 0.001) return null;
  const fractionDigits = Number.isInteger(price.msrp) ? 0 : 2;
  return new Intl.NumberFormat("en-US", {
    style: "currency",
    currency: price.currencyCode,
    maximumFractionDigits: fractionDigits,
    minimumFractionDigits: fractionDigits,
  }).format(price.msrp);
}

/** Clip length: "1:15". */
export function formatDuration(seconds: number | null | undefined): string | null {
  if (!seconds || seconds <= 0) return null;
  const s = Math.round(seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

export function formatDate(iso: string | null | undefined, withTime = false): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleDateString("en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
    ...(withTime ? { hour: "numeric", minute: "2-digit" } : {}),
  });
}

const UNITS: Array<[Intl.RelativeTimeFormatUnit, number]> = [
  ["year", 365 * 24 * 3600],
  ["month", 30 * 24 * 3600],
  ["week", 7 * 24 * 3600],
  ["day", 24 * 3600],
  ["hour", 3600],
  ["minute", 60],
];

/** "3 days ago", "last month", "just now". */
export function relativeTime(iso: string | null | undefined, now: Date = new Date()): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const seconds = (date.getTime() - now.getTime()) / 1000;
  const format = new Intl.RelativeTimeFormat("en-US", { numeric: "auto" });
  for (const [unit, size] of UNITS) {
    if (Math.abs(seconds) >= size) return format.format(Math.round(seconds / size), unit);
  }
  return "just now";
}

/** URL without its query (signed links) for logs. */
export function safeUrl(raw: string | null | undefined): string {
  if (!raw) return "-";
  try {
    const url = new URL(raw);
    const hadQuery = url.search.length > 0;
    return `${url.origin}${url.pathname}${hadQuery ? "?…" : ""}`;
  } catch {
    return "-";
  }
}

/** Match Xbox storage labels: binary increments displayed as KB, MB and GB. */
export function formatBytes(bytes: number | null | undefined): string | null {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return null;
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value >= 100 || unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/** xccs power states in plain words. */
export function powerLabel(state: string | null | undefined): string {
  switch (state) {
    case "On":
      return "On";
    case "ConnectedStandby":
      return "Standby";
    case "Off":
      return "Off";
    default:
      return state ? state.replace(/([a-z])([A-Z])/g, "$1 $2") : "Unknown";
  }
}
