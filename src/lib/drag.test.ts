import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type Capture, type SavedCapture } from "./api";
import { archive } from "./archive.svelte";
import { dragOut } from "./drag";
import { app } from "./state.svelte";

vi.mock("./api", () => ({ api: { dragCaptures: vi.fn() } }));
vi.mock("./archive.svelte", () => ({ archive: { files: new Map<string, SavedCapture>(), save: vi.fn() } }));
vi.mock("./state.svelte", () => ({ app: { notify: vi.fn(), fail: vi.fn() } }));

const captures = (...ids: string[]) => ids.map((id) => ({ id }) as Capture);
const save = (item: Capture) => archive.files.set(item.id, { path: item.id + ".mp4", item });
const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);
const send = async (type: string, values = {}) => {
  const event = Object.assign(new Event(type), values);
  const stop = vi.spyOn(event, "stopPropagation");
  window.dispatchEvent(event);
  await pass(0);
  return stop.mock.calls.length === 0;
};

/** Presses the mouse button over the last one of these captures. */
const press = (items: Capture[], { partial = false, button = 0 } = {}) =>
  dragOut({ button, clientX: 100, clientY: 100 } as MouseEvent, items.at(-1)!, items, partial);
const move = (distance: number, buttons = 1) =>
  send("pointermove", { clientX: 100, clientY: 100 - distance, buttons });
const letGo = () => send("pointerup");
/** Returns whether the page gets to see the click. The keyboard's have no detail. */
const click = (detail = 1) => send("click", { detail });
/** Downloads that end when the test says so. */
let finish: (path: string | null) => void;

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("window", new EventTarget());
  vi.resetAllMocks();
  vi.mocked(api.dragCaptures).mockResolvedValue();
  const download = new Promise<string | null>((resolve) => (finish = resolve));
  vi.mocked(archive.save).mockReturnValue(download);
  archive.files.clear();
  captures("a", "b").forEach(save);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("drags saved captures as soon as the mouse moves away", async () => {
  void press(captures("a", "b"));
  await move(6);
  expect(api.dragCaptures).not.toHaveBeenCalled();
  await move(12);
  expect(api.dragCaptures).toHaveBeenCalledWith(["a", "b"], "b");
  expect(archive.save).not.toHaveBeenCalled();
});

it("downloads the others first and goes on if the user still holds the button", async () => {
  void press(captures("a", "new"));
  await move(300);
  await pass(5000);
  expect(vi.mocked(archive.save).mock.calls).toEqual([[{ id: "new" }]]);
  expect(api.dragCaptures).not.toHaveBeenCalled();
  finish("new.mp4");
  await pass(0);
  expect(api.dragCaptures).toHaveBeenCalledWith(["a", "new"], "new");
  expect(app.notify).not.toHaveBeenCalled();
});

it("only downloads when the user lets go early", async () => {
  // The last one is a release that the page didn't see.
  for (const end of [letGo, () => send("pointercancel"), () => move(400, 0)]) {
    vi.mocked(app.notify).mockClear();
    void press(captures("new"));
    await move(300);
    await pass(5000);
    expect(app.notify).not.toHaveBeenCalled();
    await end();
    expect(app.notify).toHaveBeenCalledWith("Still downloading. Drag it again once it's saved.");
  }
  finish("new.mp4");
  await pass(5000);
  expect(api.dragCaptures).not.toHaveBeenCalled();
});

it("leaves clicks alone, even with an unsteady hand", async () => {
  for (const [id, distance, ms] of [
    ["a", 6, 5000],
    ["new", 6, 5000],
    ["new", 60, 150],
  ] as const) {
    void press(captures(id));
    await move(distance);
    await pass(ms);
    await letGo();
    expect(await click()).toBe(true);
  }
  await move(300);
  await pass(5000);
  expect(archive.save).not.toHaveBeenCalled();
  expect(api.dragCaptures).not.toHaveBeenCalled();
  expect(app.notify).not.toHaveBeenCalled();
});

it("isn't confused by a menu that swallows the end of a click", async () => {
  void press(captures("new"));
  await move(300, 0);
  await move(300);
  await pass(5000);
  expect(archive.save).not.toHaveBeenCalled();
});

it("doesn't take the end of a drag for a click", async () => {
  void press(captures("a"));
  await move(300);
  expect(await click(0)).toBe(true);
  expect(await click()).toBe(false);
  await send("mousedown");
  expect(await click()).toBe(true);
});

it("only drags with the left button", async () => {
  void press(captures("a"), { button: 2 });
  await move(300);
  expect(api.dragCaptures).not.toHaveBeenCalled();
});

it("drags nothing when a download fails", async () => {
  void press(captures("a", "new"));
  await move(300);
  await pass(1000);
  expect(archive.save).toHaveBeenCalled();
  finish(null);
  await pass(0);
  expect(api.dragCaptures).not.toHaveBeenCalled();
});

it("refuses to start lots of downloads or to leave out captures that aren't loaded", async () => {
  const drag = async (items: Capture[], partial?: boolean) => {
    void press(items, { partial });
    await move(300);
    await pass(1000);
  };
  const many = captures(..."0123456789x");
  await drag(many);
  await drag(captures("a"), true);
  expect(app.notify).toHaveBeenCalledTimes(2);
  expect(archive.save).not.toHaveBeenCalled();
  expect(api.dragCaptures).not.toHaveBeenCalled();
  // Any number of saved files is fine.
  many.forEach(save);
  await drag(many);
  expect(vi.mocked(api.dragCaptures).mock.calls[0]![0]).toHaveLength(11);
});

it("says why a drag couldn't start", async () => {
  const error = { kind: "message", message: "The file isn't there any more." };
  vi.mocked(api.dragCaptures).mockRejectedValue(error);
  void press(captures("a"));
  await move(300);
  expect(app.fail).toHaveBeenCalledWith(error);
});
