import { api, type Capture } from "./api";
import { archive } from "./archive.svelte";
import { app } from "./state.svelte";

/** During a click, the mouse moves less than this. */
const CLICK_PX = 10;
/** Nobody gets to another app faster than this, so it can't be worth a download. */
const CLICK_MS = 200;
/** Nobody holds the mouse button for more downloads than this. */
const MAX_DOWNLOADS = 10;

/** Follows the mouse after its left button went down, until the user lets go. */
function follow({ clientX, clientY }: MouseEvent) {
  const end = new AbortController();
  const { signal } = end;
  const released = new Promise<false>((resolve) => signal.addEventListener("abort", () => resolve(false)));
  for (const type of ["pointerup", "pointercancel"])
    window.addEventListener(type, () => end.abort(), { signal });
  const moved = new Promise<void>((resolve) => {
    const onmove = (event: PointerEvent) => {
      // The page doesn't hear about a release while a menu is open.
      if (!(event.buttons & 1)) end.abort();
      else if (Math.hypot(event.clientX - clientX, event.clientY - clientY) >= CLICK_PX) resolve();
    };
    window.addEventListener("pointermove", onmove, { signal });
  });
  return {
    /** The mouse has gone too far for a click. */
    moved,
    /** Whether the user still holds the button when something is done. */
    holdsUntil: (done: Promise<unknown>) => Promise.race([done.then(() => true), released]),
  };
}

/** Browsers report a click after a drag, too, if it ends where it began. */
function ignoreClick() {
  const drag = new AbortController();
  const options = { capture: true, signal: drag.signal };
  // Clicks from the keyboard have no detail.
  window.addEventListener("click", (event) => event.detail && event.stopPropagation(), options);
  window.addEventListener("mousedown", () => drag.abort(), options);
}

/**
 * Lets the user drag captures into another app, like files out of a folder. `grabbed` is the one
 * under the mouse, and `items` are all that come along. Those without a file are downloaded first.
 * `partial` means that the user selected more than the loaded captures.
 *
 * Call this when the mouse button goes down. `dragstart` is no use here: it comes after a few
 * pixels, and WebKit then drops the click while Chromium still reports it.
 */
export async function dragOut(event: MouseEvent, grabbed: Capture, items = [grabbed], partial = false) {
  if (event.button !== 0) return;
  const missing = items.filter((item) => !archive.files.has(item.id));
  const mouse = follow(event);
  const patience = new Promise((resolve) => setTimeout(resolve, missing.length ? CLICK_MS : 0));
  if (!(await mouse.holdsUntil(Promise.all([mouse.moved, patience])))) return;
  ignoreClick();

  if (partial || missing.length > MAX_DOWNLOADS) {
    app.notify("That's a lot to drag. Choose Download selected, then Open folder.");
    return;
  }
  if (missing.length) {
    const files = Promise.all(missing.map((item) => archive.save(item)));
    if (!(await mouse.holdsUntil(files))) {
      app.notify(
        missing.length === 1
          ? "Still downloading. Drag it again once it's saved."
          : "Still downloading. Drag them again once they're saved.",
      );
      return;
    }
    if ((await files).includes(null)) return;
  }
  const ids = items.map((item) => item.id);
  await api.dragCaptures(ids, grabbed.id).catch((e) => app.fail(e));
}
