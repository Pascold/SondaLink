import { Folder, SquareTerminal } from "lucide-react";
import { useEffect, useRef } from "react";

import { Button } from "@/components/ui/button";
import { useI18n } from "@/lib/i18n";
import { openKept } from "@/stores/kept";
import { useSessions } from "@/stores/sessions";
import type { Tab } from "@/stores/tabs";

/** A tab of last time that waits for a click to connect. */
export function KeptTab({ tab }: { tab: Extract<Tab, { kind: "kept" }> }) {
  const { t } = useI18n();
  const session = useSessions((s) => s.sessions.find(({ id }) => id === tab.session));
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    // Who walks through the tabs with the arrow keys stays there.
    if (!document.activeElement?.closest('[role="tablist"], [role="dialog"], [role="alertdialog"]')) {
      button.current?.focus();
    }
  }, []);
  if (!session) return null;
  const { layout } = tab;
  const Icon = layout.kind === "files" ? Folder : SquareTerminal;
  const user = session.user && `${session.user}@`;
  return (
    <div className="grid h-full overflow-auto">
      <div className="m-auto flex max-w-md flex-col items-center gap-2 p-8 text-center">
        <Icon className="size-8 text-muted-foreground" />
        <h2 className="text-lg font-semibold wrap-anywhere">{session.name}</h2>
        <p className="selectable text-sm wrap-anywhere text-muted-foreground">
          {user}
          {session.host}:{session.port}
        </p>
        {layout.kind === "files" && layout.remoteFolder && (
          <p className="selectable font-mono text-xs wrap-anywhere text-muted-foreground">{layout.remoteFolder}</p>
        )}
        <Button ref={button} className="mt-2" onClick={() => openKept(tab)}>
          {t("shell.kept_connect")}
        </Button>
        <p className="mt-2 text-xs text-muted-foreground">{t("shell.kept_hint")}</p>
      </div>
    </div>
  );
}
