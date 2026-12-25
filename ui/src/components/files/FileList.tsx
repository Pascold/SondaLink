import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowDown,
  ArrowUp,
  CirclePlus,
  ClockArrowDown,
  ClockArrowUp,
  Diff,
  File,
  FileCog,
  FileSymlink,
  Folder,
  FolderSymlink,
  type LucideIcon,
} from "lucide-react";
import { type KeyboardEvent, type MouseEvent, type Ref, useEffect, useImperativeHandle, useRef } from "react";

import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import type { Entry, Listing } from "@/lib/api";
import { dateText, type Difference, isFolder, modeText, shownName, sizeText, type SortKey } from "@/lib/files";
import { startDrag, useDrag } from "@/lib/drag";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { ask, changeLook, goInto, goThrough, goUp, type Panel, refresh, spotOf, useFiles } from "@/stores/files";

const ROW = 24;
/** Letters typed within this time belong to one name. */
const TYPING = 800;

export interface Selection {
  /** The folder it is in. */
  path: string;
  names: ReadonlySet<string>;
  /** The entry the keyboard is on. */
  cursor: string | null;
  /** Where a range starts. */
  anchor: string | null;
}

export const NOTHING: Selection = { path: "", names: new Set(), cursor: null, anchor: null };

export interface FileListHandle {
  focus: () => void;
}

interface Props {
  ref: Ref<FileListHandle>;
  panel: Panel;
  listing: Listing;
  /** What is shown, in order. */
  entries: Entry[];
  chosen: Entry[];
  selection: Selection;
  onSelect: (selection: Selection) => void;
  /** The server is there and answers. */
  active: boolean;
  onFilter: () => void;
  /** Copies what is chosen to the other side. */
  onTransfer?: () => void;
  transferLabel: string;
  /** Opening a file copies it. */
  openTransfers: boolean;
  /** Opens a file in another program; only for those of servers. */
  onEdit?: (name: string) => void;
  /** What is not the same on the other side, if that is compared. */
  differences: ReadonlyMap<string, Difference> | null;
}

const DIFFERENCES: Record<Difference, { icon: LucideIcon; look: string }> = {
  only: { icon: CirclePlus, look: "text-success" },
  newer: { icon: ClockArrowUp, look: "text-primary" },
  older: { icon: ClockArrowDown, look: "text-warning" },
  size: { icon: Diff, look: "text-warning" },
  kind: { icon: Diff, look: "text-destructive" },
};

/** The columns; the narrow panel beside a terminal shows fewer. */
const COLUMNS: { key: SortKey; look: string }[] = [
  { key: "name", look: "min-w-0 flex-1" },
  { key: "size", look: "hidden w-18 shrink-0 text-right @3xs:block" },
  { key: "modified", look: "hidden w-30 shrink-0 @sm:block" },
  { key: "mode", look: "hidden w-20 shrink-0 @lg:block" },
];
const [NAME, SIZE, MODIFIED, MODE] = COLUMNS.map((column) => column.look);

