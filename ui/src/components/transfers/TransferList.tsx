import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDownToLine, ArrowUpFromLine, CircleX, Folder, RotateCw, Trash2 } from "lucide-react";
import { type KeyboardEvent, type MouseEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";

import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { api, type Moving, type QueueTab, type QueueRow } from "@/lib/api";
import { shownName, sizeText, timeText } from "@/lib/files";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { changeTransfers, pauseTransfers, removeTransfers, useTransfers, withAll } from "@/stores/transfers";

const ROW = 24;
/** Lines are read in blocks of this many, so that scrolling a little reads
 *  nothing. */
const BLOCK = 50;
const TABS: QueueTab[] = ["queued", "failed", "done"];

/** The lines of the queue. Only those that are seen are read. */
export function TransferList() {
  const { t, tf, language } = useI18n();
  const { summary, tab } = useTransfers();
  const { problems, unsaved, version } = summary;
  const count = summary[tab];
  const label = { queued: "transfers.tab_queued", failed: "transfers.tab_failed", done: "transfers.tab_done" };
  return (
    <section aria-label={t("transfers.title")} className="@container flex h-full min-h-0 flex-col bg-background">
      <div className="flex shrink-0 items-center gap-1 border-b bg-sidebar px-1.5 py-0.5 text-xs">
        {TABS.map((id) => (
          <button
            key={id}
            type="button"
            aria-pressed={tab === id}
            onClick={() => useTransfers.setState({ tab: id })}
            className={cn(
              "rounded-sm px-2 py-0.5 whitespace-nowrap outline-none focus-visible:ring-2 focus-visible:ring-ring/60",
              tab === id ? "bg-accent text-foreground" : "text-muted-foreground hover:text-foreground",
            )}
          >
            {t(label[id])} <span className="tabular-nums">{summary[id].toLocaleString(language)}</span>
          </button>
        ))}
        <span className="flex-1" />
        {tab === "failed" && count > 0 && (
          <Tool
            label={t("transfers.retry_all")}
            onClick={() => withAll(tab, (ids) => changeTransfers(ids, { kind: "retry" }))}
          >
            <RotateCw />
          </Tool>
        )}
        {count > 0 && (
          <Tool
            label={t(tab === "queued" ? "transfers.cancel_all" : "transfers.clear")}
            onClick={() => withAll(tab, (ids) => removeTransfers(ids, tab))}
          >
            <Trash2 />
          </Tool>
        )}
      </div>
      {unsaved && (
        <p className="shrink-0 border-b px-2.5 py-1 text-xs text-muted-foreground">{t("transfers.unsaved")}</p>
      )}
      {problems.map(({ server, error, againIn }) => (
        <div
          key={server}
          role="alert"
          className="flex shrink-0 items-start gap-2 border-b bg-destructive/10 px-2.5 py-1 text-xs"
        >
          <CircleX className="mt-0.5 size-3.5 shrink-0 text-destructive" />
          <span className="min-w-0 flex-1 wrap-anywhere" title={error.detail}>
            {server}: {tf(error.key, error.args)} {againIn !== null && tf("transfers.again_in", { count: againIn })}
          </span>
          <button
            type="button"
            onClick={() => pauseTransfers(false)}
            className="shrink-0 rounded-sm underline underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-ring/60"
          >
            {t("transfers.try_now")}
          </button>
        </div>
      ))}
      <Lines key={tab} tab={tab} count={count} version={version} moving={summary.moving} />
    </section>
  );
}

function Tool({ label, onClick, children }: { label: string; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex h-5 shrink-0 items-center gap-1 rounded-sm px-1.5 text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/60 [&_svg]:size-3.5"
    >
      {children}
      {label}
    </button>
  );
}

interface Read {
  from: number;
  rows: QueueRow[];
}

/** The lines around those on the screen, read again when they change. An
 *  older answer never takes the place of a newer one. */
function useLines(tab: QueueTab, version: number, from: number, count: number): Read {
  const [read, setRead] = useState<Read>({ from: 0, rows: [] });
  const turns = useRef({ asked: 0, shown: 0 });
  useEffect(() => {
    const turn = ++turns.current.asked;
    api.transferRows(tab, from, count).then(
      (rows) => {
        if (turn < turns.current.shown) return;
        turns.current.shown = turn;
        setRead({ from, rows });
      },
      () => {},
    );
  }, [tab, version, from, count]);
  return read;
}

function Lines({ tab, count, version, moving }: { tab: QueueTab; count: number; version: number; moving: Moving[] }) {
  const { t, language } = useI18n();
  const scroller = useRef<HTMLDivElement>(null);
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set());
  const [cursor, setCursor] = useState(-1);
  const anchor = useRef(0);
  const lines = useVirtualizer({
    count,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW,
    overscan: 10,
  });
  const items = lines.getVirtualItems();
  const from = Math.floor((items[0]?.index ?? 0) / BLOCK) * BLOCK;
  const to = Math.ceil(((items.at(-1)?.index ?? 0) + 1) / BLOCK) * BLOCK;
  const read = useLines(tab, version, from, to - from);
  const speeds = useMemo(() => new Map(moving.map((file) => [file.id, file])), [moving]);
  const rowAt = (index: number): QueueRow | undefined => read.rows[index - read.from];
  const ids = [...selected];
  const chosen = read.rows.filter((row) => selected.has(row.id));

  const move = (index: number, extend: boolean) => {
    const to = Math.max(0, Math.min(count - 1, index));
    if (count === 0) return;
    setCursor(to);
    lines.scrollToIndex(to);
    if (!extend) anchor.current = to;
    const [first, last] = [Math.min(anchor.current, to), Math.max(anchor.current, to)];
    const row = rowAt(to);
    if (first === last && row) setSelected(new Set([row.id]));
    else withAll(tab, (ids) => setSelected(new Set(ids.slice(first, last + 1))));
  };
  const remove = () => {
    removeTransfers(ids, tab);
    setSelected(new Set());
  };
  const shift = (to: "first" | "up" | "down" | "last") => changeTransfers(ids, { kind: "move", to });

  const onKeyDown = (event: KeyboardEvent) => {
    const { key, shiftKey } = event;
    const page = Math.max(1, Math.floor((scroller.current?.clientHeight ?? 0) / ROW) - 1);
    const steps: Record<string, number> = {
      ArrowDown: cursor + 1,
      ArrowUp: cursor < 0 ? 0 : cursor - 1,
      PageDown: cursor + page,
      PageUp: cursor - page,
      Home: 0,
      End: count - 1,
    };
    if (event.altKey) {
      const to = { ArrowUp: "up", ArrowDown: "down", Home: "first", End: "last" } as const;
      if (tab !== "queued" || !(key in to)) return;
      shift(to[key as keyof typeof to]);
    } else if (event.ctrlKey || event.metaKey) {
      if (key !== "a" || shiftKey) return;
      withAll(tab, (ids) => setSelected(new Set(ids)));
    } else if (key in steps) move(steps[key], shiftKey);
    else if (key === "Delete") remove();
    else if (key === "Escape") setSelected(new Set());
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  const onMouseDown = (event: MouseEvent) => {
    const at = (event.target as Element).closest<HTMLElement>("[data-line]")?.dataset.line;
    const index = Number(at);
    const row = at === undefined ? undefined : rowAt(index);
    if (event.button === 2) {
      if (!row) setSelected(new Set());
      else if (!selected.has(row.id)) move(index, false);
    } else if (event.button === 0) {
      if (!row) {
        if (event.nativeEvent.offsetX < event.currentTarget.clientWidth) setSelected(new Set());
      } else if (event.ctrlKey || event.metaKey) {
        const next = new Set(selected);
        if (!next.delete(row.id)) next.add(row.id);
        setSelected(next);
        setCursor(index);
        anchor.current = index;
      } else move(index, event.shiftKey);
    }
  };

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild disabled={count === 0}>
        <div
          ref={scroller}
          id="transfer-lines"
          role="grid"
          aria-label={t("transfers.title")}
          aria-multiselectable
          aria-rowcount={count}
          aria-activedescendant={cursor >= 0 && cursor < count ? `transfer-${cursor}` : undefined}
          tabIndex={0}
          onKeyDown={onKeyDown}
          onMouseDown={onMouseDown}
          className="group min-h-0 flex-1 overflow-auto outline-none"
        >
          {count === 0 && (
            <p className="p-4 text-center text-xs text-muted-foreground">{t(`transfers.empty_${tab}`)}</p>
          )}
          <div className="relative w-full" style={{ height: lines.getTotalSize() }}>
            {items.map(({ index, start }) => {
              const row = rowAt(index);
              const chosen = !!row && selected.has(row.id);
              return (
                <div
                  key={index}
                  id={`transfer-${index}`}
                  data-line={index}
                  role="row"
                  aria-rowindex={index + 1}
                  aria-selected={chosen}
                  className={cn(
                    "absolute inset-x-0 top-0 flex cursor-default items-center gap-2 px-2 text-xs",
                    chosen ? "bg-accent group-focus:bg-primary/25" : "hover:bg-accent/50",
                    index === cursor && "group-focus:inset-ring-1 group-focus:inset-ring-ring/70",
                  )}
                  style={{ height: ROW, transform: `translateY(${start}px)` }}
                >
                  {row && <Line row={row} now={speeds.get(row.id)} language={language} />}
                </div>
              );
            })}
          </div>
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (!useTransfers.getState().removing) scroller.current?.focus();
        }}
      >
        {tab === "queued" && (
          <>
            {chosen.some((row) => row.state === "held") && (
              <ContextMenuItem onSelect={() => changeTransfers(ids, { kind: "release" })}>
                {t("transfers.resume")}
              </ContextMenuItem>
            )}
            {!chosen.every((row) => row.state === "held") && (
              <ContextMenuItem onSelect={() => changeTransfers(ids, { kind: "hold" })}>
                {t("transfers.pause")}
              </ContextMenuItem>
            )}
            <ContextMenuSeparator />
            {(["first", "up", "down", "last"] as const).map((to, index) => (
              <ContextMenuItem key={to} disabled={ids.length === 0} onSelect={() => shift(to)}>
                {t(`transfers.move_${to}`)}
                <ContextMenuShortcut>{["Alt+Home", "Alt+↑", "Alt+↓", "Alt+End"][index]}</ContextMenuShortcut>
              </ContextMenuItem>
            ))}
            <ContextMenuSeparator />
          </>
        )}
        {tab === "failed" && (
          <ContextMenuItem disabled={ids.length === 0} onSelect={() => changeTransfers(ids, { kind: "retry" })}>
            {t("transfers.retry")}
          </ContextMenuItem>
        )}
        <ContextMenuItem
          disabled={ids.length === 0}
          variant={tab === "queued" ? "destructive" : "default"}
          onSelect={remove}
        >
          {t(tab === "queued" ? "transfers.cancel" : "transfers.remove")}
          <ContextMenuShortcut>Del</ContextMenuShortcut>
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

