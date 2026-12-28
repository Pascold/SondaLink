import {
  Menubar,
  MenubarContent,
  MenubarItem,
  MenubarMenu,
  MenubarRadioGroup,
  MenubarRadioItem,
  MenubarSeparator,
  MenubarShortcut,
  MenubarSub,
  MenubarSubContent,
  MenubarSubTrigger,
  MenubarTrigger,
} from "@/components/ui/menubar";
import type { Language, Theme } from "@/lib/api";
import { LANGUAGE_NAMES, useI18n } from "@/lib/i18n";
import { useKeysLabels } from "@/lib/keymap";
import { openOutside, useApp } from "@/stores/app";
import { useEdits } from "@/stores/edits";
import { toggleCompare } from "@/stores/files";
import { showImport } from "@/stores/imports";
import { changeSettings, useSettings } from "@/stores/settings";
import { exportConfig, importConfig, newSession } from "@/stores/sessions";
import { showSnippets } from "@/stores/snippets";
import { useTabs } from "@/stores/tabs";
import { split, toggleFiles, useTerminals } from "@/stores/terminals";
import { toggleTransfers } from "@/stores/transfers";
import { showTunnels } from "@/stores/tunnels";

interface Props {
  onCloseTab: () => void;
  onToggleSidebar: () => void;
  onQuit: () => void;
}

const THEMES: Theme[] = ["system", "dark", "light"];
const LANGUAGES: Language[] = ["en", "pl"];
const TRIGGER = "px-2 py-0.5 text-[13px]";

