// Keyboard shortcuts: the commands that have one, their default keys and
// the keys the user chose instead. Keys are written like "mod+shift+t":
// `mod` is Ctrl on Windows and Linux and Cmd on macOS, then `alt` and
// `shift`, then the key as `KeyboardEvent.key` names it, in lower case
// ("t", "f9", "enter", "pagedown", ",").
import { create } from "zustand";

import { isMac } from "./platform";

/** Defaults. Ctrl with a letter alone belongs to the programs in a
 *  terminal (Ctrl+W deletes a word, Ctrl+B is tmux), so the window takes
 *  Ctrl+Shift, as other terminals do. The name of a command is the text
 *  `shortcuts.<id with "_" for ".">`. */
export const COMMANDS = [
  { id: "session.new", keys: "mod+shift+n" },
  { id: "tab.new", keys: "mod+shift+t" },
  { id: "tab.close", keys: "mod+shift+w" },
  { id: "tab.next", keys: "mod+tab" },
  { id: "tab.previous", keys: "mod+shift+tab" },
  { id: "terminal.copy", keys: "mod+shift+c" },
  { id: "terminal.paste", keys: "mod+shift+v" },
  { id: "terminal.search", keys: "mod+shift+f" },
  { id: "terminal.split", keys: "mod+shift+d" },
  { id: "terminal.other", keys: "mod+shift+o" },
  { id: "snippets.open", keys: "mod+shift+s" },
  { id: "files.toggle", keys: "mod+shift+e" },
  { id: "files.compare", keys: "mod+shift+k" },
  { id: "edits.open", keys: "" },
  { id: "transfers.toggle", keys: "mod+shift+j" },
  { id: "transfers.pause", keys: "" },
  { id: "tunnels.open", keys: "mod+shift+u" },
  { id: "sidebar.toggle", keys: "mod+shift+b" },
  { id: "settings.open", keys: "mod+," },
  { id: "log.open", keys: "" },
  { id: "app.quit", keys: "mod+shift+q" },
] as const;

export type CommandId = (typeof COMMANDS)[number]["id"];

/** The keys of each command. */
export type Keymap = Record<CommandId, string>;

export const DEFAULT_KEYMAP = Object.fromEntries(COMMANDS.map((c) => [c.id, c.keys])) as Keymap;

/** The text key of a command's name. */
export const commandLabelKey = (id: CommandId) => `shortcuts.${id.replace(/\./g, "_")}`;

/** The keymap with the changes of the settings; unknown ids are left out. */
export function keymapOf(changes: Record<string, string>): Keymap {
  const keymap = { ...DEFAULT_KEYMAP };
  for (const { id } of COMMANDS) {
    if (Object.hasOwn(changes, id)) keymap[id] = changes[id];
  }
  return keymap;
}

/** Only what differs from the defaults goes into the settings. */
export function keymapChanges(keymap: Keymap): Record<string, string> {
  return Object.fromEntries(Object.entries(keymap).filter(([id, keys]) => DEFAULT_KEYMAP[id as CommandId] !== keys));
}

const MODIFIER_KEYS = new Set([
  "control",
  "shift",
  "alt",
  "meta",
  "altgraph",
  "os",
  "capslock",
  "numlock",
  "dead",
  "unidentified",
  "process",
]);

/** The keys of a key press, or `null` for a modifier alone or Ctrl on
 *  macOS (which is not the command key there). */
export function eventKeys(event: KeyboardEvent): string | null {
  let key = event.key.toLowerCase();
  if (MODIFIER_KEYS.has(key)) return null;
  // Shift changes digits into signs; the digit is the key.
  if (/^Digit\d$/.test(event.code)) key = event.code.slice(5);
  else if (key === " ") key = "space";
  const command = isMac ? event.metaKey : event.ctrlKey;
  if (isMac ? event.ctrlKey : event.metaKey) return null;
  // AltGr on Windows is Ctrl+Alt and types a letter: not a shortcut.
  if (event.getModifierState("AltGraph")) return null;
  return [command && "mod", event.altKey && "alt", event.shiftKey && "shift", key].filter(Boolean).join("+");
}

const KEY_NAMES: Record<string, string> = {
  enter: "Enter",
  escape: "Esc",
  tab: "Tab",
  space: "Space",
  pageup: "PageUp",
  pagedown: "PageDown",
  home: "Home",
  end: "End",
  insert: "Ins",
  delete: "Del",
  backspace: "Backspace",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
};

/** "Ctrl+Shift+T" on Windows and Linux, "⌘⇧T" on macOS; "" for none. */
export function keysLabel(keys: string): string {
  if (!keys) return "";
  const parts = keys.split("+");
  // A "+" key splits into two empty parts.
  let key = parts.pop() ?? "";
  if (key === "" && keys.endsWith("+")) {
    parts.pop();
    key = "+";
  }
  const name = KEY_NAMES[key] ?? (key.length === 1 ? key.toUpperCase() : key.replace(/^f(\d+)$/, "F$1"));
  if (isMac) {
    const symbols: Record<string, string> = { mod: "⌘", alt: "⌥", shift: "⇧" };
    return parts.map((p) => symbols[p] ?? p).join("") + name;
  }
  const names: Record<string, string> = { mod: "Ctrl", alt: "Alt", shift: "Shift" };
  return [...parts.map((p) => names[p] ?? p), name].join("+");
}

/** True for keys that would stop typing if they were a shortcut: letters
 *  and signs without Ctrl or Alt. */
export function stopsTyping(keys: string): boolean {
  if (/^(mod|alt)\+/.test(keys)) return false;
  return !/^(shift\+)?(f\d+|pageup|pagedown|insert)$/.test(keys);
}

/** Keys that text fields and the tabs keep. */
const RESERVED = new Set([
  ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => `mod+${n}`),
  "mod+a",
  "mod+c",
  "mod+x",
  "mod+v",
  "mod+z",
  "mod+y",
  "mod+shift+z",
]);

export const isReserved = (keys: string) => RESERVED.has(keys);

/** The command that has `keys`, other than `except`. */
export function commandWithKeys(keymap: Keymap, keys: string, except?: CommandId): CommandId | null {
  if (!keys) return null;
  return COMMANDS.find(({ id }) => id !== except && keymap[id] === keys)?.id ?? null;
}

interface KeymapStore {
  keymap: Keymap;
  set: (keymap: Keymap) => void;
}

/** The keymap in use; the settings set it. */
export const useKeymap = create<KeymapStore>((set) => ({
  keymap: DEFAULT_KEYMAP,
  set: (keymap) => set({ keymap }),
}));

/** "Name (Ctrl+Shift+T)", or the name alone without a shortcut. */
export function withKeys(name: string, label: string): string {
  return label ? `${name} (${label})` : name;
}

/** The labels of the keys of all commands, kept up to date:
 *  `keys("tab.close")`. */
export function useKeysLabels(): (id: CommandId) => string {
  const keymap = useKeymap((s) => s.keymap);
  return (id) => keysLabel(keymap[id]);
}
