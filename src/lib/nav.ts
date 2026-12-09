/** Spatial focus navigation for keyboard arrows and controller D-pads. */

export type Direction = "up" | "down" | "left" | "right";
export type Box = { left: number; top: number; width: number; height: number };

const FOCUSABLE =
  'button:not([disabled]), a[href], input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** Index of the best candidate in `direction` from `from`, or -1. Prefers aligned, then near. */
export function pickNext(from: Box, candidates: Box[], direction: Direction): number {
  const fx = from.left + from.width / 2;
  const fy = from.top + from.height / 2;
  let best = -1;
  let bestScore = Infinity;
  candidates.forEach((c, index) => {
    const cx = c.left + c.width / 2;
    const cy = c.top + c.height / 2;
    const dx = cx - fx;
    const dy = cy - fy;
    let primary: number;
    let cross: number;
    switch (direction) {
      case "right":
        primary = c.left - (from.left + from.width) >= -from.width / 2 ? dx : -1;
        cross = Math.abs(dy);
        break;
      case "left":
        primary = from.left - (c.left + c.width) >= -from.width / 2 ? -dx : -1;
        cross = Math.abs(dy);
        break;
      case "down":
        primary = c.top - (from.top + from.height) >= -from.height / 2 ? dy : -1;
        cross = Math.abs(dx);
        break;
      case "up":
        primary = from.top - (c.top + c.height) >= -from.height / 2 ? -dy : -1;
        cross = Math.abs(dx);
        break;
    }
    if (primary <= 0) return;
    const horizontal = direction === "left" || direction === "right";
    const overlap = horizontal
      ? Math.min(from.top + from.height, c.top + c.height) - Math.max(from.top, c.top)
      : Math.min(from.left + from.width, c.left + c.width) - Math.max(from.left, c.left);
    const smaller = horizontal ? Math.min(from.height, c.height) : Math.min(from.width, c.width);
    const aligned = overlap >= smaller / 2;
    const score = (aligned ? 0 : 100_000) + primary + cross * 2;
    if (score < bestScore) {
      bestScore = score;
      best = index;
    }
  });
  return best;
}

function visible(element: HTMLElement): boolean {
  const rect = element.getBoundingClientRect();
  return rect.width > 0 && rect.height > 0 && getComputedStyle(element).visibility !== "hidden";
}

/** Moves focus from the active element. Returns false when nothing qualifies. */
export function moveFocus(direction: Direction, root: ParentNode = document): boolean {
  const modals = document.querySelectorAll("[data-modal]");
  const scope = (modals[modals.length - 1] as ParentNode | undefined) ?? root;
  const elements = Array.from(scope.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(visible);
  const active = document.activeElement as HTMLElement | null;
  if (!active || active === document.body || !elements.includes(active)) {
    const first = scope.querySelector<HTMLElement>("[data-autofocus]") ?? elements[0];
    first?.focus();
    return !!first;
  }
  const others = elements.filter((e) => e !== active);
  const index = pickNext(
    active.getBoundingClientRect(),
    others.map((e) => e.getBoundingClientRect()),
    direction,
  );
  const next = others[index];
  if (!next) return false;
  next.focus();
  next.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
  return true;
}

export function isTextField(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  if (target instanceof HTMLTextAreaElement) return true;
  if (target instanceof HTMLInputElement)
    return !["checkbox", "radio", "button", "range"].includes(target.type);
  return false;
}