/** The menu at the top of the window. */
export function MenuBar({ onCloseTab, onToggleSidebar, onQuit }: Props) {
  const { t } = useI18n();
  const keys = useKeysLabels();
  const { theme, language } = useSettings((s) => s.settings);
  const noTab = useTabs((s) => s.active === null);
  const open = useTabs((s) => s.open);
  const tab = useTabs((s) => s.tabs.find((tab) => tab.id === s.active));
  const terminal = useTerminals((s) => (tab?.kind === "terminal" ? s.panes[tab.focused] : undefined));
  const canSplit = tab?.kind === "terminal" && tab.panes.length === 1;
  return (
    <Menubar className="h-8 shrink-0 rounded-none border-x-0 border-t-0 bg-sidebar px-1.5 shadow-none">
      <MenubarMenu>
        <MenubarTrigger className={TRIGGER}>{t("menu.file")}</MenubarTrigger>
        <MenubarContent>
          <MenubarItem onSelect={() => newSession()}>
            {t("menu.new_session")}
            <MenubarShortcut>{keys("session.new")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem onSelect={() => showTunnels()}>
            {t("session.tunnels")}
            <MenubarShortcut>{keys("tunnels.open")}</MenubarShortcut>
          </MenubarItem>
          <MenubarSeparator />
          <MenubarItem onSelect={() => open("start")}>
            {t("menu.new_tab")}
            <MenubarShortcut>{keys("tab.new")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem disabled={noTab} onSelect={onCloseTab}>
            {t("menu.close_tab")}
            <MenubarShortcut>{keys("tab.close")}</MenubarShortcut>
          </MenubarItem>
          <MenubarSeparator />
          <MenubarItem onSelect={() => useApp.setState({ settingsPage: "general" })}>
            {t("menu.settings")}
            <MenubarShortcut>{keys("settings.open")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem onSelect={showImport}>{t("menu.import_sessions")}</MenubarItem>
          <MenubarItem onSelect={exportConfig}>{t("menu.export")}</MenubarItem>
          <MenubarItem onSelect={importConfig}>{t("menu.import")}</MenubarItem>
          <MenubarSeparator />
          <MenubarItem onSelect={onQuit}>
            {t("menu.quit")}
            <MenubarShortcut>{keys("app.quit")}</MenubarShortcut>
          </MenubarItem>
        </MenubarContent>
      </MenubarMenu>

      <MenubarMenu>
        <MenubarTrigger className={TRIGGER}>{t("menu.view")}</MenubarTrigger>
        <MenubarContent>
          <MenubarItem onSelect={onToggleSidebar}>
            {t("menu.sidebar")}
            <MenubarShortcut>{keys("sidebar.toggle")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem onSelect={toggleTransfers}>
            {t("transfers.title")}
            <MenubarShortcut>{keys("transfers.toggle")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem onSelect={() => useEdits.setState({ shown: true })}>
            {t("edits.title")}
            <MenubarShortcut>{keys("edits.open")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem disabled={tab?.kind !== "files"} onSelect={toggleCompare}>
            {t("files.compare")}
            <MenubarShortcut>{keys("files.compare")}</MenubarShortcut>
          </MenubarItem>
          <MenubarSeparator />
          <MenubarSub>
            <MenubarSubTrigger>{t("menu.theme")}</MenubarSubTrigger>
            <MenubarSubContent>
              <MenubarRadioGroup value={theme} onValueChange={(v) => changeSettings({ theme: v as Theme })}>
                {THEMES.map((value) => (
                  <MenubarRadioItem key={value} value={value}>
                    {t(`theme.${value}`)}
                  </MenubarRadioItem>
                ))}
              </MenubarRadioGroup>
            </MenubarSubContent>
          </MenubarSub>
          <MenubarSub>
            <MenubarSubTrigger>{t("menu.language")}</MenubarSubTrigger>
            <MenubarSubContent>
              <MenubarRadioGroup
                value={language ?? "system"}
                onValueChange={(v) => changeSettings({ language: v === "system" ? null : (v as Language) })}
              >
                <MenubarRadioItem value="system">{t("language.system")}</MenubarRadioItem>
                {LANGUAGES.map((value) => (
                  <MenubarRadioItem key={value} value={value}>
                    {LANGUAGE_NAMES[value]}
                  </MenubarRadioItem>
                ))}
              </MenubarRadioGroup>
            </MenubarSubContent>
          </MenubarSub>
        </MenubarContent>
      </MenubarMenu>

      <MenubarMenu>
        <MenubarTrigger className={TRIGGER}>{t("menu.terminal")}</MenubarTrigger>
        <MenubarContent>
          <MenubarItem disabled={!terminal} onSelect={() => terminal?.view.copy()}>
            {t("terminal.copy")}
            <MenubarShortcut>{keys("terminal.copy")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem disabled={!terminal} onSelect={() => terminal?.view.pasteClipboard()}>
            {t("terminal.paste")}
            <MenubarShortcut>{keys("terminal.paste")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem disabled={!terminal} onSelect={() => useTerminals.setState({ searching: terminal?.id ?? null })}>
            {t("terminal.search")}
            <MenubarShortcut>{keys("terminal.search")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem onSelect={showSnippets}>
            {t("snippets.menu")}
            <MenubarShortcut>{keys("snippets.open")}</MenubarShortcut>
          </MenubarItem>
          <MenubarSeparator />
          <MenubarItem disabled={!terminal} onSelect={() => toggleFiles()}>
            {t("files.panel")}
            <MenubarShortcut>{keys("files.toggle")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem disabled={!canSplit} onSelect={() => terminal && split(terminal.id, "horizontal")}>
            {t("terminal.split_right")}
            <MenubarShortcut>{keys("terminal.split")}</MenubarShortcut>
          </MenubarItem>
          <MenubarItem disabled={!canSplit} onSelect={() => terminal && split(terminal.id, "vertical")}>
            {t("terminal.split_down")}
          </MenubarItem>
        </MenubarContent>
      </MenubarMenu>

      <MenubarMenu>
        <MenubarTrigger className={TRIGGER}>{t("menu.help")}</MenubarTrigger>
        <MenubarContent>
          <MenubarItem onSelect={() => openOutside("repository")}>{t("menu.repository")}</MenubarItem>
          <MenubarItem onSelect={() => openOutside("issues")}>{t("menu.report_bug")}</MenubarItem>
          <MenubarItem onSelect={() => open("log")}>
            {t("menu.log")}
            <MenubarShortcut>{keys("log.open")}</MenubarShortcut>
          </MenubarItem>
          <MenubarSeparator />
          <MenubarItem onSelect={() => useApp.setState({ aboutOpen: true })}>{t("menu.about")}</MenubarItem>
        </MenubarContent>
      </MenubarMenu>
    </Menubar>
  );
}
