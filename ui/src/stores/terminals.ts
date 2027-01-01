// Terminals: the panes of terminal tabs and the dialogs about them.
import { Channel } from "@tauri-apps/api/core";
import { create } from "zustand";

import { api, type FormError, type Place, type Session } from "@/lib/api";
import { TerminalView } from "@/lib/terminal";

import { useApp } from "./app";
import { connectionOf, dropConnection, isConnected, newConnection, updateConnection, useConnect } from "./connect";
import {
  changeLook,
  changePanel,
  dropPanel,
  folderShown,
  goExact,
  loginNow,
  openBeside,
  openFiles,
  openFilesAt,
  panelOf,
  reconnectFiles,
  sameServer,
  savedSession,
  useFiles,
} from "./files";
import { useSessions } from "./sessions";
import { useSettings } from "./settings";
import { type KeptTab, type PageKind, type Tab, useTabs } from "./tabs";

export interface Pane {
  id: string;
  /** Where it connects to, also when it connects again. */
  place: Exclude<Place, { kind: "beside" }>;
  server: { name: string; host: string; port: number };
  user: string;
  view: TerminalView;
  /** Its connection, the last one if it has ended. */
  request: number;
  /** It was connected before: there is something on the screen. */
  used: boolean;
  /** The folder its shell told last. */
  folder: string | null;
}

interface TerminalsStore {
  panes: Record<string, Pane>;
  /** The pane whose search bar is open. */
  searching: string | null;
  /** Lines that wait for a yes. */
  pasting: { pane: string; text: string } | null;
  /** A link the mouse is over. */
  link: { pane: string; url: string } | null;
  /** Open connections about to be closed, and what does it. */
  closing: {
    count: number;
    transfers: number;
    tunnels: number;
    edits: number;
    quit: boolean;
    close: () => void;
  } | null;
}

export const useTerminals = create<TerminalsStore>(() => ({
  panes: {},
  searching: null,
  pasting: null,
  link: null,
  closing: null,
}));

let lastPane = 0;

const paneOf = (id: string): Pane | undefined => useTerminals.getState().panes[id];

function changePane(id: string, change: Partial<Pane>) {
  useTerminals.setState(({ panes }) => (panes[id] ? { panes: { ...panes, [id]: { ...panes[id], ...change } } } : {}));
}

/** The connection is there and the shell runs. */
export function isOpen(pane: Pane): boolean {
  return isConnected(pane.request);
}

function newPane({ place, server, user }: Pick<Pane, "place" | "server" | "user">): Pane {
  const id = `terminal-${++lastPane}`;
  const view = new TerminalView(useSettings.getState().settings.terminal, {
    focus: () => useTabs.getState().focusPane(id),
    reconnect: () => reconnect(id),
    confirmPaste: (text) => useTerminals.setState({ pasting: { pane: id, text } }),
    link: (url) => useTerminals.setState({ link: url === null ? null : { pane: id, url } }),
    openLink: (url) => api.openLink(url).catch((error) => problem("terminal.link_failed", error)),
    problem,
    folder: (folder) => {
      changePane(id, { folder });
      const tab = tabOfPane(id);
      const files = tab?.files === undefined ? undefined : panelOf(tab.files);
      if (files?.follow && tab?.focused === id) void goExact(files.id, folder);
    },
  });
  const pane: Pane = { id, place, server, user, view, request: newConnection(server), used: false, folder: null };
  useTerminals.setState(({ panes }) => ({ panes: { ...panes, [id]: pane } }));
  return pane;
}

function problem(key: string, error: unknown) {
  useApp.setState({ notice: { key, args: { error: String(error) } } });
}

function connect(id: string, place: Place) {
  const pane = paneOf(id);
  if (!pane) return;
  const { request, view } = pane;
  const output = new Channel<ArrayBuffer>();
  output.onmessage = (data) => view.write(request, data);
  api.openTerminal(request, place, view.size(), output).catch((message) => {
    const error = { key: String(message), args: {}, detail: "", cancelled: false, changedKey: null, jump: null };
    updateConnection(request, { outcome: { error } });
  });
  // The password from an address is for the first login only.
  if (place.kind === "unsaved" && place.password) changePane(id, { place: { ...place, password: "" } });
}

/** Terminals that get a second one beside them once they are connected, so
 *  that both share one login. */
const splits = new Map<string, "horizontal" | "vertical">();

export const plannedSplit = (pane: string) => splits.get(pane) ?? null;

/** How a tab of last time looked, and that tab. */
interface Kept {
  tab: KeptTab;
  showFiles: boolean;
  direction: "horizontal" | "vertical" | null;
}