function Line({ row, now, language }: { row: QueueRow; now: Moving | undefined; language: "en" | "pl" }) {
  const { t } = useI18n();
  const { size, error, state } = row;
  const name = shownName(row.name);
  const target = shownName(row.to);
  const route = `${shownName(row.from)} → ${target}`;
  const Icon = row.direction === "upload" ? ArrowUpFromLine : ArrowDownToLine;
  const done = now?.done ?? row.done;
  const part = size ? Math.min(1, done / size) : 0;
  const finished = state === "done" || state === "skipped" || state === "failed";
  const status = error ? t(error.key) : t(`transfers.state_${state}`);
  return (
    <>
      <span role="gridcell" title={t(`transfers.${row.direction}`)} aria-label={t(`transfers.${row.direction}`)}>
        <Icon className={cn("size-3.5", row.direction === "upload" ? "text-primary" : "text-success")} />
      </span>
      <span role="gridcell" title={name} className="flex min-w-0 flex-1 items-center gap-1">
        {row.folder && <Folder className="size-3.5 shrink-0 text-muted-foreground" />}
        <span className="truncate">{name}</span>
      </span>
      <span
        role="gridcell"
        title={`${row.server}: ${route}`}
        className="hidden min-w-0 flex-1 truncate text-muted-foreground @2xl:block"
      >
        → {target}
      </span>
      <span role="gridcell" className="hidden w-18 shrink-0 text-right text-muted-foreground tabular-nums @xs:block">
        {size === null || row.folder ? "" : sizeText(size, language)}
      </span>
      {!finished && (state === "running" || part > 0) ? (
        <span role="gridcell" className="flex w-28 shrink-0 items-center gap-1.5 tabular-nums">
          <span className="h-1.5 flex-1 overflow-hidden rounded-full bg-muted">
            <span
              className={cn("block h-full origin-left", state === "running" ? "bg-primary" : "bg-muted-foreground")}
              style={{ transform: `scaleX(${part})` }}
            />
          </span>
          <span className="w-8 text-right">{Math.floor(part * 100)}%</span>
        </span>
      ) : (
        <span
          role="gridcell"
          title={error ? `${status} ${error.detail}` : undefined}
          className={cn(
            "truncate",
            error ? "min-w-0 flex-[2] text-destructive" : "w-28 shrink-0 text-muted-foreground",
          )}
        >
          {status}
        </span>
      )}
      {!finished && (
        <>
          <span
            role="gridcell"
            className="hidden w-18 shrink-0 text-right text-muted-foreground tabular-nums @md:block"
          >
            {now && now.speed > 0 ? `${sizeText(now.speed, language)}/s` : ""}
          </span>
          <span
            role="gridcell"
            className="hidden w-14 shrink-0 text-right text-muted-foreground tabular-nums @lg:block"
          >
            {now && now.speed > 0 && size !== null ? timeText((size - done) / now.speed) : ""}
          </span>
        </>
      )}
    </>
  );
}
