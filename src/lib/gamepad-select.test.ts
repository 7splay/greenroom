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

it("restores the original option after reorder and respects a bound reset after removal", () => {
  const options = [0, 1, 2].map(() => ({ matches: () => false }));
  const select = Object.assign(new EventTarget(), {
    dataset: {},
    selectedIndex: 1,
    matches: () => false,
    options,
  }) as unknown as HTMLSelectElement;
  const start = () => {
    handlePadSelect(select, { press: "a" });
    handlePadSelect(select, { move: "down" });
  };
  start();
  options.splice(1, 0, { matches: () => false });
  handlePadSelect(select, { press: "b" });
  expect(select.selectedIndex).toBe(2);
  start();
  options.splice(2, 1);
  select.selectedIndex = 0;
  select.dispatchEvent(new Event("blur"));
  expect(select.selectedIndex).toBe(0);
});
