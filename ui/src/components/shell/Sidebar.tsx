import { PanelLeftClose, Plus } from "lucide-react";

import { SessionList } from "@/components/sessions/SessionList";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useI18n } from "@/lib/i18n";
import { useKeysLabels, withKeys } from "@/lib/keymap";
import { newSession } from "@/stores/sessions";

/** The left panel with the saved sessions. */
export function Sidebar({ onCollapse }: { onCollapse: () => void }) {
  const { t } = useI18n();
  const keys = useKeysLabels();
  const collapse = withKeys(t("shell.toggle_sidebar"), keys("sidebar.toggle"));
  const add = withKeys(t("session.new"), keys("session.new"));
  return (
    <aside className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <div className="flex h-9 shrink-0 items-center justify-between border-b border-sidebar-border pr-1 pl-3">
        <h2 className="truncate text-[11px] font-semibold tracking-wider text-muted-foreground uppercase">
          {t("shell.sessions")}
        </h2>
        <Tooltip>
          <TooltipTrigger asChild>
            <Button variant="ghost" size="icon" className="ml-auto size-7" aria-label={add} onClick={() => newSession()}>
              <Plus className="size-4" />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom">{add}</TooltipContent>
        </Tooltip>
        <Tooltip>
          <TooltipTrigger asChild>
            <Button variant="ghost" size="icon" className="size-7" aria-label={collapse} onClick={onCollapse}>
              <PanelLeftClose className="size-4" />
            </Button>
          </TooltipTrigger>
          <TooltipContent side="bottom">{collapse}</TooltipContent>
        </Tooltip>
      </div>
      <SessionList />
    </aside>
  );
}
