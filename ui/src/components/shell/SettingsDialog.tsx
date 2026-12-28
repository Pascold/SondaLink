import { ArrowDownUp, Keyboard, SlidersHorizontal, SquareTerminal } from "lucide-react";
import { useRef } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { api, type Language, type Theme } from "@/lib/api";
import { LANGUAGE_NAMES, useI18n } from "@/lib/i18n";
import { keymapChanges, keymapOf } from "@/lib/keymap";
import { cn } from "@/lib/utils";
import { type SettingsPage, useApp } from "@/stores/app";
import { changeSettings, setEditor, useSettings } from "@/stores/settings";

import { ShortcutsPage } from "./ShortcutsPage";
import { TerminalPage } from "./TerminalPage";
import { TransfersPage } from "./TransfersPage";

const PAGES: { id: SettingsPage; label: string; icon: typeof Keyboard }[] = [
  { id: "general", label: "settings.tab_general", icon: SlidersHorizontal },
  { id: "terminal", label: "settings.tab_terminal", icon: SquareTerminal },
  { id: "transfers", label: "transfers.title", icon: ArrowDownUp },
  { id: "shortcuts", label: "settings.tab_shortcuts", icon: Keyboard },
];

/** The settings window. Every change applies and is saved at once. */
export function SettingsDialog({ dataFolder }: { dataFolder: string | null }) {
  const { t, tf } = useI18n();
  const page = useApp((s) => s.settingsPage);
  const settings = useSettings((s) => s.settings);
  // Esc ends the wait for the keys of a shortcut, not the window.
  const recording = useRef(false);
  const show = (settingsPage: SettingsPage | null) => useApp.setState({ settingsPage });

  return (
    <Dialog open={page !== null} onOpenChange={(open) => !open && show(null)}>
      <DialogContent
        className={cn(
          "max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto",
          page === "shortcuts" ? "sm:max-w-2xl" : "sm:max-w-md",
        )}
        onEscapeKeyDown={(e) => recording.current && e.preventDefault()}
      >
        <DialogHeader>
          <DialogTitle>{t("settings.title")}</DialogTitle>
          <DialogDescription className="selectable wrap-anywhere">
            {dataFolder ? tf("settings.saved_in", { path: dataFolder }) : t("settings.not_saved")}
          </DialogDescription>
        </DialogHeader>
        <div className="-mt-1 flex flex-wrap gap-1 border-b">
          {PAGES.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              aria-pressed={page === id}
              onClick={() => show(id)}
              className={cn(
                "-mb-px flex items-center gap-1.5 border-b-2 px-2.5 pb-2 text-sm whitespace-nowrap",
                page === id
                  ? "border-primary text-foreground"
                  : "border-transparent text-muted-foreground hover:text-foreground",
              )}
            >
              <Icon className="size-3.5" />
              {t(label)}
            </button>
          ))}
        </div>
        {page === "shortcuts" ? (
          <ShortcutsPage
            keymap={keymapOf(settings.shortcuts)}
            onChange={(keymap) => changeSettings({ shortcuts: keymapChanges(keymap) })}
            onRecording={(on) => (recording.current = on)}
          />
        ) : page === "terminal" ? (
          <TerminalPage
            settings={settings.terminal}
            onChange={(change) => changeSettings({ terminal: { ...settings.terminal, ...change } })}
          />
        ) : page === "transfers" ? (
          <TransfersPage
            settings={settings.transfers}
            onChange={(change) => changeSettings({ transfers: { ...settings.transfers, ...change } })}
          />
        ) : (
          <div className="grid grid-cols-[8rem_1fr] items-center gap-x-4 gap-y-3">
            <Label htmlFor="settings-language">{t("settings.language")}</Label>
            <Select
              value={settings.language ?? "system"}
              onValueChange={(v) => changeSettings({ language: v === "system" ? null : (v as Language) })}
            >
              <SelectTrigger id="settings-language" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="system">{t("language.system")}</SelectItem>
                <SelectItem value="en">{LANGUAGE_NAMES.en}</SelectItem>
                <SelectItem value="pl">{LANGUAGE_NAMES.pl}</SelectItem>
              </SelectContent>
            </Select>

            <Label htmlFor="settings-theme">{t("settings.theme")}</Label>
            <Select value={settings.theme} onValueChange={(v) => changeSettings({ theme: v as Theme })}>
              <SelectTrigger id="settings-theme" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="system">{t("theme.system")}</SelectItem>
                <SelectItem value="dark">{t("theme.dark")}</SelectItem>
                <SelectItem value="light">{t("theme.light")}</SelectItem>
              </SelectContent>
            </Select>

            <Label htmlFor="settings-editor">{t("settings.editor")}</Label>
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <span className="selectable min-w-0 flex-1 basis-24 truncate text-sm" title={settings.editor}>
                {settings.editor.split(/[\\/]/).at(-1) || t("settings.editor_system")}
              </span>
              <Button
                id="settings-editor"
                size="sm"
                variant="outline"
                aria-describedby="settings-editor-hint"
                onClick={() => setEditor(api.pickEditor())}
              >
                {t("settings.editor_pick")}
              </Button>
              {settings.editor && (
                <Button size="sm" variant="ghost" onClick={() => setEditor(api.forgetEditor())}>
                  {t("settings.editor_forget")}
                </Button>
              )}
            </div>
            <p id="settings-editor-hint" className="col-start-2 -mt-2 text-xs text-muted-foreground">
              {t("settings.editor_hint")}
            </p>

            <label className="col-span-2 flex items-start gap-2 text-sm">
              <Checkbox
                className="mt-0.5"
                checked={settings.restoreTabs}
                onCheckedChange={(on) => changeSettings({ restoreTabs: on === true })}
              />
              <span>
                {t("settings.restore_tabs")}
                <span className="block text-xs text-muted-foreground">{t("settings.restore_tabs_hint")}</span>
              </span>
            </label>

            <label className="col-span-2 flex items-start gap-2 text-sm">
              <Checkbox
                className="mt-0.5"
                checked={settings.checkUpdates}
                onCheckedChange={(on) => changeSettings({ checkUpdates: on === true })}
              />
              <span>
                {t("settings.updates")}
                <span className="block text-xs text-muted-foreground">{t("settings.updates_hint")}</span>
              </span>
            </label>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
