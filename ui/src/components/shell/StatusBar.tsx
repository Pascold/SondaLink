import { CircleAlert, Info, Plug, X } from "lucide-react";

import type { AppInfo } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useApp } from "@/stores/app";

/** The bar at the bottom: the connection, a message if there is one, and
 *  the version. */
export function StatusBar({ app }: { app: AppInfo }) {
  const { t, tf } = useI18n();
  const notice = useApp((s) => s.notice);
  const text = notice && ("text" in notice ? notice.text : tf(notice.key, notice.args));
  const info = notice !== null && "info" in notice && notice.info;
  const Icon = info ? Info : CircleAlert;
  return (
    <footer className="flex h-6 shrink-0 items-center gap-3 border-t bg-sidebar px-2.5 text-xs text-muted-foreground">
      <span className="flex shrink-0 items-center gap-1.5">
        <Plug className="size-3.5" />
        {t("status.not_connected")}
      </span>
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
      <span className="ml-auto shrink-0 tabular-nums">
        {app.name} v{app.version}
      </span>
    </footer>
  );
}
