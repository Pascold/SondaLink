import { Loader2, Unplug } from "lucide-react";
import { useEffect, useRef } from "react";

import { ConnectBody } from "@/components/sessions/ConnectBody";
import { ErrorBoundary } from "@/components/shell/ErrorBoundary";
import { Button } from "@/components/ui/button";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { useI18n } from "@/lib/i18n";
import { useKeysLabels } from "@/lib/keymap";
import { isMac } from "@/lib/platform";
import { cn } from "@/lib/utils";
import { useConnect } from "@/stores/connect";
import type { Tab } from "@/stores/tabs";
import { closePane, reconnect, split, useTerminals } from "@/stores/terminals";

import { SearchBar } from "./SearchBar";

/** One terminal or two. It stays there while another tab is shown. */
export function TerminalTab({ tab, visible }: { tab: Extract<Tab, { kind: "terminal" }>; visible: boolean }) {
  const [first, second] = tab.panes;
  const pane = (id: string) => (
    <ErrorBoundary key={id}>
      <TerminalPane id={id} visible={visible} alone={!second} focused={tab.focused === id} />
    </ErrorBoundary>
  );
  // The group stays when the second one comes or goes: a terminal that
  // moved to another parent would lose the keyboard.
  return (
    <ResizablePanelGroup orientation={tab.direction ?? "horizontal"} className="h-full">
      <ResizablePanel key={first} id={first} minSize="15%">
        {pane(first)}
      </ResizablePanel>
      {second && <ResizableHandle />}
      {second && (
        <ResizablePanel key={second} id={second} minSize="15%">
          {pane(second)}
        </ResizablePanel>
      )}
    </ResizablePanelGroup>
  );
}

interface PaneProps {
  id: string;
  visible: boolean;
  alone: boolean;
  focused: boolean;
}

function TerminalPane({ id, visible, alone, focused }: PaneProps) {
  const { t, tf } = useI18n();
  const keys = useKeysLabels();
  const pane = useTerminals((s) => s.panes[id]);
  const link = useTerminals((s) => (s.link?.pane === id ? s.link.url : null));
  const searching = useTerminals((s) => s.searching === id);
  const connection = useConnect((s) => (pane ? s.connections[pane.request] : undefined));
  const place = useRef<HTMLDivElement>(null);
  const view = pane?.view;

  useEffect(() => {
    if (place.current) view?.attach(place.current);
  }, [view]);
  useEffect(() => {
    view?.setVisible(visible);
    return () => view?.setVisible(false);
  }, [view, visible]);
  // The keyboard goes to the terminal of the tab that is shown, unless a
  // dialog has it. A question of its connection takes it by itself.
  useEffect(() => {
    if (visible && focused && !document.querySelector('[role="dialog"], [role="alertdialog"]')) view?.focus();
    // Only when the tab changes; the focus sets `focused` by itself.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, visible]);

  if (!pane || !view) return null;
  const waiting = connection && !connection.ended && !(connection.outcome && "ok" in connection.outcome);
  const ended = connection?.ended;
  const status = ended?.kind === "exited" ? ended.status : null;

  return (
    <div className="flex h-full min-h-0 flex-col">
      {searching && <SearchBar view={view} />}
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <div className="relative min-h-0 flex-1 overflow-hidden">
            <div ref={place} className="absolute inset-0" />
            {link && (
              <p className="pointer-events-none absolute bottom-1 left-1 z-10 max-w-[90%] truncate rounded border bg-popover px-2 py-0.5 text-xs text-popover-foreground">
                {tf("terminal.link_hint", { url: link, keys: isMac ? "⌘" : "Ctrl" })}
              </p>
            )}
            {waiting && (
              <div
                className={cn("absolute inset-0 z-20 grid overflow-auto p-4", pane.used ? "bg-background/60" : "bg-background")}
                onContextMenu={(e) => e.stopPropagation()}
              >
                <section
                  aria-label={tf("connect.title", { name: connection.name })}
                  className="m-auto grid w-full max-w-md gap-4 rounded-lg border bg-card p-5 shadow-sm"
                >
                  <h2 className="text-base leading-snug font-semibold wrap-anywhere">
                    {tf("connect.title", { name: connection.name })}
                  </h2>
                  <ConnectBody connection={connection} onClose={() => closePane(id)} onRetry={() => reconnect(id)} />
                </section>
              </div>
            )}
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent onCloseAutoFocus={(e) => e.preventDefault()}>
          <ContextMenuItem disabled={!view.term.hasSelection()} onSelect={() => view.copy()}>
            {t("terminal.copy")}
            <ContextMenuShortcut>{keys("terminal.copy")}</ContextMenuShortcut>
          </ContextMenuItem>
          <ContextMenuItem disabled={!!ended} onSelect={() => view.pasteClipboard()}>
            {t("terminal.paste")}
            <ContextMenuShortcut>{keys("terminal.paste")}</ContextMenuShortcut>
          </ContextMenuItem>
          <ContextMenuItem onSelect={() => view.term.selectAll()}>{t("terminal.select_all")}</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem onSelect={() => useTerminals.setState({ searching: id })}>
            {t("terminal.search")}
            <ContextMenuShortcut>{keys("terminal.search")}</ContextMenuShortcut>
          </ContextMenuItem>
          <ContextMenuItem onSelect={() => view.term.clear()}>{t("terminal.clear")}</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem disabled={!alone} onSelect={() => split(id, "horizontal")}>
            {t("terminal.split_right")}
            <ContextMenuShortcut>{keys("terminal.split")}</ContextMenuShortcut>
          </ContextMenuItem>
          <ContextMenuItem disabled={!alone} onSelect={() => split(id, "vertical")}>
            {t("terminal.split_down")}
          </ContextMenuItem>
          <ContextMenuItem onSelect={() => closePane(id)}>{t("terminal.close_pane")}</ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      {ended && (
        <div role="status" className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1.5 border-t bg-sidebar px-3 py-1.5 text-xs">
          <Unplug className={cn("size-4 shrink-0", ended.kind === "lost" ? "text-destructive" : "text-muted-foreground")} />
          <span
            className="selectable min-w-0 flex-1 basis-40 wrap-anywhere"
            title={ended.kind === "lost" ? ended.error.detail : undefined}
          >
            {ended.kind === "lost"
              ? t("terminal.lost")
              : status
                ? tf("terminal.exited_status", { status })
                : t("terminal.exited")}{" "}
            <span className="text-muted-foreground">{t("terminal.reconnect_hint")}</span>
          </span>
          <Button size="sm" className="h-6 text-xs" onClick={() => reconnect(id)}>
            {t("terminal.reconnect")}
          </Button>
          <Button size="sm" variant="ghost" className="h-6 text-xs" onClick={() => closePane(id)}>
            {t("common.close")}
          </Button>
        </div>
      )}
    </div>
  );
}

/** The mark of a terminal tab: busy, open or ended. */
export function TerminalMark({ panes }: { panes: string[] }) {
  const state = useConnect((s) => {
    const all = panes.map((id) => s.connections[useTerminals.getState().panes[id]?.request ?? -1]);
    if (all.some((c) => c && !c.outcome)) return "busy";
    return all.some((c) => c?.outcome && "ok" in c.outcome && !c.ended) ? "open" : "ended";
  });
  if (state === "busy") return <Loader2 className="size-3.5 shrink-0 animate-spin" />;
  return (
    <span className="grid size-3.5 shrink-0 place-items-center">
      <span className={cn("size-2 rounded-full", state === "open" ? "bg-success" : "bg-muted-foreground/50")} />
    </span>
  );
}
