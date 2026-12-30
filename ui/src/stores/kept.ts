// The tabs of last time. They come back when SondaLink starts, but connect
// only when the user says so. The web view keeps which sessions they were
// of; servers that are not saved are not kept.
import type { Session } from "@/lib/api";

import { folderShown, openFiles, useFiles } from "./files";
import { useSessions } from "./sessions";
import { useSettings } from "./settings";
import { type KeptLayout, type KeptTab, type Tab, useTabs } from "./tabs";
import { openTerminal, panelFolder, plannedSplit } from "./terminals";

const TABS_KEY = "sondalink.tabs";

type Entry = { kind: "start" } | ({ session: string } & KeptLayout);

function layoutOf(tab: Tab): KeptLayout | null {
  switch (tab.kind) {
    case "kept":
      return tab.layout;
    case "terminal":
      return {
        kind: "terminal",
        showFiles: tab.showFiles,
        direction: tab.panes.length > 1 ? (tab.direction ?? "horizontal") : plannedSplit(tab.panes[0]),
        remoteFolder: panelFolder(tab),
      };
    case "files":
      return { kind: "files", remoteFolder: folderShown(tab.remote), localFolder: folderShown(tab.local) };
    default:
      return null;
  }
}

/** The open tabs as they are kept. */
function describe(): string {
  const { tabs, active } = useTabs.getState();
  const { sessions } = useSessions.getState();
  const entries: Entry[] = [];
  let shown = -1;
  for (const tab of tabs) {
    const layout = layoutOf(tab);
    const session = "session" in tab ? tab.session : null;
    if (tab.id === active) shown = entries.length;
    if (tab.kind === "start") entries.push({ kind: "start" });
    else if (layout && session && sessions.some(({ id }) => id === session)) entries.push({ session, ...layout });
    else if (tab.id === active) shown = -1;
  }
  return JSON.stringify({ tabs: entries, active: shown });
}

const text = (value: unknown) => (typeof value === "string" ? value : "");

/** A tab from what was kept; `null` if its session is gone or the text is
 *  not one of ours. */
function readTab(entry: Record<string, unknown> | null, id: string, sessions: Session[]): Tab | null {
  if (entry?.kind === "start") return { id: "start", kind: "start" };
  const session = sessions.find((session) => session.id === entry?.session);
  if (!entry || !session) return null;
  const tab = { id, kind: "kept", title: session.name, session: session.id } as const;
  if (entry.kind === "files") {
    const { remoteFolder, localFolder } = entry;
    return { ...tab, layout: { kind: "files", remoteFolder: text(remoteFolder), localFolder: text(localFolder) } };
  }
  const direction = entry.direction === "horizontal" || entry.direction === "vertical" ? entry.direction : null;
  const remoteFolder = text(entry.remoteFolder);
  return { ...tab, layout: { kind: "terminal", showFiles: entry.showFiles !== false, direction, remoteFolder } };
}

function restore() {
  let kept: { tabs?: unknown; active?: unknown } | null = null;
  try {
    kept = JSON.parse(localStorage.getItem(TABS_KEY) ?? "null");
  } catch {
    // A broken value only loses the tabs.
  }
  if (!Array.isArray(kept?.tabs)) return;
  const { sessions } = useSessions.getState();
  const read = kept.tabs.map((entry, index) => readTab(entry, `kept-${index}`, sessions));
  const tabs = read.filter((tab, index) => tab && read.findIndex((other) => other?.id === tab.id) === index) as Tab[];
  if (!tabs.some((tab) => tab.kind === "kept")) return;
  const shown = typeof kept.active === "number" ? read[kept.active] : null;
  useTabs.setState((now) => {
    // A tab opened before the list of sessions came stays in front.
    const opened = now.tabs.filter((tab) => tab.kind !== "start");
    return {
      tabs: [...tabs, ...opened],
      active: opened.length > 0 ? now.active : (shown ?? tabs[0]).id,
    };
  });
}

let keeping = false;

/** Brings the tabs of last time back and keeps them from now on. For when
 *  the saved sessions are there. */
export function keepTabs() {
  if (keeping) return;
  keeping = true;
  const wanted = () => useSettings.getState().settings.restoreTabs;
  if (wanted()) restore();
  let last: string | null = null;
  const keep = () => {
    const now = wanted() ? describe() : null;
    if (now === last) return;
    last = now;
    try {
      if (now === null) localStorage.removeItem(TABS_KEY);
      else localStorage.setItem(TABS_KEY, now);
    } catch {
      // Not keeping them is fine.
    }
  };
  if (!wanted()) localStorage.removeItem(TABS_KEY);
  keep();
  useTabs.subscribe(keep);
  useSettings.subscribe(keep);
  useFiles.subscribe(({ panels }, before) => {
    if (panels !== before.panels) keep();
  });
  useSessions.subscribe(({ sessions }, before) => {
    if (sessions === before.sessions) return;
    // A tab that was never connected has nothing left without its session.
    const { tabs, close } = useTabs.getState();
    for (const tab of tabs) {
      if (tab.kind === "kept" && !sessions.some(({ id }) => id === tab.session)) close(tab.id);
    }
    keep();
  });
}

/** Connects a tab of last time; the new one takes its place. */
export function openKept(tab: KeptTab) {
  const { session, layout } = tab;
  const saved = useSessions.getState().sessions.find((other) => other.id === session);
  if (!saved) return;
  // The session may have become one for files only.
  if (layout.kind === "terminal" && saved.protocol === "ssh") openTerminal(saved, { tab, ...layout });
  else if (layout.kind === "files") openFiles(saved, { tab, ...layout });
  else openFiles(saved, { tab, remoteFolder: "", localFolder: "" });
}