function open(place: Pane["place"], session: Session, kept?: Kept) {
  const { name, host, port, user } = session;
  const pane = newPane({ place, server: { name, host, port }, user });
  if (kept?.direction) splits.set(pane.id, kept.direction);
  const tab: Tab = {
    id: pane.id,
    kind: "terminal",
    title: name,
    session: place.kind === "saved" ? place.id : null,
    panes: [pane.id],
    focused: pane.id,
    showFiles: kept?.showFiles ?? useFiles.getState().beside,
    kept: kept?.tab,
  };
  useTabs.getState().add(tab, kept?.tab.id);
  // Once it is on the screen its size is known.
  window.setTimeout(() => connect(pane.id, place));
}

/** Opens a terminal of a saved session. */
export const openTerminal = (session: Session, kept?: Kept) => open({ kind: "saved", id: session.id }, session, kept);

/** Connects a saved session: a terminal, or the files where there is none. */
export const openSession = (session: Session) =>
  session.protocol === "ssh" ? openTerminal(session) : openFiles(session);

/** Opens a terminal on an address such as `me@host:22`, or the files for
 *  `sftp://me@host/folder` and FTP; resolves to what is wrong with it, or `null`. */
export async function openAddress(text: string): Promise<FormError | null> {
  try {
    const { session, password, files, folder } = await api.readAddress(text);
    if (files) openFilesAt(session, password, folder);
    else open({ kind: "unsaved", session, password }, session);
    return null;
  } catch (error) {
    return error as FormError;
  }
}

/** Connects a pane again; its screen stays. */
export function reconnect(id: string) {
  const pane = paneOf(id);
  const connection = pane && connectionOf(pane.request);
  // Not while it is open or still trying.
  if (!pane || (connection && !connection.ended && !(connection.outcome && "error" in connection.outcome))) return;
  dropConnection(pane.request);
  if (pane.used) pane.view.startOver();
  const { server, user } = loginNow(pane);
  changePane(id, { server, user, request: newConnection(server), folder: null });
  connect(id, pane.place);
}

/** Opens a second terminal beside pane `id`, on its connection if there is
 *  one, so nobody has to log in again. */
export function split(id: string, direction: "horizontal" | "vertical") {
  const pane = paneOf(id);
  const tab = tabOfPane(id);
  if (!pane || !tab || tab.panes.length > 1) return;
  const open = isOpen(pane);
  const place: Place = open ? { kind: "beside", request: pane.request } : pane.place;
  const added = newPane(open ? pane : loginNow(pane));
  useTabs.getState().change(tab.id, { panes: [id, added.id], direction, focused: added.id });
  window.setTimeout(() => connect(added.id, place));
}

type TerminalTab = Extract<Tab, { kind: "terminal" }>;

const tabOfPane = (id: string) =>
  useTabs.getState().tabs.find((tab): tab is TerminalTab => tab.kind === "terminal" && tab.panes.includes(id));

function removePane(id: string) {
  const pane = paneOf(id);
  if (!pane) return;
  splits.delete(id);
  dropConnection(pane.request);
  useTerminals.setState(({ panes: { [id]: _, ...panes }, searching, pasting, link }) => ({
    panes,
    searching: searching === id ? null : searching,
    pasting: pasting?.pane === id ? null : pasting,
    link: link?.pane === id ? null : link,
  }));
  pane.view.dispose();
}

/** Does `close`, after a question if that ends open connections. */
function askToClose(panes: string[], close: () => void) {
  const count = panes.filter((id) => {
    const pane = paneOf(id);
    return pane && isOpen(pane);
  }).length;
  if (count === 0) close();
  else useTerminals.setState({ closing: { count, transfers: 0, tunnels: 0, edits: 0, quit: false, close } });
}

export function closeTab(id: string) {
  const tab = useTabs.getState().tabs.find((tab) => tab.id === id);
  if (tab?.kind === "files") [tab.local, tab.remote].forEach(dropPanel);
  if (tab?.kind !== "terminal") return useTabs.getState().close(id);
  askToClose(tab.panes, () => {
    // The panel may have been opened while the question was there.
    const files = tabOfPane(tab.panes[0])?.files;
    useTabs.getState().close(id);
    tab.panes.forEach(removePane);
    if (files !== undefined) dropPanel(files);
  });
}

/** Stops connecting `tab`. One of last time waits for a click again, any
 *  other is closed. */
