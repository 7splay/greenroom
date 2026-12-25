// Reserve space for keyboard and gamepad scrolling, including wrapped toolbars.
export function sticky(node: HTMLElement, bar: "games" | "captures" | "achievements" | "selection") {
  const main = node.closest("main");
  if (!main) return;
  const property = `--${bar}-height`;
  const measure = () => main.style.setProperty(property, `${node.offsetHeight}px`);
  const observer = new ResizeObserver(measure);
  observer.observe(node, { box: "border-box" });
  measure();
  return {
    destroy() {
      observer.disconnect();
      main.style.removeProperty(property);
    },
  };
}
