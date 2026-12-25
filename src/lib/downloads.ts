import type { InstallEvent } from "./api";

export type DownloadSample = {
  id: string;
  at: number;
  bytes: number;
  total: number;
  bytesPerSecond: number | null;
};

export function downloadId(event: InstallEvent): string {
  return event.instanceId || event.productId?.toLowerCase() || event.titleId || event.name;
}

/** Smooth successive byte deltas. Discard old, stalled and restarted transfers. */
export function sampleDownload(
  event: InstallEvent,
  previous: DownloadSample | undefined,
  now: number,
): DownloadSample | undefined {
  const { streamedBytes: bytes, totalBytes: total } = event;
  if (bytes == null || bytes < 0 || !total || total <= bytes) return;
  if (!/^(downloading|running|active|inprogress|installing)?$/i.test(event.transferState?.trim() ?? ""))
    return;
  const id = downloadId(event);
  const sample: DownloadSample = { id, at: now, bytes, total, bytesPerSecond: null };
  if (!previous || previous.id !== id || previous.total !== total || bytes < previous.bytes) return sample;
  const elapsed = (now - previous.at) / 1000;
  if (elapsed < 1) return previous;
  if (elapsed > 60) return sample;
  if (bytes === previous.bytes) {
    return elapsed < 20 ? { ...previous, bytesPerSecond: null } : sample;
  }
  const rate = (bytes - previous.bytes) / elapsed;
  sample.bytesPerSecond = previous.bytesPerSecond ? previous.bytesPerSecond * 0.6 + rate * 0.4 : rate;
  return sample;
}

export function remainingTime(sample: DownloadSample | undefined): string | null {
  if (!sample?.bytesPerSecond) return null;
  const seconds = (sample.total - sample.bytes) / sample.bytesPerSecond;
  if (!Number.isFinite(seconds) || seconds <= 0) return null;
  if (seconds < 60) return "Less than a minute left";
  const minutes = Math.ceil(seconds / 60);
  if (minutes < 60) return `About ${minutes} min left`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return `About ${hours} hr${rest ? ` ${rest} min` : ""} left`;
}

// Xbox returns events by recency, so a newly queued item can precede the active game.
export function currentTransfer(queue: InstallEvent[]) {
  return (
    queue.find((e) =>
      /^(downloading|running|active|inprogress|installing)$/i.test(e.transferState?.trim() ?? ""),
    ) ?? queue.find((e) => !e.transferState && (e.streamedBytes ?? 0) > 0)
  );
}

type Drive = import("./api").Console["storage"][number];
export function installDrive(drives: Drive[]) {
  if (drives.length === 1) return drives[0];
  const defaults = drives.filter((d) => d.isDefault);
  return defaults.length === 1 ? defaults[0] : undefined;
}

export type StorageBaseline = {
  at: number;
  drive: string;
  transfer: string | null;
  free: number;
  observed: boolean;
  /** Lowest free-space reading seen during this transfer. */
  low?: number;
};

// Pin the original report during a transfer. Xbox may account for the entire
// reservation in one update, regardless of how many bytes have been streamed.
export function storageBaseline(
  previous: StorageBaseline | undefined,
  drive: Drive | undefined,
  current: InstallEvent | undefined,
  now = Date.now(),
): StorageBaseline | undefined {
  if (!drive || drive.freeBytes == null || drive.freeBytes < 0) return;
  const key = JSON.stringify([drive.name, drive.totalBytes]);
  const transfer = current ? downloadId(current) : null;
  if (
    transfer &&
    previous?.drive === key &&
    now - previous.at < (previous.transfer ? 86400000 : 300000) &&
    (previous.transfer === null || previous.transfer === transfer)
  )
    return { ...previous, transfer, at: now, low: Math.min(previous.low ?? previous.free, drive.freeBytes) };
  return { at: now, drive: key, transfer, free: drive.freeBytes, observed: !transfer, low: drive.freeBytes };
}

export function projectedStorage(
  drive: Drive,
  baseline: StorageBaseline | undefined,
  current: InstallEvent | undefined,
) {
  const size = current?.totalBytes;
  const free = drive.freeBytes;
  if (
    !current ||
    !size ||
    size <= 0 ||
    free == null ||
    free < 0 ||
    !baseline ||
    baseline.transfer !== downloadId(current) ||
    baseline.drive !== JSON.stringify([drive.name, drive.totalBytes])
  )
    return;
  const reserved = baseline.free - size;
  const low = baseline.low ?? baseline.free;
  const freed = Math.max(0, free - low);
  const after = Math.min(free, Math.min(free, reserved) + freed);
  return {
    after,
    additional: free - Math.max(0, after),
    uncertain: !baseline.observed && free === baseline.free,
  };
}
