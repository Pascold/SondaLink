import { Import, Keyboard, Plus, Settings } from "lucide-react";
import { type FormEvent, useState } from "react";

import logo from "../../../../assets/icon/sondalink.svg";
import { Unencrypted } from "@/components/sessions/ConnectBody";
import { Button } from "@/components/ui/button";
import type { AppInfo } from "@/lib/api";
import { Input } from "@/components/ui/input";
import { useI18n } from "@/lib/i18n";
import { type CommandId, commandLabelKey, useKeysLabels } from "@/lib/keymap";
import { type SettingsPage, useApp } from "@/stores/app";
import { showImport } from "@/stores/imports";
import { newSession } from "@/stores/sessions";
import { openAddress } from "@/stores/terminals";

/** The shortcuts the start tab lists. */
const LISTED: CommandId[] = [
  "session.new",
  "tab.close",
  "tab.next",
  "terminal.split",
  "sidebar.toggle",
  "settings.open",
];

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
        <QuickConnection />
        <div className="flex flex-wrap justify-center gap-2">
          <Button variant="outline" size="sm" onClick={() => newSession()}>
            <Plus />
            {t("session.new")}
          </Button>
          <Button variant="outline" size="sm" onClick={showImport}>
            <Import />
            {t("menu.import_sessions")}
          </Button>
        </div>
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

/** Opens a terminal on a server that is not saved. */
function QuickConnection() {
  const { t } = useI18n();
  const [address, setAddress] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const connect = async (event: FormEvent) => {
    event.preventDefault();
    const error = await openAddress(address);
    if (!error) setAddress("");
    setProblem(error && (error.kind === "invalid" ? t(error.problems[0]) : error.message));
  };
  return (
    <form onSubmit={(e) => void connect(e)} className="mt-3 w-full max-w-md text-left">
      <label htmlFor="quick-address" className="mb-1.5 block text-xs font-medium">
        {t("start.quick")}
      </label>
      <div className="flex gap-2">
        <Input
          id="quick-address"
          value={address}
          onChange={(e) => {
            setAddress(e.target.value);
            setProblem(null);
          }}
          placeholder={t("start.quick_hint")}
          aria-invalid={problem !== null}
          spellCheck={false}
          autoComplete="off"
          autoCapitalize="off"
        />
        <Button type="submit" disabled={!address.trim()}>
          {t("start.quick_connect")}
        </Button>
      </div>
      {problem && (
        <p role="alert" className="mt-1.5 text-xs text-destructive">
          {problem}
        </p>
      )}
      {/^\s*ftp:/i.test(address) && (
        <div className="mt-2">
          <Unencrypted />
        </div>
      )}
    </form>
  );
}
