// A terminal on the screen: xterm.js with its add-ons, the bytes that come
// from the server and what the user types. It lives outside of React, so it
// keeps its screen while tabs and panes move around.
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { type IMarker, type ITheme, Terminal } from "@xterm/xterm";

import { api, type TerminalSettings } from "./api";
import { commandWithKeys, eventKeys, useKeymap } from "./keymap";
import { isMac } from "./platform";

/** Colours of text are changed if they can hardly be read on their
 *  background, such as white on the light scheme. */
const CONTRAST_RATIO = 3;

/** The font of the settings, then what each system has. */
const FONTS = '"Cascadia Mono", "SF Mono", Menlo, Consolas, "DejaVu Sans Mono", "Liberation Mono", monospace';

/** A resize goes to the server when the window stopped changing this long. */
const RESIZE_DELAY = 80;

/** The command of a session is typed when the shell has been silent for
 *  `QUIET` and seems to wait for one. Typed earlier it would show up twice,
 *  above the prompt and behind it, or answer a question of the server. */
const QUIET = 250;
/** If no prompt is seen, it is typed this long after the connection. */
const PATIENCE = 10_000;
/** A question of the server puts it off, but not for longer than this: the
 *  user is at work by then. */
const LONGEST = 60_000;
/** Ends of lines that are no prompt: `Password:`, `[y/N]`, `Loading...` */
const NO_PROMPT = /[.:?…)\]]$/;

/** The longest text a server may put into the clipboard, in base64. */
const LARGEST_CLIPBOARD = 1 << 20;

const DARK: ITheme = {
  background: "#0f0f11",
  foreground: "#dcdce0",
  cursor: "#dcdce0",
  cursorAccent: "#0f0f11",
  selectionBackground: "#3a5f9e99",
  black: "#26262b",
  red: "#e5686b",
  green: "#6fbf73",
  yellow: "#d9b45b",
  blue: "#4682d9",
  magenta: "#c586d9",
  cyan: "#56b9c4",
  white: "#c9c9cf",
  brightBlack: "#7b7b85",
  brightRed: "#ff8a8a",
  brightGreen: "#93dc96",
  brightYellow: "#f2d27c",
  brightBlue: "#93bfff",
  brightMagenta: "#e0a8f0",
  brightCyan: "#83dbe4",
  brightWhite: "#ffffff",
};

const LIGHT: ITheme = {
  background: "#fcfcfc",
  foreground: "#25252b",
  cursor: "#25252b",
  cursorAccent: "#fcfcfc",
  selectionBackground: "#9cc2f799",
  black: "#25252b",
  red: "#c0262d",
  green: "#22753a",
  yellow: "#8a5d00",
  blue: "#1f5fc4",
  magenta: "#8e35a8",
  cyan: "#0b7285",
  white: "#d5d5db",
  brightBlack: "#5f5f6a",
  brightRed: "#d9383f",
  brightGreen: "#2d8d49",
  brightYellow: "#a06e00",
  brightBlue: "#2f74e0",
  brightMagenta: "#a648c2",
  brightCyan: "#12879c",
  brightWhite: "#ffffff",
};

const CONTRAST: ITheme = {
  ...DARK,
  background: "#000000",
  foreground: "#ffffff",
  cursor: "#ffff00",
  cursorAccent: "#000000",
  red: "#ff6b6b",
  green: "#5cff7a",
  yellow: "#ffe600",
  blue: "#7db4ff",
  magenta: "#ff8cff",
  cyan: "#5cf5ff",
  white: "#ffffff",
  brightBlack: "#b0b0b0",
};

const WARM: ITheme = {
  ...DARK,
  background: "#1d1a16",
  foreground: "#e6dccb",
  cursor: "#f0b35e",
  cursorAccent: "#1d1a16",
  selectionBackground: "#6b563a99",
  black: "#2c2822",
  red: "#e0705a",
  green: "#a3b566",
  yellow: "#e0ad55",
  blue: "#7fa8b8",
  magenta: "#c98fa5",
  cyan: "#86b8a0",
  white: "#d0c5b2",
};

const isDark = () => document.documentElement.classList.contains("dark");

function themeOf({ scheme }: TerminalSettings): ITheme {
  switch (scheme) {
    case "auto":
      return isDark() ? DARK : LIGHT;
    case "dark":
      return DARK;
    case "light":
      return LIGHT;
    case "contrast":
      return CONTRAST;
    case "warm":
      return WARM;
  }
}

