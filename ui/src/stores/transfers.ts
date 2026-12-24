// The queue of transfers. The Rust side keeps it and sends one summary for
// all of it, a few times a second; its lines are read only where they are
// seen.
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";

import { api, type Change, type Decision, type QueueTab, type Summary, type WorkerEvent } from "@/lib/api";

import { fileNotice, useApp } from "./app";
import { diskOf, panelOf, refreshTouched, spotOf } from "./files";
import { useTabs } from "./tabs";

const NOTHING: Summary = {
  version: 0,
  paused: false,
  unsaved: false,
  queued: 0,
  asking: 0,
  failed: 0,
  done: 0,
  connections: 0,
  connecting: false,
  totals: { files: 0, filesDone: 0, bytes: 0, bytesDone: 0 },
  speed: 0,
  moving: [],
  question: null,
  problems: [],
  touched: [],
};

/** The list takes room from the terminal, so it is opened on its own
 *  there. */
type Where = "files" | "other";

interface TransfersStore {
  summary: Summary;
  tab: QueueTab;
  open: Record<Where, boolean>;
  /** The window with the question about a taken name is shown. */
  asking: boolean;
  /** The question that was just answered. */
  answered: number | null;
  /** Lines waiting for a yes before they are taken out. */
  removing: number[] | null;
}

const OPEN_KEY = "sondalink.transfers";

function loadOpen(): Record<Where, boolean> {
  try {
    const saved = JSON.parse(localStorage.getItem(OPEN_KEY) ?? "null");
    return { files: saved?.files !== false, other: saved?.other === true };
  } catch {
    // A broken value only loses the look.
    return { files: true, other: false };
  }
}

export const useTransfers = create<TransfersStore>(() => ({
  summary: NOTHING,
  tab: "queued",
  open: loadOpen(),
  asking: false,
  answered: null,
  removing: null,
}));

const activeKind = () => {
  const { tabs, active } = useTabs.getState();
  return tabs.find((tab) => tab.id === active)?.kind;
};

export const whereOf = (kind: string | undefined): Where => (kind === "files" ? "files" : "other");

export function toggleTransfers() {
  const where = whereOf(activeKind());
  const { open } = useTransfers.getState();
  const next = { ...open, [where]: !open[where] };
  useTransfers.setState({ open: next });
  try {
    localStorage.setItem(OPEN_KEY, JSON.stringify(next));
  } catch {
    // Not keeping it is fine.
  }
}

function onSummary(summary: Summary) {
  const before = useTransfers.getState();
  let { asking } = before;
  if (!summary.question) asking = false;
  else if (!before.summary.question) {
    // Keys that are being typed must not answer anything.
    asking = activeKind() !== "terminal" && !document.querySelector('[role="dialog"], [role="alertdialog"]');
  }
  useTransfers.setState({ summary, asking });
  if (summary.touched.length > 0) refreshTouched(summary.touched);
}

/** Follows the queue as long as the window is there. */
export function listenToTransfers(): () => void {
  const listening = listen<WorkerEvent>("worker", ({ payload }) => {
    if (payload.event === "transfers") onSummary(payload);
  });
  // It may have changed before the window was there.
  void listening.then(() => api.transfers()).then(onSummary, () => {});
  return () => void listening.then((stop) => stop());
}

const run = (work: Promise<unknown>) => void work.catch((error) => useApp.setState({ notice: fileNotice(error) }));

/** The sizes a panel shows; many small files go at once. */
function sizesOf(id: string, names: string[]): (number | null)[] {
  const sizes = new Map(panelOf(id)?.listing?.entries.map(({ name, kind, size }) => [name, kind === "file" ? size : null]));
  return names.map((name) => sizes.get(name) ?? null);
}

/** Copies files of one panel into the folder of the other, or into
 *  `into` in it. */
export function sendFiles(from: string, names: string[], to: string, into: string | null = null) {
  const source = spotOf(from);
  const target = spotOf(to);
  if (!source || !target || names.length === 0) return;
  const sizes = sizesOf(from, names);
  const start = async () => {
    const folder = into === null ? target.folder : await api.folderIn(target.disk, target.folder, into);
    await api.transferFiles({ disk: source.disk, folder: source.folder, names }, sizes, target.disk, folder);
  };
  run(start());
}

/** Uploads what was dropped on the window. */
export function sendDropped(to: string, into: string | null) {
  const target = spotOf(to);
  if (target?.disk.kind !== "remote") return;
  const { disk } = target;
  const start = async () => {
    const folder = into === null ? target.folder : await api.folderIn(disk, target.folder, into);
    await api.transferDropped(disk.request, folder);
  };
  run(start());
}

const remoteSpot = (id: string) => {
  const panel = panelOf(id);
  const disk = panel && diskOf(panel);
  return panel?.listing && disk?.kind === "remote" ? { request: disk.request, folder: panel.listing.path } : null;
};

/** Downloads into a folder the user is asked for. */
export function downloadTo(id: string, names: string[]) {
  const spot = remoteSpot(id);
  if (spot && names.length > 0) run(api.downloadTo(spot.request, spot.folder, names, sizesOf(id, names)));
}

/** Uploads files or folders the user is asked for. */
export function uploadFrom(id: string, folders: boolean) {
  const spot = remoteSpot(id);
  if (spot) run(api.uploadFrom(spot.request, spot.folder, folders));
}

export const pauseTransfers = (paused: boolean) => run(api.pauseTransfers(paused));
export const changeTransfers = (ids: number[], change: Change) => {
  if (ids.length > 0) run(api.changeTransfers(ids, change));
};

/** Takes lines out of a list; asks before it cancels more than one. */
export function removeTransfers(ids: number[], tab: QueueTab) {
  if (tab === "queued" && ids.length > 1) useTransfers.setState({ removing: ids });
  else changeTransfers(ids, { kind: "remove" });
}

/** Does something with every line of a list. */
export const withAll = (tab: QueueTab, then: (ids: number[]) => void) => run(api.transferIds(tab).then(then));

export function answerTransfer(id: number, decision: Decision, forAll: boolean) {
  useTransfers.setState({ answered: id });
  run(api.answerTransfer(id, decision, forAll));
}
