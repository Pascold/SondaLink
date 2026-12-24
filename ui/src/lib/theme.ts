// Applies the light or dark theme to the page and the window frame.
import { getCurrentWindow } from "@tauri-apps/api/window";

import type { Theme } from "./api";

const dark = window.matchMedia("(prefers-color-scheme: dark)");

/** Applies `theme` and follows the system while it is "system". Returns a
 *  function that stops following. */
export function applyTheme(theme: Theme): () => void {
  const apply = () => {
    const isDark = theme === "system" ? dark.matches : theme === "dark";
    document.documentElement.classList.toggle("dark", isDark);
  };
  apply();
  getCurrentWindow()
    .setTheme(theme === "system" ? null : theme)
    .catch(() => {});
  dark.addEventListener("change", apply);
  return () => dark.removeEventListener("change", apply);
}
