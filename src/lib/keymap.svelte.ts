import { api } from "./api";
import {
  defaultBindings,
  defaultKeymap,
  KEYMAP_VERSION,
  parseKeymap,
  resetActionBinding,
  setBinding,
  swapBinding,
  type ControlAction,
  type KeyBindings,
  type KeymapData,
} from "./keymap";

export const KEYMAP_STORAGE_KEY = "greenroom.keymap";

function loadLocal(): KeymapData {
  try {
    const raw = globalThis.localStorage?.getItem(KEYMAP_STORAGE_KEY);
    return raw ? parseKeymap(JSON.parse(raw)) : defaultKeymap();
  } catch {
    return defaultKeymap();
  }
}

function saveLocal(data: KeymapData) {
  try {
    globalThis.localStorage?.setItem(KEYMAP_STORAGE_KEY, JSON.stringify(data));
  } catch {
    // Ignore storage errors (e.g., private mode / quota).
  }
}

class KeymapStore {
  data = $state<KeymapData>(loadLocal());
  loaded = $state(false);

  get bindings(): KeyBindings {
    return this.data.bindings;
  }

  async load() {
    try {
      const remote = parseKeymap(await api.getKeymap());
      this.data = remote;
      saveLocal(remote);
    } catch {
      // Keep local fallback when backend store isn't ready yet.
    } finally {
      this.loaded = true;
    }
  }

  async apply(nextBindings: KeyBindings) {
    const normalized = parseKeymap({ version: KEYMAP_VERSION, bindings: nextBindings });
    this.data = normalized;
    saveLocal(normalized);
    await api.saveKeymap(normalized);
  }

  async set(action: ControlAction, code: string | null) {
    await this.apply(setBinding(this.data.bindings, action, code));
  }

  async swap(action: ControlAction, code: string) {
    await this.apply(swapBinding(this.data.bindings, action, code));
  }

  async resetAction(action: ControlAction): Promise<ControlAction | null> {
    const result = resetActionBinding(this.data.bindings, action);
    if (result.conflict) return result.conflict;
    await this.apply(result.bindings);
    return null;
  }

  async resetAll() {
    await this.apply(defaultBindings());
  }
}

export const keymap = new KeymapStore();
