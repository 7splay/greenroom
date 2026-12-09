import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { api, mediaExpired, type Capture } from "./api";
import { deleteConfirmation } from "./capture-list";
import { captures } from "./captures.svelte";
import { formatDate, safeUrl } from "./format";
import { app } from "./state.svelte";

const downloaded = new Map<string, string>();
const inFlight = new Set<string>();

export async function fresh(capture: Capture): Promise<Capture> {
  if (!mediaExpired(capture) && capture.media) return capture;
  const updated = await api.freshCapture(capture);
  captures.replace(updated);
  return updated;
}

export async function download(capture: Capture): Promise<string | null> {
  const existing = downloaded.get(capture.id);
  if (existing) return existing;
  if (inFlight.has(capture.id)) return null;
  inFlight.add(capture.id);
  try {
    const result = await api.downloadCapture(capture);
    captures.replace(result.capture);
    downloaded.set(capture.id, result.path);
    app.notify(`Saved ${result.path.split(/[\\/]/).pop()}.`);
    return result.path;
  } catch (error) {
    app.fail(error);
    return null;
  } finally {
    inFlight.delete(capture.id);
  }
}

/** Desktop webviews have no share sheet: save the file and show it in the file manager. */
export async function share(capture: Capture) {
  void api.log(`share file requested kind=${capture.kind}`);
  const path = await download(capture);
  if (path) await api.reveal(path).catch((e) => app.fail(e));
}

export async function reveal(capture: Capture) {
  const path = downloaded.get(capture.id) ?? (await download(capture));
  if (path) await api.reveal(path).catch((e) => app.fail(e));
}

export async function copyLink(capture: Capture) {
  try {
    const current = await fresh(capture);
    if (!current.media) throw new Error("Xbox returned no link for this capture.");
    await writeText(current.media);
    void api.log(`copy link: ${safeUrl(current.media)}`);
    app.notify(
      current.mediaExpiry
        ? `Link copied. Anyone with it can open the file until ${formatDate(current.mediaExpiry, true)}.`
        : "Link copied. Anyone with it can open the file until Xbox expires it.",
    );
  } catch (error) {
    app.fail(error);
  }
}

export function isDownloaded(capture: Capture): boolean {
  return downloaded.has(capture.id);
}

/**
 * Asks for confirmation (naming the captures), then starts deleting them from Xbox.
 * Resolves as soon as the user confirms; the store reports the outcome.
 */
export async function confirmDelete(items: Capture[]): Promise<boolean> {
  if (!items.length) return false;
  const text = deleteConfirmation(items);
  const ok = await app.confirm({
    ...text,
    action: items.length === 1 ? "Delete" : `Delete ${items.length}`,
    danger: true,
  });
  if (!ok) return false;
  void captures.remove(items);
  return true;
}
