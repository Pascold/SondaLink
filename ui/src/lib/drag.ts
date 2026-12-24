// Dragging files between panels, onto folders and from the system into the
// window. The system's own dragging inside of a page does not work together
// with files dropped from outside, so panels follow the pointer themselves.
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { create } from "zustand";

import { isConnected } from "@/stores/connect";
import { ask, panelOf, spotOf } from "@/stores/files";
import { sendDropped, sendFiles } from "@/stores/transfers";

/** How far the pointer moves before a click becomes dragging. */
const FAR = 5;
/** How near to the edge of a list it scrolls. */
const EDGE = 24;

export interface Target {
  panel: string;
  /** A folder shown in the panel; `null` for the one it shows. */
  folder: string | null;
}

interface DragStore {
  /** The files on their way; `null` for those of the system. */
  drag: { panel: string; names: string[] } | null;
  x: number;
  y: number;
  target: Target | null;
}

export const useDrag = create<DragStore>(() => ({ drag: null, x: 0, y: 0, target: null }));

const NONE = { drag: null, target: null };

/** Where files can be dropped at this point. */
function targetAt(x: number, y: number, drag: DragStore["drag"]): Target | null {
  const under = document.elementFromPoint(x, y);
  const id = under?.closest<HTMLElement>("[data-files]")?.dataset.files;
  const folder = under?.closest<HTMLElement>("[data-folder]")?.dataset.folder ?? null;
  const panel = id === undefined ? undefined : panelOf(id);
  if (!id || !panel?.listing || (panel.remote && !isConnected(panel.remote.request))) return null;
  if (drag?.panel === id) return folder === null || drag.names.includes(folder) ? null : { panel: id, folder };
  const fromServer = drag ? !!panelOf(drag.panel)?.remote : false;
  // One side of a transfer is this computer. Drives are no folder.
  if (fromServer === !!panel.remote) return null;
  if (folder === null && panel.listing.crumbs.at(-1)?.name === "") return null;
  return { panel: id, folder };
}

const same = (a: Target | null, b: Target | null) => a?.panel === b?.panel && a?.folder === b?.folder;

function follow(x: number, y: number, drag: DragStore["drag"]) {
  const target = targetAt(x, y, drag);
  useDrag.setState((now) => ({ drag, x, y, target: same(now.target, target) ? now.target : target }));
}

/** Watches the pointer after a button went down on files. `onClick` runs
 *  if it goes up again without dragging them. */
export function startDrag(
  event: { clientX: number; clientY: number },
  panel: string,
  names: string[],
  onClick: () => void,
) {
  const { clientX, clientY } = event;
  const drag = { panel, names };
  let dragging = false;
  let scrolling = 0;
  let pointer = { x: clientX, y: clientY };
  const scroll = () => {
    const list = document.elementFromPoint(pointer.x, pointer.y)?.closest('[role="grid"]');
    const box = list?.getBoundingClientRect();
    if (list && box) {
      const by = pointer.y < box.top + EDGE ? -8 : pointer.y > box.bottom - EDGE ? 8 : 0;
      if (by) {
        list.scrollBy(0, by);
        follow(pointer.x, pointer.y, drag);
      }
    }
    scrolling = requestAnimationFrame(scroll);
  };
  const onMove = (event: PointerEvent) => {
    pointer = { x: event.clientX, y: event.clientY };
    if (!dragging) {
      if (Math.hypot(pointer.x - clientX, pointer.y - clientY) < FAR) return;
      dragging = true;
      scrolling = requestAnimationFrame(scroll);
    }
    follow(pointer.x, pointer.y, drag);
  };
  const end = () => {
    cancelAnimationFrame(scrolling);
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", end);
    window.removeEventListener("blur", end);
    window.removeEventListener("keydown", onKey, true);
    if (dragging) useDrag.setState(NONE);
  };
  const onUp = () => {
    const { target } = useDrag.getState();
    end();
    if (!dragging) return onClick();
    if (!target) return;
    if (target.panel !== panel) return sendFiles(panel, names, target.panel, target.folder);
    const spot = spotOf(panel);
    if (spot && target.folder !== null) ask({ kind: "move", spot, names, folder: target.folder });
  };
  const onKey = (event: KeyboardEvent) => {
    if (!dragging || event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    end();
  };
  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
  window.addEventListener("pointercancel", end);
  window.addEventListener("blur", end);
  window.addEventListener("keydown", onKey, true);
}

/** Takes files dragged into the window from the system. */
export function listenToDrops(): () => void {
  const listening = getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type === "leave") return useDrag.setState(NONE);
    const x = payload.position.x / window.devicePixelRatio;
    const y = payload.position.y / window.devicePixelRatio;
    if (payload.type !== "drop") return follow(x, y, null);
    const target = targetAt(x, y, null);
    useDrag.setState(NONE);
    if (target) sendDropped(target.panel, target.folder);
  });
  return () => void listening.then((stop) => stop());
}
