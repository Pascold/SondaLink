// File panels: what each one shows, where it was before, and the dialogs
// about its files. Files themselves never come here, only their names.
import { Channel } from "@tauri-apps/api/core";
import { create } from "zustand";

import {
  api,
  type Chosen,
  type Disk,
  type Entry,
  type FileError,
  type Goal,
  type Listing,
  type Place,
  type Progress,
  type Report,
  type Session,
} from "@/lib/api";
import type { Sort } from "@/lib/files";

import { useApp } from "./app";
import { dropConnection, newConnection, updateConnection, useConnect } from "./connect";
import { loadSessions, useSessions } from "./sessions";
import { type KeptTab, useTabs } from "./tabs";

/** The server of a panel, and its connection. */
export interface Remote {
  /** Where it connects to, also when it connects again. */
  place: Exclude<Place, { kind: "beside" }>;
  server: { name: string; host: string; port: number };
  user: string;
  request: number;
}

export interface Panel {
  id: string;
  /** `null` for the files of this computer. */
  remote: Remote | null;
  /** The folder on the screen; it stays while another one is read. */
  listing: Listing | null;
  /** Goes up with every folder that is read, so an older answer that
   *  comes late is not taken for the newest. */
  turn: number;
  loading: boolean;
  /** What went wrong; `missed` is the first folder, if the home folder is
   *  shown because that one could not be opened. */
  error: (FileError & { missed?: string }) | null;
  /** Folders visited, and which of them is shown. */
  history: string[];
  at: number;
  /** What to select once the folder is read. */
  select: string | null;
  /** What was just made or renamed here. */
  made: string | null;
  /** Shows the folder of the terminal whenever that changes. */
  follow: boolean;
}

/** Where a question is about. The panel may show another folder before it
 *  is answered, and nothing may happen to files of the same name there. */
export interface Spot {
  panel: string;
  disk: Disk;
  folder: string;
}

/** A question about files. */
export type FilesDialog =
  | { kind: "name"; spot: Spot; what: "folder" | "file" | "link" }
  | { kind: "rename"; spot: Spot; entry: Entry }
  | { kind: "delete"; spot: Spot; entries: Entry[]; trash: boolean }
  | { kind: "mode"; spot: Spot; entries: Entry[] }
  /** Into `folder`, which is in the same place. */
  | { kind: "move"; spot: Spot; names: string[]; folder: string }
  /** How a shell can tell its folder; for a terminal pane. */
  | { kind: "report"; pane: string };

interface FilesStore {
  panels: Record<string, Panel>;
  dialog: FilesDialog | null;
  /** The bookmarks of this computer. */
  bookmarks: string[];
  sort: Sort;
  /** Hidden files are shown. */
  hidden: boolean;
  /** New terminals have a file panel. */
  beside: boolean;
  /** The folders of both sides are compared. */
  comparing: boolean;
}

const LOOK_KEY = "sondalink.files";
const FOLDER_KEY = "sondalink.localFolder";

/** How panels look, kept by the web view. */
function loadLook(): Pick<FilesStore, "sort" | "hidden" | "beside"> {
  const look = { sort: { key: "name", descending: false } as Sort, hidden: false, beside: true };
  try {
    const saved = JSON.parse(localStorage.getItem(LOOK_KEY) ?? "null");
    const { key, descending } = saved?.sort ?? {};
    if (["name", "size", "modified", "mode"].includes(key)) look.sort = { key, descending: descending === true };
    look.hidden = saved?.hidden === true;
    look.beside = saved?.beside !== false;
  } catch {
    // A broken value only loses the look.
  }
  return look;
}

export const useFiles = create<FilesStore>(() => ({
  panels: {},
  dialog: null,
  bookmarks: [],
  comparing: false,
  ...loadLook(),
}));

export const toggleCompare = () => useFiles.setState(({ comparing }) => ({ comparing: !comparing }));

export function changeLook(change: Partial<Pick<FilesStore, "sort" | "hidden" | "beside">>) {
  useFiles.setState(change);
  const { sort, hidden, beside } = useFiles.getState();
  remember(LOOK_KEY, JSON.stringify({ sort, hidden, beside }));
}

function remember(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Not keeping it is fine.
  }
}

let lastPanel = 0;

