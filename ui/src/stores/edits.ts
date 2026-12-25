// Files of servers that are open in other programs. The Rust side keeps
// them and sends the whole list whenever something in it changed.
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";

import { api, type EditChoice, type Edited, type WorkerEvent } from "@/lib/api";

import { fileNotice, useApp } from "./app";
import { diskOf, panelOf, refreshTouched } from "./files";
import { activeTab } from "./tabs";

interface EditsStore {
  list: Edited[];
  /** The window with all of them is open. */
  shown: boolean;
  /** The one the window asks about. */
  asking: number | null;
}

export const useEdits = create<EditsStore>(() => ({ list: [], shown: false, asking: null }));

/** Only the user can go on with it. */
export const needsUser = ({ state }: Edited) =>
  state === "changed" || state === "clash" || state === "notSent" || state === "notOpened";

/** It has something the server does not have. */
export const isUnsent = ({ state }: Edited) =>
  state === "changed" || state === "clash" || state === "notSent" || state === "kept" || state === "sending";

/** What was asked before is not asked again until it is saved again. */
const reason = ({ id, state, change }: Edited) => `${id}/${change}/${state}`;

function onList(list: Edited[]) {
  const before = useEdits.getState();
  const asked = new Set(before.list.map(reason));
  let { asking } = before;
  const current = list.find(({ id }) => id === asking);
  // While it is sent the window waits for what comes of it.
  if (!current || !(needsUser(current) || current.state === "sending")) asking = null;
  if (asking === null) {
    const next = list.find((edit) => needsUser(edit) && !asked.has(reason(edit)));
    // The user mostly comes back from the other program. Keys that are
    // being typed here must not answer anything.
    const typing = document.hasFocus() && activeTab()?.kind === "terminal";
    const busy = document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;
    if (next && !typing && !busy) asking = next.id;
  }
  useEdits.setState({ list, asking });
  // The panel shows the new size and date.
  const sent = list.filter(({ id, state }) => {
    return state === "open" && before.list.some((old) => old.id === id && old.state === "sending");
  });
  if (sent.length > 0) refreshTouched(sent.map(({ folder }) => ({ direction: "upload" as const, folder })));
}

/** Follows them as long as the window is there. */
export function listenToEdits(): () => void {
  const listening = listen<WorkerEvent>("worker", ({ payload }) => {
    if (payload.event === "edits") onList(payload.list);
  });
  void listening.then(() => api.edits()).then(onList, () => {});
  return () => void listening.then((stop) => stop());
}

const run = (work: Promise<unknown>) => void work.catch((error) => useApp.setState({ notice: fileNotice(error) }));

/** Opens a file of a server panel in its program. */
export function editFile(panel: string, name: string) {
  const shown = panelOf(panel);
  const disk = shown && diskOf(shown);
  if (shown?.listing && disk?.kind === "remote") run(api.editFile(disk.request, shown.listing.path, name));
}

export const showEdit = (id: number) => run(api.showEdit(id));
export const revealEdit = (id: number) => run(api.revealEdit(id));
export const askEdit = (id: number) => run(api.askEdit(id));

/** Sends it; from the list, the window with the questions takes over. */
export function sendEdit(id: number, choice: EditChoice | null, always: boolean) {
  useEdits.setState({ asking: id, shown: false });
  run(api.sendEdit(id, choice, always));
}

/** Resolves to false if there are changes that were not sent. */
export async function closeEdit(id: number, discard: boolean): Promise<boolean> {
  try {
    return await api.closeEdit(id, discard);
  } catch (error) {
    useApp.setState({ notice: fileNotice(error) });
    return true;
  }
}
