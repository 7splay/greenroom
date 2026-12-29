import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { api, mediaExpired, type Capture } from "./api";
import { deleteConfirmation } from "./capture-list";
import { captures } from "./captures.svelte";
import { formatDate, safeUrl } from "./format";
import { app } from "./state.svelte";

import { archive } from "./archive.svelte";

export async function fresh(capture: Capture): Promise<Capture> {
  if (!mediaExpired(capture) && capture.media) return capture;
  const updated = await api.freshCapture(capture);
  captures.replace(updated);
  return updated;
}

export function download(capture: Capture) {
  return archive.save(capture);
}

export async function copyImage(capture: Capture) {
  try {
    await api.copyScreenshot(capture);
    app.notify("Image copied to clipboard.");
  } catch (error) {
    app.fail(error);
  }
}

/** Shows the saved file, downloading the capture first when there is none. */
export async function reveal(capture: Capture) {
  const path = archive.files.get(capture.id)?.path ?? (await archive.save(capture));
  if (path) await api.reveal(path).catch((e) => app.fail(e));
}

/** Opens the saved file in the app that the system uses for it. */
export function openElsewhere(capture: Capture) {
  return api.openCapture(capture.id).catch((e) => app.fail(e));
}

export function openFolder(backup?: boolean) {
  return api.openCapturesFolder(backup).catch((e) => app.fail(e));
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
  return archive.files.has(capture.id);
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
