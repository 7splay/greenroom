import { api, type Capture } from "./api";
import { app } from "./state.svelte";

class CaptureStore {
  items = $state<Capture[]>([]);
  loading = $state(false);
  loaded = $state(false);
  private epoch = 0;

  constructor() {
    app.onSignOut(() => {
      this.epoch++;
      this.items = [];
      this.loaded = false;
      this.loading = false;
    });
  }

  async refresh() {
    if (this.loading) return;
    const epoch = this.epoch;
    this.loading = true;
    try {
      const result = await api.listCaptures();
      if (epoch !== this.epoch) return;
      this.items = result.items;
      this.loaded = true;
      if (result.failures.length) app.fail(result.failures.join("\n"));
      else if (!result.items.length)
        app.notify("No captures returned. Clips that were never uploaded from the console can't be shown.");
    } catch (error) {
      if (epoch === this.epoch) app.fail(error);
    } finally {
      if (epoch === this.epoch) this.loading = false;
    }
  }

  ensure() {
    if (!this.loaded && !this.loading) void this.refresh();
  }

  forGame(titleId: string, name: string): Capture[] {
    return this.items.filter((c) => (c.titleId != null && c.titleId === titleId) || c.titleName === name);
  }

  replace(updated: Capture) {
    this.items = this.items.map((c) => (c.id === updated.id ? updated : c));
  }
}

export const captures = new CaptureStore();
