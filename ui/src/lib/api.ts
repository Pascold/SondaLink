// Typed calls into the Rust side. The web view never touches the network
// or the disk itself: everything goes through these commands.
import { invoke } from "@tauri-apps/api/core";

export interface AppInfo {
  name: string;
  version: string;
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
};
