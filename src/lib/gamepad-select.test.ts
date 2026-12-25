import { expect, it, vi } from "vitest";
import { handlePadSelect } from "./gamepad";

it("previews enabled options and only commits on A", () => {
  const select = Object.assign(new EventTarget(), {
    dataset: {},
    selectedIndex: 0,
    matches: () => false,
    options: [false, true, false].map((disabled) => ({ matches: () => disabled })),
  }) as unknown as HTMLSelectElement;
  const changed = vi.fn();
  select.addEventListener("change", changed);
  const a = () => handlePadSelect(select, { press: "a" });
  const down = () => handlePadSelect(select, { move: "down" });
  expect(down()).toBe(false);
  a();
  down();
  expect(select.selectedIndex).toBe(2);
  handlePadSelect(select, { press: "b" });
  expect(select.selectedIndex).toBe(0);
  a();
  down();
  select.dispatchEvent(new Event("blur"));
  expect(select.selectedIndex).toBe(0);
  expect(changed).not.toHaveBeenCalled();
  a();
  down();
  a();
  expect(changed).toHaveBeenCalledTimes(1);
  expect(select.selectedIndex).toBe(2);
  expect(down()).toBe(false);
});
