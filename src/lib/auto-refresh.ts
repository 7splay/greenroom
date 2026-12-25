/** Mount alongside the initial fetch. Coalesce focus and visibility events after a switch. */
export function autoRefresh(intervalMs: number, refresh: () => void) {
  let last = Date.now();
  function run() {
    if (document.hidden || navigator.onLine === false || document.querySelector("[data-modal], dialog[open]"))
      return;
    last = Date.now();
    refresh();
  }
  let timer = window.setInterval(run, intervalMs);
  function resume() {
    const age = Date.now() - last;
    if (age >= 0 && age < 5000) return;
    reconnect();
  }
  function reconnect() {
    window.clearInterval(timer);
    timer = window.setInterval(run, intervalMs);
    run();
  }
  window.addEventListener("focus", resume);
  window.addEventListener("online", reconnect);
  document.addEventListener("visibilitychange", resume);
  return () => {
    window.clearInterval(timer);
    window.removeEventListener("focus", resume);
    window.removeEventListener("online", reconnect);
    document.removeEventListener("visibilitychange", resume);
  };
}
