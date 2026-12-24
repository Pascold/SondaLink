import { useEffect, useRef } from "react";

import { type CommandId, commandWithKeys, eventKeys, useKeymap } from "@/lib/keymap";

/** What the commands of the keymap do. */
export type Shortcuts = Record<CommandId, () => void>;

/** Handles the window-wide shortcuts, by the keymap of the settings, and
 *  Ctrl+1 to Ctrl+9 with `chooseTab`. */
export function useShortcuts(shortcuts: Shortcuts, chooseTab: (digit: number) => void) {
  const current = useRef({ shortcuts, chooseTab });
  useEffect(() => {
    current.current = { shortcuts, chooseTab };
  });
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const keys = eventKeys(event);
      if (!keys) return;
      const command = commandWithKeys(useKeymap.getState().keymap, keys);
      const digit = /^mod\+([1-9])$/.exec(keys)?.[1];
      if (!command && !digit) return;
      event.preventDefault();
      // An open dialog comes first: nothing changes behind it.
      if (document.querySelector('[role="dialog"], [role="alertdialog"]') && command !== "app.quit") return;
      if (command) current.current.shortcuts[command]();
      else current.current.chooseTab(Number(digit));
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
