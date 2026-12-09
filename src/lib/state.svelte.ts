import { api, errorText, isCommandError, type Account, type Profile } from "./api";

export type Section = "captures" | "games" | "consoles" | "settings";
export const SECTIONS: Section[] = ["captures", "games", "consoles", "settings"];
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
    try {
      this.profile = await api.profile();
    } catch (error) {
      void api.log(`profile unavailable: ${errorText(error)}`);
    }
  }

  go(section: Section) {
    this.section = section;
    globalThis.localStorage?.setItem(SECTION_KEY, section);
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
