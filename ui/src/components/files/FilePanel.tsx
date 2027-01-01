import {
  ArrowDownToLine,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ArrowUpFromLine,
  CircleX,
  Eye,
  FolderPlus,
  GitCompareArrows,
  House,
  MoreHorizontal,
  Plus,
  RotateCw,
  Star,
  StarOff,
  TerminalSquare,
  Unplug,
  X,
} from "lucide-react";
import { type ComponentProps, type ReactNode, useEffect, useMemo, useRef, useState } from "react";

import { ConnectOverlay } from "@/components/sessions/ConnectOverlay";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { Entry } from "@/lib/api";
import { arrange, compareFolders, type Difference, isFolder, shownName, sizeText } from "@/lib/files";
import { useDrag } from "@/lib/drag";
import { useI18n } from "@/lib/i18n";
import { useKeysLabels, withKeys } from "@/lib/keymap";
import { cn } from "@/lib/utils";
import { isConnected, useConnect } from "@/stores/connect";
import {
  ask,
  bookmarkOwner,
  changeLook,
  changePanel,
  goExact,
  goThrough,
  goTo,
  goUp,
  type Panel,
  reconnectFiles,
  refresh,
  saveBookmarks,
  spotOf,
  toggleCompare,
  useFiles,
} from "@/stores/files";
import { editFile } from "@/stores/edits";
import { useSessions } from "@/stores/sessions";
import { useTerminals } from "@/stores/terminals";
import { downloadTo, sendFiles, uploadFrom } from "@/stores/transfers";

import { FileList, type FileListHandle, NOTHING, type Selection } from "./FileList";
import { PathBar } from "./PathBar";

interface Props {
  id: string;
  /** Whose files, if that is not clear from the place of the panel. */
  title?: string;
  /** The panel files are copied to and from. */
  other?: string;
  /** The terminal it stands beside. */
  pane?: string;
  /** Gives up on the server. */
  onClose: () => void;
}

/** The files of one folder, with everything to move around and change
 *  them. */
export function FilePanel(props: Props) {
  const panel = useFiles((s) => s.panels[props.id]);
  return panel ? <Shown {...props} panel={panel} /> : null;
}

