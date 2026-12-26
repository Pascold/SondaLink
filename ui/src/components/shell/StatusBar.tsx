import { CircleAlert, CircleArrowUp, Info, LockOpen, Plug, PlugZap, SquarePen, Waypoints, X } from "lucide-react";

import type { AppInfo } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { openOutside, useApp } from "@/stores/app";
import { useConnect } from "@/stores/connect";
import { isUnsent, useEdits } from "@/stores/edits";
import { useFiles } from "@/stores/files";
import { useSettings } from "@/stores/settings";
import { useTabs } from "@/stores/tabs";
import { useTerminals } from "@/stores/terminals";
import { showTunnels, useOpenTunnels } from "@/stores/tunnels";

/** How many tunnels are open; it takes the user to them. */
function TunnelsButton() {
  const { tf } = useI18n();
  const count = useOpenTunnels();
  if (count === 0) return null;
  return (
    <button type="button" onClick={() => showTunnels()} className={BUTTON}>
      <Waypoints className="size-3.5 text-success" />
      {tf("tunnels.open_count", { count })}
    </button>
  );
}

const BUTTON = "flex shrink-0 items-center gap-1.5 rounded-sm px-1 hover:bg-accent hover:text-foreground";

/** Files that are open in other programs, first of all unsent ones. */
function EditsButton() {
  const { tf } = useI18n();
  const list = useEdits((s) => s.list);
  const unsent = list.filter(isUnsent).length;
  if (list.length === 0) return null;
  return (
    <button type="button" onClick={() => useEdits.setState({ shown: true })} className={BUTTON}>
      <SquarePen className={cn("size-3.5", unsent > 0 && "text-warning")} />
      {unsent > 0 ? tf("edits.unsent_count", { count: unsent }) : tf("edits.count", { count: list.length })}
    </button>
  );
}

/** A newer release, if there is one. */
function UpdateButton({ current }: { current: string }) {
  const { tf } = useI18n();
  const release = useApp((s) => s.release);
  const wanted = useSettings((s) => s.settings.checkUpdates);
  if (!release || !wanted) return null;
  const { version } = release;
  return (
    <button
      type="button"
      onClick={() => openOutside("release")}
      title={tf("status.update_hint", { version, current })}
      className={cn(BUTTON, "text-primary")}
    >
      <CircleArrowUp className="size-3.5" />
      {tf("status.update", { version })}
    </button>
  );
}

/** The bar at the bottom: the connection, a message if there is one, and
 *  the version. */
export function StatusBar({ app }: { app: AppInfo }) {
  const { t, tf } = useI18n();
  const tab = useTabs(({ tabs, active }) => tabs.find((tab) => tab.id === active));
  const pane = useTerminals((s) => (tab?.kind === "terminal" ? s.panes[tab.focused] : undefined));
  const remote = useFiles((s) => (tab?.kind === "files" ? s.panels[tab.remote]?.remote : undefined));
  const place = pane ?? remote;
  const connection = useConnect((s) => (place ? s.connections[place.request] : undefined));
  const server = connection?.outcome && "ok" in connection.outcome && !connection.ended ? connection.outcome.ok : null;
  const notice = useApp((s) => s.notice);
  const text = notice && ("text" in notice ? notice.text : tf(notice.key, notice.args));
  const info = notice !== null && "info" in notice && notice.info;
  const Icon = info ? Info : CircleAlert;
  return (
    <footer className="flex h-6 shrink-0 items-center gap-3 border-t bg-sidebar px-2.5 text-xs text-muted-foreground">
      {server && place ? (
        <span className="flex min-w-0 items-center gap-1.5">
          <PlugZap className="size-3.5 shrink-0 text-success" />
          <span className="selectable truncate">
            {place.user}@{place.server.host}:{place.server.port} · {server.software}
          </span>
          {!server.hostKey && (
            <span className="flex shrink-0 items-center gap-1 text-destructive" title={t("connect.plain_password")}>
              <LockOpen className="size-3.5" />
              {t("status.not_encrypted")}
            </span>
          )}
        </span>
      ) : (
        <span className="flex shrink-0 items-center gap-1.5">
          <Plug className="size-3.5" />
          {t("status.not_connected")}
        </span>
      )}
      {text && (
        <span role="alert" className={cn("flex min-w-0 items-center gap-1.5", !info && "text-destructive")}>
          <Icon className="size-3.5 shrink-0" />
          <span className="selectable truncate" title={text}>
            {text}
          </span>
          <button
            type="button"
            onClick={() => useApp.setState({ notice: null })}
            title={t("shell.dismiss")}
            aria-label={t("shell.dismiss")}
            className="grid size-4 shrink-0 place-items-center rounded-sm hover:bg-accent"
          >
            <X className="size-3" />
          </button>
        </span>
      )}
      <span className="ml-auto" />
      <EditsButton />
      <TunnelsButton />
      <UpdateButton current={app.version} />
      <span className="shrink-0 tabular-nums">
        {app.name} v{app.version}
      </span>
    </footer>
  );
}