export const panelOf = (id: string): Panel | undefined => useFiles.getState().panels[id];

export function changePanel(id: string, change: Partial<Panel>) {
  useFiles.setState(({ panels }) => (panels[id] ? { panels: { ...panels, [id]: { ...panels[id], ...change } } } : {}));
}

function newPanel(remote: Remote | null): string {
  const id = `files-${++lastPanel}`;
  const panel: Panel = {
    id,
    remote,
    listing: null,
    turn: 0,
    loading: false,
    error: null,
    history: [],
    at: -1,
    select: null,
    made: null,
    follow: false,
  };
  useFiles.setState(({ panels }) => ({ panels: { ...panels, [id]: panel } }));
  return id;
}

export function dropPanel(id: string) {
  const request = panelOf(id)?.remote?.request;
  if (request !== undefined) dropConnection(request);
  window.clearTimeout(touched.get(id));
  touched.delete(id);
  starts.delete(id);
  useFiles.setState(({ panels: { [id]: _, ...panels } }) => ({ panels }));
}

export const diskOf = ({ remote }: Panel): Disk =>
  remote ? { kind: "remote", request: remote.request } : { kind: "local" };

const asFileError = (error: unknown): FileError =>
  typeof error === "object" && error !== null && "key" in error
    ? (error as FileError)
    : { key: "files.error_other", detail: String(error), closed: false };

/** Reads a folder and shows it. The one before stays if that fails. */
async function read(id: string, folder: string, goal: Goal, history?: Pick<Panel, "history" | "at">, select?: string) {
  const panel = panelOf(id);
  if (!panel) return;
  const turn = panel.turn + 1;
  changePanel(id, { turn, loading: true, error: null });
  try {
    const listing = await api.listFiles(diskOf(panel), folder, goal);
    const now = panelOf(id);
    if (now?.turn !== turn) return;
    let { history: visited, at } = history ?? now;
    if (!history && visited[at] !== listing.path) {
      visited = [...visited.slice(0, at + 1), listing.path].slice(-100);
      at = visited.length - 1;
    }
    const made = listing.path === now.listing?.path ? now.made : null;
    changePanel(id, { listing, loading: false, history: visited, at, select: select ?? null, made });
    if (!panel.remote) remember(FOLDER_KEY, listing.path);
  } catch (error) {
    if (panelOf(id)?.turn === turn) changePanel(id, { loading: false, error: asFileError(error) });
  }
}

const folderOf = (id: string) => panelOf(id)?.listing?.path ?? "";

export const goTo = (id: string, text: string) => read(id, folderOf(id), { kind: "typed", text });
export const goInto = (id: string, name: string) => read(id, folderOf(id), { kind: "child", name });
/** Opens a path that came from the Rust side. */
export const goExact = (id: string, path: string, select?: string) =>
  read(id, path, { kind: "same" }, undefined, select);

export function refresh(id: string, select?: string) {
  const panel = panelOf(id);
  if (panel?.listing) void read(id, panel.listing.path, { kind: "same" }, panel, select);
}

/** Panels whose folder gets files, and when they are read again. */
const touched = new Map<string, number>();
/** Milliseconds between two reads of a folder that keeps changing. */
const CALM = 2000;

/** Shows files that transfers brought. While many arrive, a folder is read
 *  now and then only. */
export function refreshTouched(folders: { direction: "upload" | "download"; folder: string }[]) {
  for (const { id, remote, listing } of Object.values(useFiles.getState().panels)) {
    const here = folders.some(
      ({ direction, folder }) => (direction === "upload") === !!remote && folder === listing?.path,
    );
    if (!here || touched.has(id)) continue;
    touched.set(
      id,
      window.setTimeout(() => {
        touched.delete(id);
        const panel = panelOf(id);
        if (panel?.listing && !panel.loading && !panel.error) refresh(id);
      }, CALM),
    );
  }
}

/** One folder up, with the one left behind selected. */
export function goUp(id: string) {
  const crumbs = panelOf(id)?.listing?.crumbs ?? [];
  const parent = crumbs.at(-2);
  if (parent) void goExact(id, parent.path, crumbs.at(-1)?.name);
}