/** The entries of a folder. Only the rows that are seen exist. */
export function FileList({
  ref,
  panel,
  listing,
  entries,
  chosen,
  selection,
  onSelect,
  active,
  onFilter,
  onTransfer,
  transferLabel,
  openTransfers,
  onEdit,
  differences,
}: Props) {
  const { t, language } = useI18n();
  const { id, select } = panel;
  const { path, capabilities } = listing;
  const sort = useFiles((s) => s.sort);
  const dropOn = useDrag((s) => (s.target?.panel === id ? s.target.folder : null));
  const scroller = useRef<HTMLDivElement>(null);
  const typing = useRef({ text: "", at: 0 });
  const rows = useVirtualizer({
    count: entries.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW,
    overscan: 12,
  });
  useImperativeHandle(ref, () => ({ focus: () => scroller.current?.focus() }));

  const at = entries.findIndex((entry) => entry.name === selection.cursor);
  const only = (name: string | null): Selection => ({
    path,
    names: new Set(name === null ? [] : [name]),
    cursor: name,
    anchor: name,
  });

  // Another folder starts without a selection; the same one keeps what is
  // still there. What was just made or left behind is selected.
  useEffect(() => {
    const index = select === null ? -1 : entries.findIndex((entry) => entry.name === select);
    if (index >= 0) {
      onSelect(only(select));
      rows.scrollToIndex(index);
    } else if (selection.path !== path) {
      onSelect({ ...NOTHING, path });
      rows.scrollToOffset(0);
    } else {
      const there = new Set(listing.entries.map((entry) => entry.name));
      onSelect({ ...selection, names: new Set([...selection.names].filter((name) => there.has(name))) });
    }
    // Only when the folder was read; later changes are the user's.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [listing]);

  const range = (from: number, to: number) =>
    new Set(entries.slice(Math.min(from, to), Math.max(from, to) + 1).map((entry) => entry.name));

  /** Moves the keyboard to row `index`. */
  const move = (index: number, extend: boolean) => {
    const entry = entries[Math.max(0, Math.min(entries.length - 1, index))];
    if (!entry) return;
    const to = entries.indexOf(entry);
    if (extend) {
      const anchor = Math.max(
        0,
        entries.findIndex((e) => e.name === selection.anchor),
      );
      onSelect({ path, names: range(anchor, to), cursor: entry.name, anchor: entries[anchor].name });
    } else onSelect(only(entry.name));
    rows.scrollToIndex(to);
  };

  const toggle = (name: string) => {
    const names = new Set(selection.names);
    if (!names.delete(name)) names.add(name);
    onSelect({ path, names, cursor: name, anchor: name });
  };

  const open = (entry: Entry | undefined) => {
    if (entry && isFolder(entry)) void goInto(id, entry.name);
    else if (entry && openTransfers) onTransfer?.();
    else if (entry) edit(entry);
  };
  const edit = (entry: Entry | undefined) => {
    if (entry && !isFolder(entry) && entry.kind !== "other") onEdit?.(entry.name);
  };
  const rename = () => {
    const spot = spotOf(id);
    if (spot && chosen.length === 1) ask({ kind: "rename", spot, entry: chosen[0] });
  };
  const remove = () => {
    const spot = spotOf(id);
    if (spot && chosen.length > 0) ask({ kind: "delete", spot, entries: chosen, trash: capabilities.trash });
  };
  // The permissions of a link are those of what it leads to.
  const changeable = chosen.filter((entry) => entry.kind !== "link");
  const changeMode = () => {
    const spot = spotOf(id);
    if (spot) ask({ kind: "mode", spot, entries: changeable });
  };
  const create = (what: "folder" | "file" | "link") => {
    const spot = spotOf(id);
    if (spot) ask({ kind: "name", spot, what });
  };

  /** Goes to the next name that starts with the typed letters. */
  const type = (letter: string) => {
    const now = Date.now();
    const text = (now - typing.current.at < TYPING ? typing.current.text : "") + letter.toLowerCase();
    typing.current = { text, at: now };
    // The first letter moves on from the entry it is on.
    const start = text.length === 1 ? at + 1 : Math.max(0, at);
    for (let step = 0; step < entries.length; step++) {
      const index = (start + step) % entries.length;
      if (entries[index].name.toLowerCase().startsWith(text)) return move(index, false);
    }
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (!active) return;
    const { key, shiftKey } = event;
    const command = event.ctrlKey || event.metaKey;
    const page = Math.max(1, Math.floor((scroller.current?.clientHeight ?? 0) / ROW) - 2);
    if (event.altKey) {
      if (key === "ArrowLeft") goThrough(id, -1);
      else if (key === "ArrowRight") goThrough(id, 1);
      else if (key === "ArrowUp") goUp(id);
      else return;
    } else if (command) {
      if (shiftKey) return;
      if (key === "a") onSelect({ ...selection, path, names: range(0, entries.length - 1) });
      else if (key === "f") onFilter();
      else if (key === "l") {
        const panel = scroller.current?.closest("section");
        panel?.querySelector<HTMLElement>("[data-edit-path]")?.click();
      } else if (key === " " && selection.cursor !== null) toggle(selection.cursor);
      else return;
    } else {
      const steps: Record<string, number> = {
        ArrowDown: at + 1,
        ArrowUp: at < 0 ? 0 : at - 1,
        PageDown: at + page,
        PageUp: at - page,
        Home: 0,
        End: entries.length - 1,
      };
      if (key in steps) move(steps[key], shiftKey);
      else if (key === "Enter") open(entries[at]);
      else if (key === "Backspace") goUp(id);
      else if (key === "F2") rename();
      else if (key === "F4" && onEdit) edit(chosen.length === 1 ? chosen[0] : undefined);
      else if (key === "F5") refresh(id);
      else if (key === "Delete") remove();
      else if (key === "Escape") onSelect({ ...selection, names: new Set() });
      else if (key.length === 1 && (key !== " " || typing.current.text)) type(key);
      else return;
    }
    event.preventDefault();
    event.stopPropagation();
  };

  const nameAt = (event: MouseEvent) => (event.target as Element).closest<HTMLElement>("[data-row]")?.dataset.row;

  const onMouseDown = (event: MouseEvent) => {
    const row = nameAt(event);
    const entry = row === undefined ? undefined : entries[Number(row)];
    if (event.button === 2) {
      // The menu is about the selection, or about the row it was not on.
      if (!entry) onSelect({ ...selection, path, names: new Set() });
      else if (!selection.names.has(entry.name)) onSelect(only(entry.name));
    } else if (event.button === 0) {
      if (!entry) {
        // Not the scroll bar.
        if (event.nativeEvent.offsetX < event.currentTarget.clientWidth)
          onSelect({ ...selection, path, names: new Set() });
      } else if (event.shiftKey) move(Number(row), true);
      else if (event.ctrlKey || event.metaKey) toggle(entry.name);
      else {
        // Files that are already chosen may be about to be dragged; only a
        // click chooses the one alone.
        const several = selection.names.has(entry.name);
        if (!several) onSelect(only(entry.name));
        const names = several ? chosen.map((entry) => entry.name) : [entry.name];
        if (active) startDrag(event, id, names, () => several && onSelect(only(entry.name)));
      }
    }
  };

  const header = (key: SortKey, look: string) => {
    const sorted = sort.key === key;
    const Arrow = sort.descending ? ArrowDown : ArrowUp;
    return (
      <div
        key={key}
        role="columnheader"
        aria-sort={sorted ? (sort.descending ? "descending" : "ascending") : "none"}
        className={look}
      >
        <button
          type="button"
          onClick={() => changeLook({ sort: { key, descending: sorted && !sort.descending } })}
          className="inline-flex max-w-full items-center gap-0.5 rounded-sm outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/60"
        >
          <span className="truncate">{t(`files.column_${key}`)}</span>
          {sorted && <Arrow className="size-3 shrink-0" />}
        </button>
      </div>
    );
  };

  return (
    <div className="flex h-full flex-col">
      <div role="row" className="flex h-6 shrink-0 items-center gap-2 border-b pr-4 pl-2 text-xs text-muted-foreground">
        {COLUMNS.map(({ key, look }) => header(key, look))}
      </div>
      <ContextMenu>
        <ContextMenuTrigger asChild disabled={!active}>
          <div
            ref={scroller}
            id={`${id}-list`}
            role="grid"
            aria-label={shownName(path)}
            aria-multiselectable
            aria-rowcount={entries.length}
            aria-activedescendant={at >= 0 ? `${id}-row-${at}` : undefined}
            tabIndex={0}
            onKeyDown={onKeyDown}
            onMouseDown={onMouseDown}
            onDoubleClick={(event) => {
              const row = nameAt(event);
              if (active && row !== undefined && !event.ctrlKey && !event.shiftKey) open(entries[Number(row)]);
            }}
            className={cn("group min-h-0 flex-1 overflow-auto outline-none", !active && "opacity-50")}
          >
            <div className="relative w-full" style={{ height: rows.getTotalSize() }}>
              {rows.getVirtualItems().map(({ index, start }) => {
                const entry = entries[index];
                if (!entry) return null;
                const chosen = selection.names.has(entry.name);
                const name = shownName(entry.name);
                const difference = differences?.get(entry.name);
                return (
                  <div
                    key={entry.name}
                    id={`${id}-row-${index}`}
                    data-row={index}
                    data-folder={isFolder(entry) ? entry.name : undefined}
                    role="row"
                    aria-rowindex={index + 1}
                    aria-selected={chosen}
                    className={cn(
                      "absolute inset-x-0 top-0 flex cursor-default items-center gap-2 pr-1.5 pl-2 text-xs",
                      chosen ? "bg-accent group-focus:bg-primary/25" : "hover:bg-accent/50",
                      index === at && "group-focus:inset-ring-1 group-focus:inset-ring-ring/70",
                      entry.hidden && "text-muted-foreground",
                      dropOn === entry.name && "bg-primary/25 inset-ring-1 inset-ring-primary",
                    )}
                    style={{ height: ROW, transform: `translateY(${start}px)` }}
                  >
                    <div role="gridcell" title={name} className={cn("flex items-center gap-1.5", NAME)}>
                      <Icon entry={entry} />
                      <span className="truncate">{name}</span>
                      {difference && <Mark difference={difference} />}
                    </div>
                    <div role="gridcell" className={cn("text-muted-foreground tabular-nums", SIZE)}>
                      {entry.size === null ? "" : sizeText(entry.size, language)}
                    </div>
                    <div role="gridcell" className={cn("truncate text-muted-foreground tabular-nums", MODIFIED)}>
                      {entry.modified === null ? "" : dateText(entry.modified, language)}
                    </div>
                    <div role="gridcell" className={cn("font-mono text-[11px] text-muted-foreground", MODE)}>
                      {entry.mode === null ? "" : modeText(entry.mode)}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            if (!useFiles.getState().dialog) scroller.current?.focus();
          }}
        >
          {chosen.length === 1 && isFolder(chosen[0]) && (
            <>
              <ContextMenuItem onSelect={() => open(chosen[0])}>
                {t("files.open")}
                <ContextMenuShortcut>Enter</ContextMenuShortcut>
              </ContextMenuItem>
              <ContextMenuSeparator />
            </>
          )}
          {onEdit && chosen.length === 1 && !isFolder(chosen[0]) && chosen[0].kind !== "other" && (
            <ContextMenuItem onSelect={() => edit(chosen[0])}>
              {t("files.edit")}
              <ContextMenuShortcut>F4</ContextMenuShortcut>
            </ContextMenuItem>
          )}
          {chosen.length > 0 && (
            <>
              {onTransfer && (
                <>
                  <ContextMenuItem onSelect={onTransfer}>{transferLabel}</ContextMenuItem>
                  <ContextMenuSeparator />
                </>
              )}
              <ContextMenuItem disabled={chosen.length !== 1} onSelect={rename}>
                {t("files.rename")}
                <ContextMenuShortcut>F2</ContextMenuShortcut>
              </ContextMenuItem>
              {capabilities.chmod && (
                <ContextMenuItem disabled={changeable.length === 0} onSelect={changeMode}>
                  {t("files.permissions")}
                </ContextMenuItem>
              )}
              <ContextMenuItem variant="destructive" onSelect={remove}>
                {t(capabilities.trash ? "files.to_trash" : "files.delete")}
                <ContextMenuShortcut>Del</ContextMenuShortcut>
              </ContextMenuItem>
              <ContextMenuSeparator />
            </>
          )}
          <ContextMenuItem onSelect={() => create("folder")}>{t("files.new_folder")}</ContextMenuItem>
          <ContextMenuItem onSelect={() => create("file")}>{t("files.new_file")}</ContextMenuItem>
          {capabilities.symlink && (
            <ContextMenuItem onSelect={() => create("link")}>{t("files.new_link")}</ContextMenuItem>
          )}
          <ContextMenuSeparator />
          <ContextMenuItem onSelect={() => refresh(id)}>
            {t("files.refresh")}
            <ContextMenuShortcut>F5</ContextMenuShortcut>
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
    </div>
  );
}

function Mark({ difference }: { difference: Difference }) {
  const { t } = useI18n();
  const { icon: Icon, look } = DIFFERENCES[difference];
  const label = t(`files.compare_${difference}`);
  return (
    <span role="img" aria-label={label} title={label} className={cn("ml-auto shrink-0", look)}>
      <Icon className="size-3.5" />
    </span>
  );
}

function Icon({ entry }: { entry: Entry }) {
  const look = "size-3.5 shrink-0";
  if (entry.toFolder) return <FolderSymlink className={cn(look, "text-primary")} />;
  if (entry.kind === "folder") return <Folder className={cn(look, "fill-primary/20 text-primary")} />;
  if (entry.kind === "link") return <FileSymlink className={cn(look, "text-muted-foreground")} />;
  if (entry.kind === "other") return <FileCog className={cn(look, "text-muted-foreground")} />;
  return <File className={cn(look, "text-muted-foreground")} />;
}
