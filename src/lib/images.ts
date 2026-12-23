/** Cover URLs decoded this session — Cover shows these without a placeholder flash. */
export const warmedImages = new Set<string>();

/** How many library covers to warm before the games grid appears. */
export const GAMES_ART_PRELOAD = 60;

const inFlight = new Map<string, Promise<void>>();

function warmImage(src: string): Promise<void> {
  const request = inFlight.get(src);
  if (request) return request;
  const load = new Promise<void>((resolve) => {
    const img = new Image();
    img.onload = () => {
      warmedImages.add(src);
      resolve();
    };
    img.onerror = () => resolve();
    img.src = src;
  }).finally(() => inFlight.delete(src));
  inFlight.set(src, load);
  return load;
}

/**
 * Decode cover URLs into the browser cache (and {@link warmedImages}).
 * Resolves when all finish or `timeoutMs` elapses — never blocks the UI forever.
 */
export function warmImages(
  urls: Array<string | null | undefined>,
  opts: { limit?: number; timeoutMs?: number } = {},
): Promise<void> {
  const limit = opts.limit ?? GAMES_ART_PRELOAD;
  const timeoutMs = opts.timeoutMs ?? 1200;
  if (typeof Image === "undefined") return Promise.resolve();

  const pending = [...new Set(urls.filter((u): u is string => !!u))]
    .slice(0, limit)
    .filter((u) => !warmedImages.has(u));
  if (!pending.length) return Promise.resolve();

  const load = Promise.all(pending.map(warmImage)).then(() => undefined);
  return Promise.race([load, new Promise<void>((r) => setTimeout(r, timeoutMs))]);
}
