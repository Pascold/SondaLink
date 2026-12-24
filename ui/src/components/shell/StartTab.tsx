import { Keyboard, Plus, Settings } from "lucide-react";

import logo from "../../../../assets/icon/sondalink.svg";
import { Button } from "@/components/ui/button";
import type { AppInfo } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { type CommandId, commandLabelKey, useKeysLabels } from "@/lib/keymap";
import { type SettingsPage, useApp } from "@/stores/app";
import { newSession } from "@/stores/sessions";

/** The shortcuts the start tab lists. */
const LISTED: CommandId[] = ["session.new", "tab.new", "tab.close", "tab.next", "sidebar.toggle", "settings.open"];

export function StartTab({ app }: { app: AppInfo }) {
  const { t } = useI18n();
  const keys = useKeysLabels();
  const openSettings = (settingsPage: SettingsPage) => useApp.setState({ settingsPage });
  return (
    <div className="grid h-full overflow-auto">
      <div className="m-auto flex flex-col items-center gap-3 p-8 text-center">
        <img src={logo} alt="" className="size-20" draggable={false} />
        <h1 className="text-2xl font-semibold tracking-tight">{app.name}</h1>
        <p className="max-w-md text-muted-foreground">{t("start.tagline")}</p>
        <p className="max-w-md text-xs text-muted-foreground">{t("start.early")}</p>
        <Button className="mt-2" onClick={() => newSession()}>
          <Plus />
          {t("session.new")}
        </Button>
        <dl className="mt-4 grid grid-cols-[auto_auto] gap-x-6 gap-y-1.5 text-left text-xs text-muted-foreground">
          {LISTED.map((id) => (
            <div key={id} className="contents">
              <dt>{t(commandLabelKey(id))}</dt>
              <dd className="justify-self-end">
                <kbd className="rounded border bg-muted px-1.5 font-mono text-[11px] text-foreground/80">
                  {keys(id) || t("shortcuts.none")}
                </kbd>
              </dd>
            </div>
          ))}
        </dl>
        <p className="mt-3 max-w-sm text-xs text-muted-foreground">{t("start.hint")}</p>
        <div className="flex flex-wrap justify-center gap-2">
          <Button size="sm" variant="outline" className="h-7 gap-1.5" onClick={() => openSettings("general")}>
            <Settings className="size-3.5" />
            {t("start.settings")}
          </Button>
          <Button size="sm" variant="outline" className="h-7 gap-1.5" onClick={() => openSettings("shortcuts")}>
            <Keyboard className="size-3.5" />
            {t("start.shortcuts")}
          </Button>
        </div>
      </div>
    </div>
  );
}
