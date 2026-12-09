import { invoke } from "@tauri-apps/api/core";

export type Account = { xuid: string; gamertag: string | null };
export type Profile = { gamertag: string | null; gamerscore: number | null; gamerpic: string | null };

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
  log: (line: string) => invoke<void>("log_ui", { line }).catch(() => undefined),
};
