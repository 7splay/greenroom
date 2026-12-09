import { invoke } from "@tauri-apps/api/core";

export type Account = { xuid: string; gamertag: string | null };
export type Profile = { gamertag: string | null; gamerscore: number | null; gamerpic: string | null };

export type CaptureKind = "clip" | "screenshot";
export type Capture = {
  id: string;
  contentId: string;
  kind: CaptureKind;
  titleId: string | null;
  titleName: string;
  date: string | null;
  durationSeconds: number | null;
  width: number | null;
  height: number | null;
  thumbnail: string | null;
  media: string | null;
  mediaExpiry: string | null;
};
export type CaptureList = { items: Capture[]; failures: string[] };

/** Errors from Rust commands: `{ kind, message }`. */
export type CommandError = { kind: "message" | "signInRequired" | "canceled"; message?: string };

export function isCommandError(value: unknown): value is CommandError {
  return typeof value === "object" && value !== null && "kind" in value;
}

export function errorText(error: unknown): string {
  if (isCommandError(error)) return error.message ?? (error.kind === "canceled" ? "Canceled." : "Error.");
  if (error instanceof Error) return error.message;
  return String(error);
}

export const api = {
  restore: () => invoke<Account | null>("restore"),
  signIn: () => invoke<Account>("sign_in"),
  signOut: () => invoke<void>("sign_out"),
  profile: () => invoke<Profile>("profile"),
  listCaptures: () => invoke<CaptureList>("list_captures"),
  log: (line: string) => invoke<void>("log_ui", { line }).catch(() => undefined),
};