/** Takes back what a program that was cut off may have left: another
 *  screen, mouse reports, a hidden cursor, a scroll region. */
const RESET_MODES =
  "\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[?1l\x1b>\x1b[?25h\x1b[4l\x1b[0m\x1b7\x1b[r\x1b8\r\n";

/** What the owner of a terminal hears about. */
export interface TerminalEvents {
  /** It got the keyboard. */
  focus: () => void;
  /** Enter, while there is no connection. */
  reconnect: () => void;
  /** Lines the shell would run at once are about to be pasted. */
  confirmPaste: (text: string) => void;
  /** The mouse is over a link, or not any more. */
  link: (url: string | null) => void;
  openLink: (url: string) => void;
  problem: (key: "terminal.clipboard_failed", error: unknown) => void;
  /** The shell told the folder it is in. */
  folder: (path: string) => void;
}

/** The folder in `file://host/path`, as shells report theirs. */
function reportedFolder(url: string): string | null {
  const path = /^file:\/\/[^/]*(\/.*)$/.exec(url)?.[1];
  if (!path || path.length > 4096) return null;
  try {
    return decodeURIComponent(path);
  } catch {
    // Some shells send the path as it is.
    return path;
  }
}

const views = new Set<TerminalView>();

/** Applies changed settings or another window theme to every terminal. */
export function applyTerminalSettings(settings: TerminalSettings) {
  for (const view of views) view.apply(settings);
}

export class TerminalView {
  readonly term: Terminal;
  readonly search = new SearchAddon({ highlightLimit: 1000 });
  /** The connection input goes to; `null` while there is none. */
  private request: number | null = null;
  /** The margin around it, in the colour of the terminal. */
  private readonly frame = document.createElement("div");
  private readonly element = document.createElement("div");
  private readonly fitter = new FitAddon();
  private readonly observer = new ResizeObserver(() => this.fit());
  private webgl: WebglAddon | null = null;
  private webglFailed = false;
  private resizing: number | undefined;
  private typed: { data: string; binary: boolean }[] = [];
  private sending = false;
  /** The command that waits for the shell, and since when. */
  private first: { command: string; since: number; timer: number } | null = null;
  /** The line of the last question of the server. */
  private question: IMarker | undefined;
  private settings: TerminalSettings;
  private readonly events: TerminalEvents;

  constructor(settings: TerminalSettings, events: TerminalEvents) {
    this.settings = settings;
    this.events = events;
    this.frame.className = "h-full w-full pt-1 pl-1.5";
    this.frame.style.backgroundColor = themeOf(settings).background ?? "";
    this.element.className = "h-full w-full";
    this.frame.appendChild(this.element);
    this.term = new Terminal({
      allowProposedApi: true, // for the Unicode version and decorations
      cursorBlink: true,
      minimumContrastRatio: CONTRAST_RATIO,
      fontFamily: this.fonts(),
      fontSize: settings.fontSize,
      scrollback: settings.scrollback,
      theme: themeOf(settings),
      linkHandler: {
        activate: (event, url) => this.openLink(event, url),
        hover: (_, url) => events.link(url),
        leave: () => events.link(null),
      },
    });
    this.term.loadAddon(this.fitter);
    this.term.loadAddon(this.search);
    this.term.loadAddon(new Unicode11Addon());
    this.term.unicode.activeVersion = "11";
    this.term.loadAddon(
      new WebLinksAddon((event, url) => this.openLink(event, url), {
        hover: (_, url) => events.link(url),
        leave: () => events.link(null),
      }),
    );
    this.term.onData((data) => {
      if (this.request === null) {
        if (data === "\r") events.reconnect();
        return;
      }
      this.type(data, false);
    });
    this.term.onBinary((data) => this.type(data, true));
    this.term.onResize(() => {
      window.clearTimeout(this.resizing);
      this.resizing = window.setTimeout(() => this.sendSize(), RESIZE_DELAY);
    });
    // The shortcuts of the window are not for the server. Ctrl+6 is: vim
    // changes files with it, and there is no other key for it.
    this.term.attachCustomKeyEventHandler((event) => {
      if (this.first && event.type === "keydown" && !["Control", "Shift", "Alt", "Meta"].includes(event.key)) {
        // Nothing the user types gets in front of it, but Ctrl+C is a no.
        if (event.ctrlKey && event.key.toLowerCase() === "c") this.dropFirst();
        else this.beforeUser();
      }
      const keys = eventKeys(event);
      if (!keys) return true;
      if (keys === "mod+6") {
        event.stopPropagation();
        return true;
      }
      return !commandWithKeys(useKeymap.getState().keymap, keys) && !/^mod\+[1-9]$/.test(keys);
    });
    this.term.parser.registerOscHandler(52, (data) => {
      this.serverClipboard(data);
      return true;
    });
    this.term.parser.registerOscHandler(7, (data) => {
      const path = reportedFolder(data);
      if (path) events.folder(path);
      return true;
    });
    // Everything pasted goes through `paste`, however it was asked for.
    this.element.addEventListener(
      "paste",
      (event) => {
        event.preventDefault();
        event.stopImmediatePropagation();
        this.paste(event.clipboardData?.getData("text/plain") ?? "");
      },
      true,
    );
    this.element.addEventListener("focusin", events.focus);
    // The right button belongs to a program that uses the mouse; with
    // Shift it always opens the menu.
    this.element.addEventListener("contextmenu", (event) => {
      if (this.term.modes.mouseTrackingMode === "none" || event.shiftKey) return;
      event.preventDefault();
      event.stopPropagation();
    });
    views.add(this);
  }