export function giveUp(tab: Exclude<Tab, { kind: PageKind | "kept" }>) {
  const known = tab.kind === "files" ? !!panelOf(tab.remote)?.listing : tab.panes.length > 1 || paneOf(tab.panes[0])?.used;
  if (!tab.kept || known) return closeTab(tab.id);
  // The session may have got another name meanwhile.
  useTabs.getState().add({ ...tab.kept, title: tab.title }, tab.id);
  if (tab.kind === "files") [tab.local, tab.remote].forEach(dropPanel);
  else tab.panes.forEach(removePane);
}

export function closePane(id: string) {
  const tab = tabOfPane(id);
  if (!tab) return;
  if (tab.panes.length === 1) return closeTab(tab.id);
  askToClose([id], () => {
    const panes = tab.panes.filter((other) => other !== id);
    useTabs.getState().change(tab.id, { panes, focused: panes[0] });
    removePane(id);
  });
}

/** The pane with the keyboard, or that had it last, of the tab that is
 *  shown. */
export function activePane(): Pane | undefined {
  const { tabs, active } = useTabs.getState();
  const tab = tabs.find((tab) => tab.id === active);
  return tab?.kind === "terminal" ? paneOf(tab.focused) : undefined;
}

export function focusOtherPane() {
  const { tabs, active } = useTabs.getState();
  const tab = tabs.find((tab) => tab.id === active);
  if (tab?.kind !== "terminal") return;
  const other = tab.panes.find((id) => id !== tab.focused);
  if (other) paneOf(other)?.view.focus();
}

/** The folder of the panel beside the terminals: the one it shows, or the
 *  one of last time as long as it was not opened. */
export function panelFolder({ files, kept }: TerminalTab): string {
  const last = kept?.layout.kind === "terminal" ? kept.layout.remoteFolder : "";
  return (files !== undefined && folderShown(files)) || last;
}

/** Opens the file panel of a tab on the connection of `pane`, or connects
 *  it again. It never stays on another server than the one `pane` has now. */
function connectBeside(tab: TerminalTab, pane: Pane) {
  if (!tab.showFiles) return;
  const files = tab.files === undefined ? undefined : panelOf(tab.files);
  if (!files) {
    const { place, server, user } = pane;
    useTabs.getState().change(tab.id, { files: openBeside({ place, server, user }, pane.request, panelFolder(tab)) });
  } else if (files.remote && !(isConnected(files.remote.request) && sameServer(files.remote, pane))) {
    reconnectFiles(files.id, pane);
  }
}

/** Shows or hides the file panel beside the terminals of a tab. New tabs
 *  do the same. */
export function toggleFiles(id?: string) {
  const { tabs, active, change } = useTabs.getState();
  const tab = tabs.find((tab) => tab.id === (id ?? active));
  if (tab?.kind !== "terminal") return;
  const showFiles = !tab.showFiles;
  change(tab.id, { showFiles });
  changeLook({ beside: showFiles });
  const pane = tab.panes.map(paneOf).find((pane) => pane && isOpen(pane));
  if (pane) connectBeside({ ...tab, showFiles }, pane);
  if (!showFiles) paneOf(tab.focused)?.view.focus();
}

// Tabs have the names of their sessions, also after those change.
useSessions.subscribe(({ sessions }, before) => {
  if (sessions === before.sessions) return;
  for (const { id, name } of sessions) {
    if (before.sessions.find((session) => session.id === id)?.name === name) continue;
    useTabs.getState().rename(id, name);
    for (const { id: pane, place, server } of Object.values(useTerminals.getState().panes)) {
      if (place.kind === "saved" && place.id === id) changePane(pane, { server: { ...server, name } });
    }
    for (const { id: panel, remote } of Object.values(useFiles.getState().panels)) {
      if (remote?.place.kind !== "saved" || remote.place.id !== id) continue;
      changePanel(panel, { remote: { ...remote, server: { ...remote.server, name } } });
    }
  }
});

// Terminals follow their connections.
useConnect.subscribe(({ connections }, before) => {
  if (connections === before.connections) return;
  for (const pane of Object.values(useTerminals.getState().panes)) {
    const now = connections[pane.request];
    const then = before.connections[pane.request];
    if (!now || now === then) continue;
    if (now.outcome && "ok" in now.outcome && !then?.outcome) {
      pane.view.connected(pane.request, savedSession(pane.place)?.command ?? "");
      changePane(pane.id, { used: true });
      const tab = tabOfPane(pane.id);
      if (tab) connectBeside(tab, pane);
      if (activePane()?.id === pane.id) window.setTimeout(() => pane.view.focus());
      const direction = splits.get(pane.id);
      splits.delete(pane.id);
      if (direction) window.setTimeout(() => split(pane.id, direction));
    }
    if (now.ended && !then?.ended) pane.view.disconnected();
  }
});
