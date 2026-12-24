// Typed calls into the Rust side. The web view never touches the network
// or the disk itself: everything goes through these commands.
import { invoke } from "@tauri-apps/api/core";

export type Language = "en" | "pl";
export type Theme = "dark" | "light" | "system";

export interface Settings {
  /** `null` follows the system language. */
  language: Language | null;
  theme: Theme;
  /** Keyboard shortcuts changed from their defaults, by command id; ""
   *  for none (see `lib/keymap.ts`). */
  shortcuts: Record<string, string>;
}

export interface AppInfo {
  name: string;
  version: string;
  author: string;
  repositoryUrl: string;
}

export interface TextsReply {
  language: Language;
  texts: Record<string, string>;
}

/** A status bar message: a text key and its placeholders. */
export interface Notice {
  key: string;
  args: Record<string, string>;
}

export interface Startup {
  app: AppInfo;
  settings: Settings;
  texts: TextsReply;
  /** `null` when settings are not saved. */
  dataFolder: string | null;
  notice: Notice | null;
}

export interface LogReply {
  text: string;
  /** The file has more before this. */
  cut: boolean;
}

/** What opens outside of the window: a page in the browser, or the log
 *  file in the file manager. */
export type Outside = "repository" | "issues" | "log";

export const api = {
  startup: () => invoke<Startup>("startup"),
  texts: (language: Language | null) => invoke<TextsReply>("texts", { language }),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  openOutside: (target: Outside) => invoke<void>("open_outside", { target }),
  readLog: () => invoke<LogReply>("read_log"),
  logError: (message: string) => invoke<void>("log_error", { message }),
};
