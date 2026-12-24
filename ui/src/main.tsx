import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "@/app/App";
import { TooltipProvider } from "@/components/ui/tooltip";
import { api } from "@/lib/api";
import { eventKeys } from "@/lib/keymap";

import "@xterm/xterm/css/xterm.css";
import "./index.css";

// Errors nothing handled go to the program log: a release has no console.
const report = (error: unknown) => {
  const text = error instanceof Error ? `${error.message} ${error.stack ?? ""}` : String(error);
  api.logError(text).catch(() => {});
};
window.addEventListener("error", (event) => report(event.error ?? event.message));
window.addEventListener("unhandledrejection", (event) => report(event.reason));

// Only text fields would use the browser's own context menu.
document.addEventListener("contextmenu", (event) => {
  const target = event.target as HTMLElement | null;
  if (!target?.closest("input, textarea, .selectable")) event.preventDefault();
});

// Keys the web view would handle as a browser: reloading (it would lose the
// open tabs), printing, searching the page and so on.
const BROWSER_KEYS = new Set(["f3", "f5", "f7", "mod+f5", "mod+r", "mod+shift+r", "mod+p", "mod+f", "mod+g", "mod+u", "mod+j"]);
window.addEventListener(
  "keydown",
  (event) => {
    if (BROWSER_KEYS.has(eventKeys(event) ?? "")) event.preventDefault();
  },
  { capture: true },
);

createRoot(document.getElementById("root")!, {
  // React keeps these from the window: an error boundary showed them.
  onCaughtError: report,
}).render(
  <StrictMode>
    <TooltipProvider delayDuration={400}>
      <App />
    </TooltipProvider>
  </StrictMode>,
);