  /** Puts the terminal into `parent`. */
  attach(parent: HTMLElement) {
    parent.appendChild(this.frame);
    if (!this.term.element) this.term.open(this.element);
    this.observer.observe(this.element);
    this.fit();
  }

  /** Only terminals that are seen draw with the graphics card: a web view
   *  gives out few contexts for it. */
  setVisible(visible: boolean) {
    if (!visible) {
      this.webgl?.dispose();
      this.webgl = null;
    } else if (!this.webgl && !this.webglFailed && this.term.element) {
      const webgl = new WebglAddon();
      try {
        webgl.onContextLoss(() => this.withoutWebgl(webgl));
        this.term.loadAddon(webgl);
        this.webgl = webgl;
      } catch {
        this.withoutWebgl(webgl);
      }
    }
    if (visible) this.fit();
  }

  private withoutWebgl(webgl: WebglAddon) {
    // xterm.js goes on with ordinary elements.
    this.webglFailed = true;
    this.webgl = null;
    webgl.dispose();
  }

  private fonts() {
    return this.settings.font ? `"${this.settings.font}", ${FONTS}` : FONTS;
  }

  apply(settings: TerminalSettings) {
    this.settings = settings;
    this.term.options.fontFamily = this.fonts();
    this.term.options.fontSize = settings.fontSize;
    this.term.options.scrollback = settings.scrollback;
    this.term.options.theme = themeOf(settings);
    this.frame.style.backgroundColor = themeOf(settings).background ?? "";
    this.fit();
  }

  private fit() {
    // A hidden terminal has no size; it keeps the one it had.
    if (this.element.clientWidth > 0 && this.element.clientHeight > 0) this.fitter.fit();
  }

  size() {
    return { cols: this.term.cols, rows: this.term.rows };
  }

  private sendSize() {
    if (this.request !== null) api.terminalResize(this.request, this.size()).catch(() => {});
  }

  /** Shows output of connection `request`, and tells the Rust side when it
   *  is on the screen, so it never sends more than can be shown. */
  write(request: number, data: ArrayBuffer) {
    this.waitForQuiet();
    this.term.write(new Uint8Array(data), () => {
      api.terminalShown(request, data.byteLength).catch(() => {});
    });
  }

  /** The connection is open: the terminal takes input now. `command` is
   *  typed as soon as the shell waits for one. */
  connected(request: number, command: string) {
    this.request = request;
    this.sendSize();
    this.dropFirst();
    if (!command) return;
    this.first = { command, since: performance.now(), timer: 0 };
    this.waitForQuiet();
  }

  /** What the shell seems to do, from the text before the cursor. */
  private seems(): "ready" | "asking" | "busy" {
    // Shells turn this on while they read a command.
    if (this.term.modes.bracketedPasteMode) return "ready";
    const { active } = this.term.buffer;
    const line = active.getLine(active.baseY + active.cursorY)?.translateToString(true, 0, active.cursorX).trim();
    // An answer that is being typed stands behind its question.
    if (this.question?.line === active.baseY + active.cursorY) return "asking";
    if (!line) return "busy";
    if (!NO_PROMPT.test(line)) return "ready";
    this.question?.dispose();
    this.question = this.term.registerMarker(0);
    return "asking";
  }

