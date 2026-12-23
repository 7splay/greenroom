import { BundleType, getBundleType } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { app } from "./state.svelte";

class Updates {
  readonly enabled = import.meta.env.PROD && import.meta.env.VITE_DEMO !== "1";
  available = $state.raw<Update | null>(null);
  busy = $state(false);
  manual = $state(false);
  message = $state("");

  async refresh(startup = false) {
    if (!this.enabled || this.busy || this.available || this.manual) return;
    this.busy = true;
    this.message = "Checking for updates…";
    try {
      const bundle = await getBundleType();
      if (![BundleType.App, BundleType.AppImage, BundleType.Nsis].includes(bundle)) {
        this.manual = true;
        this.message = "Update this installation through your package manager or GitHub Releases.";
        return;
      }
      this.available = await check({ timeout: 15000 });
      if (this.available) {
        this.message = `Greenroom ${this.available.version} is available.`;
        if (startup) app.notify(`${this.message} Open Settings to update.`);
      } else {
        this.message = "Greenroom is up to date.";
      }
    } catch {
      this.message = "Couldn't check for updates. Try again or check GitHub Releases.";
    } finally {
      this.busy = false;
    }
  }

  async install() {
    const update = this.available;
    if (!update || this.busy) return;
    this.busy = true;
    let confirmed = false;
    try {
      if (
        !(await app.confirm({
          title: `Install Greenroom ${update.version}?`,
          body: "Greenroom will restart. Finish any capture downloads and Remote Play sessions first.",
          action: "Update and restart",
        }))
      )
        return;
      confirmed = true;
      let total = 0;
      let received = 0;
      this.message = "Downloading update…";
      await update.downloadAndInstall(
        (event) => {
          if (event.event === "Started") total = event.data.contentLength ?? 0;
          if (event.event === "Progress" && total) {
            received += event.data.chunkLength;
            this.message = `Downloading update… ${Math.min(100, Math.floor((100 * received) / total))}%`;
          }
          if (event.event === "Finished") this.message = "Verifying and installing update…";
        },
        { timeout: 600000 },
      );
      this.manual = true;
      this.message = "Update installed. Restart Greenroom to finish.";
      await relaunch();
    } catch {
      if (!this.manual)
        this.message = "Couldn't install the update. Check for updates again or use GitHub Releases.";
    } finally {
      if (confirmed) {
        this.available = null;
        await update.close().catch(() => {});
      }
      this.busy = false;
    }
  }
}

export const updates = new Updates();
