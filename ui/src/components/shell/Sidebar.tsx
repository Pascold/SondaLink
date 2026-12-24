import { PanelLeftClose, Server } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useI18n } from "@/lib/i18n";
import { useKeysLabels, withKeys } from "@/lib/keymap";

/** The left panel, where the saved sessions will be. */
export function Sidebar({ onCollapse }: { onCollapse: () => void }) {
  const { t } = useI18n();
  const keys = useKeysLabels();
  const collapse = withKeys(t("shell.toggle_sidebar"), keys("sidebar.toggle"));
  return (
    <aside className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <div className="flex h-9 shrink-0 items-center justify-between border-b border-sidebar-border pr-1 pl-3">
        <h2 className="truncate text-[11px] font-semibold tracking-wider text-muted-foreground uppercase">
          {t("shell.sessions")}
        </h2>
        <Tooltip>
          <TooltipTrigger asChild>
            <Button variant="ghost" size="icon" className="size-7" aria-label={collapse} onClick={onCollapse}>
              <PanelLeftClose className="size-4" />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom">{collapse}</TooltipContent>
        </Tooltip>
      </div>
      <div className="flex flex-1 flex-col items-center justify-center gap-2 overflow-auto p-6 text-center">
        <Server className="size-8 text-muted-foreground/50" strokeWidth={1.5} />
        <p className="text-muted-foreground">{t("shell.no_sessions")}</p>
        <p className="text-xs text-muted-foreground">{t("shell.no_sessions_hint")}</p>
      </div>
    </aside>
  );
}