/** Back (-1) or forward (1). */
export function goThrough(id: string, by: 1 | -1) {
  const panel = panelOf(id);
  const path = panel?.history[panel.at + by];
  if (panel && path !== undefined) {
    void read(id, path, { kind: "same" }, { history: panel.history, at: panel.at + by });
  }
}

// ---- Places ----

/** A folder to open first. An `exact` one is a path that came from the Rust
 *  side, the others are as somebody typed them. */
interface First {
  folder: string;
  exact: boolean;
}

/** Folders to open once a panel is connected. */
const starts = new Map<string, First>();

/** The folder a panel shows, or will show once it is connected. */
export const folderShown = (id: string) => folderOf(id) || (starts.get(id)?.folder ?? "");

function connect(id: string, place: Place) {
  const remote = panelOf(id)?.remote;
  if (!remote) return;
  const { request } = remote;
  api.openFiles(request, place).catch((message) => {
    const error = { key: String(message), args: {}, detail: "", cancelled: false, changedKey: null, jump: null };
    updateConnection(request, { outcome: { error } });
  });
  // The password from an address is for the first login only.
  if (place.kind === "unsaved" && place.password) {
    changePanel(id, { remote: { ...remote, place: { ...place, password: "" } } });
  }
}

/** The saved session a panel or terminal belongs to, as it is now. */
export const savedSession = (place: Place): Session | undefined =>
  place.kind === "saved" ? useSessions.getState().sessions.find(({ id }) => id === place.id) : undefined;

type Login = Pick<Remote, "place" | "server" | "user">;

/** The same login with the address the saved session has now: that may
 *  have changed since it was opened. */
export function loginNow<T extends Login>(login: T): T {
  const session = savedSession(login.place);
  if (!session) return login;
  const { name, host, port, user } = session;
  return { ...login, server: { name, host, port }, user };
}

/** Both lead to the same user of the same server. */
export const sameServer = (a: Login, b: Login) =>
  a.user === b.user && a.server.host === b.server.host && a.server.port === b.server.port;

/** Opens the first folder of a panel, or the home folder if that one cannot
 *  be read, and says so. */
async function openFirst(id: string, { folder, exact }: First) {
  await (exact ? goExact(id, folder) : goTo(id, folder));
  const panel = panelOf(id);
  if (!folder || !panel?.error || panel.error.closed || panel.listing) return;
  const { error } = panel;
  await goTo(id, "");
  const now = panelOf(id);
  if (now?.listing && !now.error) changePanel(id, { error: { ...error, missed: folder } });
}

/** The folders of a tab of last time, and that tab. */
interface Kept {
  tab: KeptTab;
  remoteFolder: string;
  localFolder: string;
}

function openTab(place: Remote["place"], session: Session, folder: string, kept?: Kept) {
  const { name, host, port, user } = session;
  const server = { name, host, port };
  const remote = newPanel({ place, server, user, request: newConnection(server) });
  const local = newPanel(null);
  if (kept?.remoteFolder) starts.set(remote, { folder: kept.remoteFolder, exact: true });
  else if (folder) starts.set(remote, { folder, exact: false });
  const saved = place.kind === "saved" ? place.id : null;
  const tab = { id: remote, kind: "files", title: name, session: saved, local, remote, kept: kept?.tab } as const;
  useTabs.getState().add(tab, kept?.tab.id);
  connect(remote, place);
  void openLocal(
    local,
    kept?.localFolder ? { folder: kept.localFolder, exact: true } : { folder: session.localFolder, exact: false },
  );
}

/** The folder `first`, the one of last time, or the home folder. */
async function openLocal(id: string, first: First) {
  if (first.folder) return openFirst(id, first);
  const last = localStorage.getItem(FOLDER_KEY);
  if (last) await goExact(id, last);
  if (!panelOf(id)?.listing) await goTo(id, "");
}

/** Opens a tab with the files of a saved session. */
export const openFiles = (session: Session, kept?: Kept) =>
  openTab({ kind: "saved", id: session.id }, session, "", kept);

export const openFilesAt = (session: Session, password: string, folder: string) =>
  openTab({ kind: "unsaved", session, password }, session, folder);

/** Opens a panel on the connection of the terminal `beside`, in `folder` if
 *  it showed one last time. */
