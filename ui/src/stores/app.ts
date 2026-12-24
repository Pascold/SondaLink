// Window-wide state: the status bar message and the open dialogs.
import { create } from "zustand";

import { api, type FileError, type Outside } from "@/lib/api";

/** A status bar message: a text key with placeholders, or a text the Rust
 *  side already translated. It is about a problem unless `info` is set. */
export type AppNotice = { key: string; args: Record<string, string>; info?: boolean } | { text: string };

/** What went wrong with files, for the status bar. */
export function fileNotice(error: unknown): AppNotice {
  if (typeof error !== "object" || error === null || !("key" in error)) return { text: String(error) };
  return { key: (error as FileError).key, args: {} };
}

export type SettingsPage = "general" | "terminal" | "transfers" | "shortcuts";

interface AppStore {
  notice: AppNotice | null;
  /** The page of the settings window that is open, if it is. */
  settingsPage: SettingsPage | null;
  aboutOpen: boolean;
}

export const useApp = create<AppStore>(() => ({
  notice: null,
  settingsPage: null,
  aboutOpen: false,
}));

/** Opens a page in the browser or a file in the file manager. */
export function openOutside(target: Outside) {
  api
    .openOutside(target)
    .catch((error) => useApp.setState({ notice: { key: "status.open_failed", args: { error: String(error) } } }));
}