function Shown({ id, title, other, pane, onClose, panel }: Props & { panel: Panel }) {
  const { t, tf, language } = useI18n();
  const keys = useKeysLabels();
  const { remote, listing, loading, error } = panel;
  const { sort, hidden, comparing } = useFiles();
  const across = useFiles((s) => (s.comparing && other ? s.panels[other]?.listing : null));
  const connection = useConnect((s) => (remote ? s.connections[remote.request] : undefined));
  const terminal = useTerminals((s) => (pane ? s.panes[pane] : undefined));
  const list = useRef<FileListHandle>(null);
  const filterInput = useRef<HTMLInputElement>(null);
  // The filter and the selection belong to one folder.
  const [filter, setFilter] = useState({ path: "", text: "" });
  const [selection, setSelection] = useState<Selection>(NOTHING);
  const path = listing?.path ?? "";
  const text = filter.path === path ? filter.text : "";

  const entries = useMemo(
    () => arrange(listing?.entries ?? [], sort, hidden, text, language),
    [listing, sort, hidden, text, language],
  );
  const chosen = useMemo(() => entries.filter((entry) => selection.names.has(entry.name)), [entries, selection]);

  // A new file that cannot be seen looks as if it had not been made.
  const made = listing?.entries.find((entry) => entry.name === panel.made);
  const unseen = made && !entries.includes(made) ? made : undefined;
  const seen = made !== undefined && !unseen;
  useEffect(() => {
    // From then on it is a file like any other, also for a later filter.
    if (seen) changePanel(id, { made: null });
  }, [seen, id]);
  const showMade = ({ name, hidden }: Entry) => {
    setFilter({ path, text: "" });
    if (hidden) changeLook({ hidden });
    refresh(id, name);
    list.current?.focus();
  };

  const differences = useMemo(
    () => (listing && across ? compareFolders(listing.entries, across.entries) : null),
    [listing, across],
  );

  const waiting = connection && !connection.ended && !(connection.outcome && "ok" in connection.outcome);
  const ended = connection?.ended;
  const ready = !!listing && !waiting && !ended;
  const reconnect = () => reconnectFiles(id, terminal && isConnected(terminal.request) ? terminal : undefined);
  const goToTerminal = () => {
    if (terminal?.folder) void goExact(id, terminal.folder);
    else if (pane) ask({ kind: "report", pane });
  };
  const follow = (follow: boolean) => {
    changePanel(id, { follow });
    if (follow) goToTerminal();
  };
  const create = (what: "folder" | "file" | "link") => {
    const spot = spotOf(id);
    if (spot) ask({ kind: "name", spot, what });
  };
  const names = chosen.map((entry) => entry.name);
  // Beside a terminal there is no other panel, so a folder is asked for.
  const transfer = other ? () => sendFiles(id, names, other) : remote ? () => downloadTo(id, names) : undefined;
  const transferLabel = t(remote ? (other ? "transfers.download" : "transfers.download_to") : "transfers.upload");
  const dropHere = useDrag((s) => s.target?.panel === id && s.target.folder === null);
  const size = chosen.reduce((sum, entry) => sum + (entry.size ?? 0), 0);

  return (
    <section
      aria-label={title ? tf("files.of", { name: title }) : t("files.title")}
      data-files={id}
      className="@container flex h-full min-h-0 min-w-0 flex-col bg-background"
    >
      {title && <h2 className="truncate border-b bg-sidebar px-2.5 py-1 text-xs font-medium">{title}</h2>}
      <div
        role="toolbar"
        aria-label={t("files.toolbar")}
        className="flex shrink-0 flex-wrap items-center gap-0.5 border-b px-1 py-0.5"
      >
        <Tool
          label={t("files.back")}
          disabled={!ready || panel.at < 1}
          onClick={() => goThrough(id, -1)}
          icon={<ArrowLeft />}
        />
        <Tool
          label={t("files.forward")}
          disabled={!ready || panel.at >= panel.history.length - 1}
          onClick={() => goThrough(id, 1)}
          icon={<ArrowRight />}
        />
        <Tool
          label={t("files.up")}
          disabled={!ready || (listing?.crumbs.length ?? 0) < 2}
          onClick={() => goUp(id)}
          icon={<ArrowUp />}
        />
        <Tool
          label={t("files.home")}
          disabled={!!waiting || !!ended}
          onClick={() => void goTo(id, "")}
          icon={<House />}
        />
        <Tool
          label={t("files.refresh")}
          disabled={!ready}
          onClick={() => refresh(id)}
          icon={<RotateCw className={cn(loading && "animate-spin")} />}
        />
        {pane && (
          <Tool label={t("files.to_terminal")} disabled={!ready} onClick={goToTerminal} icon={<TerminalSquare />} />
        )}
        <span className="ml-auto" />
        {other && (
          <Tool
            label={withKeys(t("files.compare"), keys("files.compare"))}
            aria-pressed={comparing}
            onClick={toggleCompare}
            icon={<GitCompareArrows className={cn(comparing && "text-primary")} />}
          />
        )}
        {transfer && (
          <Tool
            label={transferLabel}
            disabled={!ready || chosen.length === 0}
            onClick={transfer}
            icon={remote ? <ArrowDownToLine /> : <ArrowUpFromLine />}
          />
        )}
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Tool label={t("files.new")} disabled={!ready} icon={<Plus />} />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" onCloseAutoFocus={(e) => e.preventDefault()}>
            <DropdownMenuItem onSelect={() => create("folder")}>
              <FolderPlus />
              {t("files.new_folder")}
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={() => create("file")}>{t("files.new_file")}</DropdownMenuItem>
            {listing?.capabilities.symlink && (
              <DropdownMenuItem onSelect={() => create("link")}>{t("files.new_link")}</DropdownMenuItem>
            )}
            {remote && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={() => uploadFrom(id, false)}>
                  <ArrowUpFromLine />
                  {t("transfers.upload_files")}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => uploadFrom(id, true)}>
                  {t("transfers.upload_folders")}
                </DropdownMenuItem>
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
        <Bookmarks panel={panel} disabled={!ready} />
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Tool label={t("files.more")} icon={<MoreHorizontal />} />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuCheckboxItem checked={hidden} onCheckedChange={(hidden) => changeLook({ hidden })}>
              {t("files.hidden")}
            </DropdownMenuCheckboxItem>
            {pane && (
              <DropdownMenuCheckboxItem checked={panel.follow} onCheckedChange={follow}>
                {t("files.follow")}
              </DropdownMenuCheckboxItem>
            )}
            {pane && (
              <DropdownMenuItem className="pl-8" onSelect={() => ask({ kind: "report", pane })}>
                {t("files.report_help")}
              </DropdownMenuItem>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <PathBar
        listing={listing}
        disabled={!ready}
        onOpen={(path) => void goExact(id, path)}
        onType={(text) => void goTo(id, text)}
      />
      {differences && ready && (
        <Compared
          entries={entries}
          differences={differences}
          onSelect={(names) => {
            setSelection({ path, names: new Set(names), cursor: names[0] ?? null, anchor: names[0] ?? null });
            list.current?.focus();
          }}
        />
      )}
      {error && !ended && (
        <div role="alert" className="flex shrink-0 items-start gap-2 border-b bg-destructive/10 px-2.5 py-1.5 text-xs">
          <CircleX className="mt-0.5 size-3.5 shrink-0 text-destructive" />
          <div className="min-w-0 flex-1 wrap-anywhere">
            {error.missed ? tf("files.first_missed", { folder: shownName(error.missed) }) : t(error.key)}
            {error.detail && (
              <details className="text-muted-foreground">
                <summary className="cursor-default">{t("connect.details")}</summary>
                <span className="selectable font-mono">{shownName(error.detail)}</span>
              </details>
            )}
          </div>
          <button
            type="button"
            aria-label={t("shell.dismiss")}
            title={t("shell.dismiss")}
            onClick={() => changePanel(id, { error: null })}
            className="grid size-4 shrink-0 place-items-center rounded-sm hover:bg-accent"
          >
            <X className="size-3" />
          </button>
        </div>
      )}
      {unseen && ready && (
        <div
          role="status"
          className="flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-b bg-sidebar px-2.5 py-1 text-xs"
        >
          <span className="min-w-0 flex-1 basis-32 wrap-anywhere">
            {tf(unseen.hidden && !hidden ? "files.made_hidden" : "files.made_filtered", { name: shownName(unseen.name) })}
          </span>
          <Button size="sm" variant="outline" className="h-6 px-2 text-xs" onClick={() => showMade(unseen)}>
            {t(unseen.hidden && !hidden ? "files.hidden" : "files.filter_clear")}
          </Button>
          <button
            type="button"
            aria-label={t("shell.dismiss")}
            title={t("shell.dismiss")}
            onClick={() => changePanel(id, { made: null })}
            className="grid size-4 shrink-0 place-items-center rounded-sm hover:bg-accent"
          >
            <X className="size-3" />
          </button>
        </div>
      )}
      <div
        className={cn(
          "relative min-h-0 flex-1 overflow-hidden",
          dropHere &&
            "after:pointer-events-none after:absolute after:inset-0 after:border-2 after:border-primary after:bg-primary/5",
        )}
      >
        {listing && (
          <FileList
            ref={list}
            panel={panel}
            listing={listing}
            entries={entries}
            chosen={chosen}
            selection={selection}
            onSelect={setSelection}
            active={ready}
            onFilter={() => filterInput.current?.focus()}
            onTransfer={transfer}
            transferLabel={transferLabel}
            openTransfers={other !== undefined}
            onEdit={remote ? (name) => editFile(id, name) : undefined}
            differences={differences}
          />
        )}
        {listing && !loading && entries.length === 0 && (
          <p className="pointer-events-none absolute inset-x-0 top-10 px-4 text-center text-xs text-muted-foreground">
            {t(text ? "files.filter_none" : listing.entries.length > 0 ? "files.only_hidden" : "files.empty")}
          </p>
        )}
        {waiting && (
          <ConnectOverlay connection={connection} covers={!!listing} onClose={onClose} onRetry={reconnect} />
        )}
      </div>
      {ended ? (
        <div
          role="status"
          className="flex shrink-0 flex-wrap items-center gap-2 border-t bg-sidebar px-2.5 py-1.5 text-xs"
        >
          <Unplug className="size-4 shrink-0 text-destructive" />
          <span className="min-w-0 flex-1 basis-32" title={ended.kind === "lost" ? ended.error.detail : undefined}>
            {t("terminal.lost")}
          </span>
          <Button size="sm" className="h-6 text-xs" onClick={reconnect}>
            {t("terminal.reconnect")}
          </Button>
        </div>
      ) : (
        <div className="flex shrink-0 items-center gap-2 border-t bg-sidebar px-1.5 py-1 text-xs text-muted-foreground">
          <Input
            ref={filterInput}
            value={text}
            onChange={(e) => setFilter({ path, text: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === "Escape") setFilter({ path, text: "" });
              if (e.key !== "Escape" && e.key !== "Enter" && e.key !== "ArrowDown") return;
              e.preventDefault();
              list.current?.focus();
            }}
            placeholder={t("files.filter")}
            aria-label={t("files.filter")}
            spellCheck={false}
            className="h-6 min-w-16 flex-1 px-2 text-xs md:text-xs"
          />
          <span role="status" className="shrink-0 truncate tabular-nums">
            {chosen.length > 0
              ? tf("files.chosen", { count: chosen.length }) +
                (chosen.some((entry) => !isFolder(entry)) ? `, ${sizeText(size, language)}` : "")
              : tf("files.count", { count: entries.length })}
          </span>
          {hidden && (
            <span title={t("files.hidden")}>
              <Eye className="size-3.5" />
            </span>
          )}
        </div>
      )}
    </section>
  );
}

const DIFFERENCES: Difference[] = ["only", "newer", "older", "size", "kind"];

/** What is different on this side, and a way to select what the other one
 *  lacks. */
function Compared({
  entries,
  differences,
  onSelect,
}: {
  entries: Entry[];
  differences: ReadonlyMap<string, Difference>;
  onSelect: (names: string[]) => void;
}) {
  const { t, tf } = useI18n();
  const named = (...wanted: Difference[]) =>
    entries.map(({ name }) => name).filter((name) => wanted.some((one) => differences.get(name) === one));
  const parts = DIFFERENCES.map((one) => ({ one, count: named(one).length })).filter(({ count }) => count > 0);
  const missing = named("only", "newer");
  const seen = parts.reduce((sum, { count }) => sum + count, 0);
  const unseen = differences.size - seen;
  return (
    <div
      role="status"
      title={t("files.compare_hint")}
      className="flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-b bg-sidebar px-2.5 py-1 text-xs text-muted-foreground"
    >
      <span className="min-w-0 flex-1 basis-32">
        {differences.size === 0
          ? t("files.compare_same")
          : [
              ...parts.map(({ one, count }) => tf(`files.compare_count_${one}`, { count })),
              ...(unseen > 0 ? [tf("files.compare_count_unseen", { count: unseen })] : []),
            ].join(", ")}
      </span>
      {missing.length > 0 && (
        <Button size="sm" variant="outline" className="h-6 px-2 text-xs" onClick={() => onSelect(missing)}>
          {t("files.compare_select")}
        </Button>
      )}
    </div>
  );
}

function Tool({ label, icon, ...props }: { label: string; icon: ReactNode } & ComponentProps<"button">) {
  return (
    <button
      type="button"
      title={label}
      aria-label={label}
      className="grid size-6 shrink-0 place-items-center rounded-sm outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/60 disabled:pointer-events-none disabled:opacity-40 data-[state=open]:bg-accent [&_svg]:size-3.5"
      {...props}
    >
      {icon}
    </button>
  );
}

const NO_BOOKMARKS: string[] = [];

function Bookmarks({ panel, disabled }: { panel: Panel; disabled: boolean }) {
  const { t } = useI18n();
  const owner = bookmarkOwner(panel);
  const local = useFiles((s) => s.bookmarks);
  const saved = useSessions((s) => s.sessions.find((session) => session.id === owner)?.bookmarks ?? NO_BOOKMARKS);
  const path = panel.listing?.path ?? "";
  if (owner === undefined) return null;
  const bookmarks = owner === null ? local : saved;
  const marked = bookmarks.includes(path);
  const change = () => saveBookmarks(owner, marked ? bookmarks.filter((b) => b !== path) : [...bookmarks, path]);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Tool
          label={t("files.bookmarks")}
          disabled={disabled}
          icon={<Star className={cn(marked && "fill-warning text-warning")} />}
        />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {bookmarks.map((bookmark) => (
          <DropdownMenuItem
            key={bookmark}
            title={shownName(bookmark)}
            onSelect={() => void goExact(panel.id, bookmark)}
          >
            <Star />
            <span className="truncate">{shownName(bookmark)}</span>
          </DropdownMenuItem>
        ))}
        {bookmarks.length > 0 && <DropdownMenuSeparator />}
        <DropdownMenuItem onSelect={change}>
          {marked ? <StarOff /> : <Plus />}
          {t(marked ? "files.bookmark_remove" : "files.bookmark_add")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