export function openBeside(remote: Omit<Remote, "request">, beside: number, folder = ""): string {
  const id = newPanel({ ...remote, request: newConnection(remote.server) });
  if (folder) starts.set(id, { folder, exact: true });
  connect(id, { kind: "beside", request: beside });
  return id;
}

/** Connects a panel again, on the connection of the terminal `beside` if
 *  there is one. */
export function reconnectFiles(id: string, beside?: Remote) {
  const panel = panelOf(id);
  if (!panel?.remote) return;
  dropConnection(panel.remote.request);
  const { place, server, user } = beside ?? loginNow(panel.remote);
  const remote = { place, server, user, request: newConnection(server) };
  // What another server showed says nothing about this one.
  const moved = { listing: null, turn: panel.turn + 1, loading: false, history: [], at: -1, select: null, made: null };
  changePanel(id, { remote, error: null, ...(sameServer(panel.remote, remote) ? {} : moved) });
  connect(id, beside ? { kind: "beside", request: beside.request } : place);
}

// Panels show a folder as soon as they are connected.
useConnect.subscribe(({ connections }, before) => {
  if (connections === before.connections) return;
  for (const { id, remote, listing } of Object.values(useFiles.getState().panels)) {
    if (!remote) continue;
    const now = connections[remote.request];
    const then = before.connections[remote.request];
    if (now?.outcome && "ok" in now.outcome && !then?.outcome) {
      // Also after it was lost, where it was before.
      if (listing) refresh(id);
      else {
        const folder = savedSession(remote.place)?.remoteFolder ?? "";
        void openFirst(id, starts.get(id) ?? { folder, exact: false });
      }
      starts.delete(id);
    }
  }
});

// ---- Bookmarks ----

export function loadBookmarks() {
  api.bookmarks().then(
    (bookmarks) => useFiles.setState({ bookmarks }),
    () => {},
  );
}

/** The saved session of a panel; `null` for this computer. A server that
 *  is not saved has nowhere to keep bookmarks. */
export function bookmarkOwner({ remote }: Panel): string | null | undefined {
  if (!remote) return null;
  return remote.place.kind === "saved" ? remote.place.id : undefined;
}

export function saveBookmarks(owner: string | null, bookmarks: string[]) {
  if (owner === null) useFiles.setState({ bookmarks });
  else {
    useSessions.setState(({ sessions }) => ({
      sessions: sessions.map((session) => (session.id === owner ? { ...session, bookmarks } : session)),
    }));
  }
  api.saveBookmarks(owner, bookmarks).catch((error) => {
    useApp.setState({ notice: { text: String(error) } });
    if (owner === null) loadBookmarks();
    else loadSessions();
  });
}

// ---- Work on files ----

let lastJob = 0;

/** The folder a panel shows now. */
export function spotOf(id: string): Spot | null {
  const panel = panelOf(id);
  return panel?.listing ? { panel: id, disk: diskOf(panel), folder: panel.listing.path } : null;
}

export function ask(dialog: FilesDialog) {
  useFiles.setState({ dialog });
}

/** Reads the folder again if the panel still shows it; `made` is what is
 *  new there. */
export function changed({ panel, folder }: Spot, made?: string) {
  if (folderOf(panel) !== folder) return;
  if (made !== undefined) changePanel(panel, { made });
  refresh(panel, made);
}

export interface Work {
  stop: () => void;
  done: Promise<Report | FileError>;
}

/** Starts long work on files. */
export function startJob(
  { disk, folder }: Spot,
  entries: Entry[],
  work: (job: number, chosen: Chosen, progress: Channel<Progress>) => Promise<Report>,
  onProgress: (progress: Progress) => void,
): Work {
  const job = ++lastJob;
  const progress = new Channel<Progress>();
  progress.onmessage = onProgress;
  const names = entries.map((entry) => entry.name);
  return {
    stop: () => void api.stopJob(job).catch(() => {}),
    done: work(job, { disk, folder, names }, progress).catch(asFileError),
  };
}

/** Does something quick; `select` is what the panel selects then.
 *  Resolves to what went wrong, or `null`. */
export async function change(spot: Spot, select: string, work: Promise<void>): Promise<FileError | null> {
  try {
    await work;
  } catch (error) {
    return asFileError(error);
  }
  changed(spot, select);
  return null;
}
