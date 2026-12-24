// Terminals: the panes of terminal tabs and the dialogs about them.
import { Channel } from "@tauri-apps/api/core";
import { create } from "zustand";

import { api, type FormError, type Place, type Session } from "@/lib/api";
import { TerminalView } from "@/lib/terminal";

import { useApp } from "./app";
import { connectionOf, dropConnection, newConnection, updateConnection, useConnect } from "./connect";
import { useSettings } from "./settings";
import { type Tab, useTabs } from "./tabs";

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
  closing: { count: number; quit: boolean; close: () => void } | null;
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
  const connection = connectionOf(pane.request);
  return !!connection?.outcome && "ok" in connection.outcome && !connection.ended;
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
  });
  const pane: Pane = { id, place, server, user, view, request: newConnection(server), used: false };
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
    const error = { key: String(message), args: {}, detail: "", cancelled: false, changedKey: null };
    updateConnection(request, { outcome: { error } });
  });
  // The password from an address is for the first login only.
  if (place.kind === "unsaved" && place.password) changePane(id, { place: { ...place, password: "" } });
}

function open(place: Pane["place"], session: Session) {
  const { name, host, port, user } = session;
  const pane = newPane({ place, server: { name, host, port }, user });
  useTabs.getState().add({ id: pane.id, kind: "terminal", title: name, panes: [pane.id], focused: pane.id });
  // Once it is on the screen its size is known.
  window.setTimeout(() => connect(pane.id, place));
}

export const openSession = (session: Session) => open({ kind: "saved", id: session.id }, session);

/** Opens a terminal on an address such as `me@host:22`; resolves to what is
 *  wrong with it, or `null`. */
export async function openAddress(text: string): Promise<FormError | null> {
  try {
    const { session, password } = await api.readAddress(text);
    open({ kind: "unsaved", session, password }, session);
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
  changePane(id, { request: newConnection(pane.server) });
  connect(id, pane.place);
}

/** Opens a second terminal beside pane `id`, on its connection if there is
 *  one, so nobody has to log in again. */
export function split(id: string, direction: "horizontal" | "vertical") {
  const pane = paneOf(id);
  const tab = tabOfPane(id);
  if (!pane || !tab || tab.panes.length > 1) return;
  const place: Place = isOpen(pane) ? { kind: "beside", request: pane.request } : pane.place;
  const added = newPane(pane);
  useTabs.getState().change(tab.id, { panes: [id, added.id], direction, focused: added.id });
  window.setTimeout(() => connect(added.id, place));
}

type TerminalTab = Extract<Tab, { kind: "terminal" }>;

const tabOfPane = (id: string) =>
  useTabs.getState().tabs.find((tab): tab is TerminalTab => tab.kind === "terminal" && tab.panes.includes(id));

function removePane(id: string) {
  const pane = paneOf(id);
  if (!pane) return;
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
  else useTerminals.setState({ closing: { count, quit: false, close } });
}

export function closeTab(id: string) {
  const tab = useTabs.getState().tabs.find((tab) => tab.id === id);
  if (tab?.kind !== "terminal") return useTabs.getState().close(id);
  askToClose(tab.panes, () => {
    useTabs.getState().close(id);
    tab.panes.forEach(removePane);
  });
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

// Terminals follow their connections.
useConnect.subscribe(({ connections }, before) => {
  if (connections === before.connections) return;
  for (const pane of Object.values(useTerminals.getState().panes)) {
    const now = connections[pane.request];
    const then = before.connections[pane.request];
    if (!now || now === then) continue;
    if (now.outcome && "ok" in now.outcome && !then?.outcome) {
      pane.view.connected(pane.request);
      changePane(pane.id, { used: true });
      if (activePane()?.id === pane.id) window.setTimeout(() => pane.view.focus());
    }
    if (now.ended && !then?.ended) pane.view.disconnected();
  }
});
