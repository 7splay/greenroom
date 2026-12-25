import { api, errorText, isCommandError, type Account, type Profile } from "./api";

export type Section = "captures" | "games" | "consoles" | "settings";
export const SECTIONS: Section[] = ["captures", "games", "consoles", "settings"];
export type ConfirmRequest = {
  title: string;
  body: string;
  action: string;
  danger?: boolean;
  resolve: (ok: boolean) => void;
};
export type CapturedInput =
  | { source: "key"; code: string; key: string; repeat?: boolean }
  | { source: "pad"; action: import("./gamepad").PadAction };
export type Banner = { id: number; kind: "success" | "error"; text: string };

const SECTION_KEY = "greenroom.section";
export const NOTICE_MS = 3000;

function savedSection(): Section {
  const value = globalThis.localStorage?.getItem(SECTION_KEY);
  return SECTIONS.includes(value as Section) ? (value as Section) : "captures";
}

class AppState {
  ready = $state(false);
  account = $state<Account | null>(null);
  profile = $state<Profile | null>(null);
  signingIn = $state(false);
  section = $state<Section>(savedSection());
  focusSection = $state<string | null>(null);
  banners = $state<Banner[]>([]);
  private nextBanner = 1;
  private backHandlers: Array<() => boolean> = [];

  async restore() {
    try {
      this.account = await api.restore();
      if (this.account) void this.loadProfile();
    } catch (error) {
      this.fail(error);
    } finally {
      this.ready = true;
    }
  }

  async signIn() {
    if (this.signingIn) return;
    this.signingIn = true;
    this.banners = [];
    try {
      this.account = await api.signIn();
      this.notify(`Signed in as ${this.account.gamertag ?? "your Xbox profile"}.`);
      void this.loadProfile();
    } catch (error) {
      if (!(isCommandError(error) && error.kind === "canceled")) this.fail(error);
    } finally {
      this.signingIn = false;
    }
  }

  async signOut() {
    try {
      await api.signOut();
    } catch (error) {
      this.fail(error);
    }
    this.clearAccount();
  }

  private clearAccount() {
    this.account = null;
    this.profile = null;
    for (const listener of this.signOutListeners) listener();
  }

  private signOutListeners: Array<() => void> = [];
  onSignOut(listener: () => void) {
    this.signOutListeners.push(listener);
  }

  async loadProfile() {
    const account = this.account;
    if (!account) return;
    try {
      const profile = await api.profile();
      if (this.account === account) this.profile = profile;
    } catch (error) {
      void api.log(`profile unavailable: ${errorText(error)}`);
    }
  }

  go(section: Section) {
    this.section = section;
    globalThis.localStorage?.setItem(SECTION_KEY, section);
  }

  openControls() {
    this.focusSection = "controls";
    this.go("settings");
  }

  /** Success banners fade after 3 s. */
  notify(text: string) {
    const id = this.nextBanner++;
    this.banners = [...this.banners.filter((b) => b.kind !== "success"), { id, kind: "success", text }];
    setTimeout(() => this.dismiss(id), NOTICE_MS);
  }

  /** Error banners stay until closed. A dead session returns to the sign-in screen. */
  fail(error: unknown) {
    if (isCommandError(error)) {
      if (error.kind === "canceled") return;
      if (error.kind === "signInRequired") this.clearAccount();
    }
    const text = errorText(error);
    if (this.banners.some((b) => b.kind === "error" && b.text === text)) return;
    this.banners = [...this.banners, { id: this.nextBanner++, kind: "error", text }];
  }

  dismiss(id: number) {
    this.banners = this.banners.filter((b) => b.id !== id);
  }

  /**
   * Remote passthrough: while set, keyboard and controller input go to this handler first
   * (it returns true when it used the input). Escape still reaches back handlers.
   */
  inputCapture = $state<((input: CapturedInput) => boolean) | null>(null);

  /** The open confirmation dialog, if any. */
  confirmation = $state<ConfirmRequest | null>(null);

  /** Asks the user to confirm; resolves false on Cancel, Escape or B. */
  confirm(request: Omit<ConfirmRequest, "resolve">): Promise<boolean> {
    this.confirmation?.resolve(false);
    return new Promise((resolve) => {
      let settled = false;
      // Cancel, Escape and B can all land before the dialog closes; only the first counts.
      const settle = (ok: boolean) => {
        if (settled) return;
        settled = true;
        if (this.confirmation?.resolve === settle) this.confirmation = null;
        resolve(ok);
      };
      this.confirmation = { ...request, resolve: settle };
    });
  }

  /** Views register handlers (close viewer, leave detail page); the newest one wins. */
  registerBack(handler: () => boolean): () => void {
    this.backHandlers.push(handler);
    return () => {
      this.backHandlers = this.backHandlers.filter((h) => h !== handler);
    };
  }

  back(): boolean {
    for (let i = this.backHandlers.length - 1; i >= 0; i--) {
      if (this.backHandlers[i]?.()) return true;
    }
    return false;
  }
}

export const app = new AppState();
