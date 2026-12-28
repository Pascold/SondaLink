import { ChevronRight, Folder, FolderOpen, Search, Server, X } from "lucide-react";
import { type KeyboardEvent, useEffect, useMemo, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { Input } from "@/components/ui/input";
import type { Session } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { testSession } from "@/stores/connect";
import { openFiles } from "@/stores/files";
import { openSession } from "@/stores/terminals";
import { showTunnels } from "@/stores/tunnels";
import { colorOf, duplicateSession, isSsh, newSession, useSessions } from "@/stores/sessions";

const CLOSED_KEY = "sondalink.closedFolders";

function loadClosed(): string[] {
  try {
    const saved = JSON.parse(localStorage.getItem(CLOSED_KEY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((name) => typeof name === "string") : [];
  } catch {
    return [];
  }
}

type Row =
  | { kind: "folder"; key: string; name: string; open: boolean; count: number }
  | { kind: "session"; key: string; session: Session; inFolder: boolean };

/** Folders by name with their sessions, then the sessions without one.
 *  A search looks into closed folders too. */
function rowsOf(sessions: Session[], closed: string[], search: string, language: string): Row[] {
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  const matches = ({ name, folder, host, user }: Session) => {
    const text = `${name} ${folder} ${user}@${host}`.toLowerCase();
    return words.every((word) => text.includes(word));
  };
  const compare = new Intl.Collator(language, { numeric: true, sensitivity: "base" }).compare;
  const found = sessions.filter(matches).sort((a, b) => compare(a.name, b.name));
  const row = (session: Session): Row => ({
    kind: "session",
    key: session.id,
    session,
    inFolder: session.folder !== "",
  });
  const folders = [...new Set(found.map((s) => s.folder).filter(Boolean))].sort(compare);
  return [
    ...folders.flatMap((name): Row[] => {
      const inside = found.filter((s) => s.folder === name);
      const open = words.length > 0 || !closed.includes(name);
      return [
        { kind: "folder", key: `folder:${name}`, name, open, count: inside.length },
        ...(open ? inside.map(row) : []),
      ];
    }),
    ...found.filter((s) => !s.folder).map(row),
  ];
}

/** The saved sessions. Arrow keys move, Enter connects, Shift+Enter
 *  opens the files, F2 edits, Delete deletes. */
export function SessionList() {
  const { t, tf, language } = useI18n();
  const sessions = useSessions((s) => s.sessions);
  const [search, setSearch] = useState("");
  const [closed, setClosed] = useState(loadClosed);
  const [focused, setFocused] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const rows = useMemo(() => rowsOf(sessions, closed, search, language), [sessions, closed, search, language]);
  const current = rows.find((row) => row.key === focused) ?? rows[0];

  useEffect(() => {
    try {
      localStorage.setItem(CLOSED_KEY, JSON.stringify(closed));
    } catch {
      // Folders open again next time.
    }
  }, [closed]);

  const setOpen = (name: string, open: boolean) =>
    setClosed((closed) => (open ? closed.filter((n) => n !== name) : [...closed.filter((n) => n !== name), name]));
  const edit = (editing: Session) => useSessions.setState({ editing });
  const remove = (deleting: Session) => useSessions.setState({ deleting });
  const focus = (row: Row | undefined) => {
    if (!row) return;
    setFocused(row.key);
    list.current?.querySelector<HTMLElement>(`[data-key="${CSS.escape(row.key)}"]`)?.focus();
  };

  const onKeyDown = (event: KeyboardEvent, row: Row) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const index = rows.indexOf(row);
    switch (event.key) {
      case "ArrowDown":
        focus(rows[index + 1]);
        break;
      case "ArrowUp":
        focus(rows[index - 1]);
        break;
      case "Home":
        focus(rows[0]);
        break;
      case "End":
        focus(rows.at(-1));
        break;
      case "ArrowLeft":
        if (row.kind === "folder") setOpen(row.name, false);
        else focus(rows.slice(0, index).findLast((r) => r.kind === "folder" && r.name === row.session.folder));
        break;
      case "ArrowRight":
        if (row.kind === "folder") setOpen(row.name, true);
        break;
      case "Enter":
        if (row.kind === "folder") setOpen(row.name, !row.open);
        else if (event.shiftKey) openFiles(row.session);
        else openSession(row.session);
        break;
      case "F2":
        if (row.kind === "session") edit(row.session);
        break;
      case "Delete":
        if (row.kind === "session") remove(row.session);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  if (sessions.length === 0) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-2 overflow-auto p-6 text-center">
        <Server className="size-8 text-muted-foreground/50" strokeWidth={1.5} />
        <p className="text-muted-foreground">{t("shell.no_sessions")}</p>
        <p className="text-xs text-muted-foreground">{t("shell.no_sessions_hint")}</p>
        <Button size="sm" className="mt-2" onClick={() => newSession()}>
          {t("session.new")}
        </Button>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="relative m-2">
        <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground" />
        <Input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") setSearch("");
            else if (e.key === "ArrowDown") focus(rows[0]);
            else return;
            e.preventDefault();
          }}
          placeholder={t("session.search")}
          aria-label={t("session.search")}
          spellCheck={false}
          className="h-7 pr-7 pl-7 text-[13px] md:text-[13px]"
        />
        {search && (
          <button
            type="button"
            aria-label={t("shell.dismiss")}
            onClick={() => setSearch("")}
            className="absolute top-1/2 right-1.5 grid size-5 -translate-y-1/2 place-items-center rounded-sm text-muted-foreground hover:bg-accent"
          >
            <X className="size-3.5" />
          </button>
        )}
      </div>
      {rows.length === 0 && <p className="px-3 py-2 text-xs text-muted-foreground">{t("session.search_none")}</p>}
      <div ref={list} role="tree" aria-label={t("shell.sessions")} className="min-h-0 flex-1 overflow-auto px-1 pb-2">
        {rows.map((row) => {
          const shared = {
            role: "treeitem",
            "data-key": row.key,
            tabIndex: row === current ? 0 : -1,
            onFocus: () => setFocused(row.key),
            onKeyDown: (event: KeyboardEvent) => onKeyDown(event, row),
          };
          const look =
            "flex h-7 cursor-default items-center gap-1.5 rounded-sm px-1.5 outline-none hover:bg-accent/60 focus:bg-accent focus-visible:inset-ring-2 focus-visible:inset-ring-ring/60";
          if (row.kind === "folder") {
            const Icon = row.open ? FolderOpen : Folder;
            return (
              <ContextMenu key={row.key}>
                <ContextMenuTrigger asChild>
                  <div
                    {...shared}
                    aria-level={1}
                    aria-expanded={row.open}
                    className={look}
                    onClick={() => setOpen(row.name, !row.open)}
                  >
                    <ChevronRight className={cn("size-3.5 shrink-0 text-muted-foreground", row.open && "rotate-90")} />
                    <Icon className="size-3.5 shrink-0 text-muted-foreground" />
                    <span className="truncate">{row.name}</span>
                    <span className="ml-auto text-xs text-muted-foreground tabular-nums">{row.count}</span>
                  </div>
                </ContextMenuTrigger>
                <ContextMenuContent>
                  <ContextMenuItem onSelect={() => newSession(row.name)}>{t("menu.new_session")}</ContextMenuItem>
                </ContextMenuContent>
              </ContextMenu>
            );
          }
          const { session } = row;
          return (
            <ContextMenu key={row.key}>
              <ContextMenuTrigger asChild>
                <div
                  {...shared}
                  aria-level={row.inFolder ? 2 : 1}
                  title={`${session.user}@${session.host}:${session.port} · ${t(`session.protocol_${session.protocol}`)}`}
                  className={cn(look, row.inFolder ? "pl-6" : "pl-2")}
                  onDoubleClick={() => openSession(session)}
                >
                  <Server
                    className="size-3.5 shrink-0 text-muted-foreground"
                    style={{ color: colorOf(session.color) }}
                  />
                  <span className="truncate">{session.name}</span>
                </div>
              </ContextMenuTrigger>
              <ContextMenuContent>
                <ContextMenuItem onSelect={() => openSession(session)}>{t("session.connect")}</ContextMenuItem>
                {session.protocol === "ssh" && (
                  <ContextMenuItem onSelect={() => openFiles(session)}>{t("session.open_files")}</ContextMenuItem>
                )}
                {isSsh(session.protocol) && (
                  <ContextMenuItem onSelect={() => showTunnels(session)}>{t("session.tunnels")}</ContextMenuItem>
                )}
                <ContextMenuItem onSelect={() => testSession(session)}>{t("session.test")}</ContextMenuItem>
                <ContextMenuItem onSelect={() => edit(session)}>{t("session.edit")}</ContextMenuItem>
                <ContextMenuItem
                  onSelect={() => duplicateSession(session, tf("session.copy_name", { name: session.name }))}
                >
                  {t("session.duplicate")}
                </ContextMenuItem>
                <ContextMenuSeparator />
                <ContextMenuItem variant="destructive" onSelect={() => remove(session)}>
                  {t("session.delete")}
                </ContextMenuItem>
              </ContextMenuContent>
            </ContextMenu>
          );
        })}
      </div>
    </div>
  );
}