  private waitForQuiet(wait = QUIET) {
    if (!this.first) return;
    window.clearTimeout(this.first.timer);
    this.first.timer = window.setTimeout(() => {
      if (!this.first) return;
      const waited = performance.now() - this.first.since;
      const seems = this.seems();
      if (waited > LONGEST) this.dropFirst();
      else if (seems === "ready" || (seems === "busy" && waited >= PATIENCE)) this.typeFirst();
      else this.waitForQuiet(seems === "busy" ? PATIENCE - waited : LONGEST);
    }, wait);
  }

  /** The user is about to type. That comes after the command, unless it is
   *  the answer to a question. */
  private beforeUser() {
    if (this.first && this.seems() !== "asking") this.typeFirst();
  }

  private typeFirst() {
    const command = this.first?.command;
    this.dropFirst();
    if (command) this.type(`${command}\r`, false);
  }

  private dropFirst() {
    window.clearTimeout(this.first?.timer);
    this.first = null;
    this.question?.dispose();
    this.question = undefined;
  }

  /** The connection is gone; the screen stays. */
  disconnected() {
    this.request = null;
    this.typed = [];
    this.dropFirst();
  }

  /** Makes room below what a former connection left. The screen of a
   *  program such as vim would go away with it, so its text is kept. */
  startOver() {
    const { active } = this.term.buffer;
    let left = "";
    if (active.type === "alternate") {
      const lines = Array.from({ length: this.term.rows }, (_, y) => active.getLine(y)?.translateToString(true) ?? "");
      left = "\x1b[?1049l\x1b[0m\r\n" + lines.join("\r\n").trimEnd();
    }
    this.term.write(left + RESET_MODES);
  }

  private type(data: string, binary: boolean) {
    if (this.request === null) return;
    const last = this.typed.at(-1);
    if (last?.binary === binary) last.data += data;
    else this.typed.push({ data, binary });
    void this.send();
  }

  /** Sends one piece at a time, so that nothing overtakes. */
  private async send() {
    if (this.sending) return;
    this.sending = true;
    try {
      for (let next = this.typed.shift(); next && this.request !== null; next = this.typed.shift()) {
        await api.terminalInput(this.request, next.data, next.binary);
      }
    } finally {
      this.sending = false;
    }
  }

  paste(text: string, confirmed = false) {
    // Control characters could end the paste early and be taken for typed
    // commands. They are not in text anyone means to paste.
    // eslint-disable-next-line no-control-regex
    const clean = text.replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g, "");
    if (!clean || this.request === null) return;
    if (!confirmed && /[\r\n]/.test(clean) && !this.term.modes.bracketedPasteMode) {
      this.events.confirmPaste(clean);
      return;
    }
    this.beforeUser();
    this.term.paste(clean);
    this.term.focus();
  }

  pasteClipboard() {
    api.readClipboard().then(
      (text) => this.paste(text),
      (error) => this.events.problem("terminal.clipboard_failed", error),
    );
  }

  /** Types text without running it. */
  insert(text: string) {
    this.beforeUser();
    this.type(text, false);
    this.term.focus();
  }

  copy() {
    const text = this.term.getSelection();
    if (text) this.toClipboard(text);
  }

  private toClipboard(text: string) {
    api.writeClipboard(text).catch((error) => this.events.problem("terminal.clipboard_failed", error));
  }

  /** OSC 52: a program on the server wants to set the clipboard. Reading
   *  it (`?`) is never answered. */
  private serverClipboard(data: string) {
    const base64 = data.slice(data.indexOf(";") + 1);
    if (!this.settings.serverClipboard || base64 === "?" || base64.length > LARGEST_CLIPBOARD) return;
    try {
      const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
      const text = new TextDecoder().decode(bytes);
      if (text) this.toClipboard(text);
    } catch {
      // Not base64.
    }
  }

  private openLink(event: MouseEvent, url: string) {
    if (isMac ? event.metaKey : event.ctrlKey) this.events.openLink(url);
  }

  focus() {
    this.term.focus();
  }

  dispose() {
    views.delete(this);
    window.clearTimeout(this.resizing);
    this.dropFirst();
    this.observer.disconnect();
    this.webgl?.dispose();
    this.webgl = null;
    this.term.dispose();
    this.frame.remove();
  }
}
