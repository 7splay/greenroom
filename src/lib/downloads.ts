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
