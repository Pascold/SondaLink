import { getCurrentWindow } from "@tauri-apps/api/window";
import { Folder, House, PanelLeftOpen, ScrollText, SquareTerminal } from "lucide-react";
import { useEffect, useState } from "react";
import { usePanelRef } from "react-resizable-panels";

import { DragLabel } from "@/components/files/DragLabel";
import { EditDialogs } from "@/components/files/EditDialogs";
import { FilesDialogs } from "@/components/files/FilesDialogs";
import { FilesTab } from "@/components/files/FilesTab";
import { ConnectDialog } from "@/components/sessions/ConnectDialog";
import { DeleteSessionDialog } from "@/components/sessions/DeleteSessionDialog";
import { ImportDialog } from "@/components/sessions/ImportDialog";
import { SessionDialog } from "@/components/sessions/SessionDialog";
import { SnippetsDialog } from "@/components/terminal/SnippetsDialog";
import { TerminalDialogs } from "@/components/terminal/TerminalDialogs";
import { ConnectionMark, TerminalTab } from "@/components/terminal/TerminalTab";
import { TransferBar } from "@/components/transfers/TransferBar";
import { TransferDialogs } from "@/components/transfers/TransferDialogs";
import { TransferList } from "@/components/transfers/TransferList";
import { TunnelsDialog } from "@/components/tunnels/TunnelsDialog";
import { AboutDialog } from "@/components/shell/AboutDialog";
import { ErrorBoundary } from "@/components/shell/ErrorBoundary";
import { KeptTab } from "@/components/shell/KeptTab";
import { LogTab } from "@/components/shell/LogTab";
import { MenuBar } from "@/components/shell/MenuBar";
import { SettingsDialog } from "@/components/shell/SettingsDialog";
import { Sidebar } from "@/components/shell/Sidebar";
import { StartTab } from "@/components/shell/StartTab";
import { StatusBar } from "@/components/shell/StatusBar";
import { TabBar, type TabInfo } from "@/components/shell/TabBar";
import { Button } from "@/components/ui/button";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { useShortcuts } from "@/hooks/useShortcuts";
import { api, type Startup } from "@/lib/api";
import { listenToDrops } from "@/lib/drag";
import { type I18n, I18nContext, makeI18n } from "@/lib/i18n";
import { keymapOf, useKeymap, useKeysLabels, withKeys } from "@/lib/keymap";
import { applyTerminalSettings } from "@/lib/terminal";
import { applyTheme } from "@/lib/theme";
import { listenToUpdates, useApp } from "@/stores/app";
import { listenToWorker } from "@/stores/connect";
import { listenToEdits, useEdits } from "@/stores/edits";
import { loadBookmarks, toggleCompare } from "@/stores/files";
import { keepTabs, openKept } from "@/stores/kept";
import { colorOf, loadSessions, newSession, useSessions } from "@/stores/sessions";
import { settingsSaved, useSettings } from "@/stores/settings";
import { showSnippets } from "@/stores/snippets";
import { type Tab, useTabs } from "@/stores/tabs";
import { activePane, closeTab, focusOtherPane, split, toggleFiles, useTerminals } from "@/stores/terminals";
import { listenToTransfers, pauseTransfers, toggleTransfers, useTransfers, whereOf } from "@/stores/transfers";
import { showTunnels } from "@/stores/tunnels";

const SIDEBAR_KEY = "sondalink.sidebar";
const QUEUE_KEY = "sondalink.queueHeight";
/** Narrowest and widest side panel, and the narrowest main area. */
const SIDEBAR_WIDTHS = [180, 480] as const;
const MAIN_WIDTH = 320;

interface SidebarState {
  width: number;
  collapsed: boolean;
}

/** Width and visibility of the side panel, kept by the web view. */
function loadSidebar(): SidebarState {
  try {
    const saved = JSON.parse(localStorage.getItem(SIDEBAR_KEY) ?? "null");
    if (typeof saved?.width === "number") {
      const [min, max] = SIDEBAR_WIDTHS;
      return { width: Math.min(max, Math.max(min, saved.width)), collapsed: saved.collapsed === true };
    }
  } catch {
    // A broken value only loses the width.
  }
  return { width: 240, collapsed: false };
}

function saveSidebar(state: SidebarState) {
  try {
    localStorage.setItem(SIDEBAR_KEY, JSON.stringify(state));
  } catch {
    // Not keeping the width is fine.
  }
}

export function App() {
  const [startup, setStartup] = useState<Startup | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    api.startup().then(
      (reply) => {
        useSettings.setState({
          settings: reply.settings,
          i18n: makeI18n(reply.texts.language, reply.texts.texts),
        });
        useKeymap.getState().set(keymapOf(reply.settings.shortcuts));
        useApp.setState({ notice: reply.notice });
        setStartup(reply);
      },
      (error) => {
        setFailed(String(error));
        // Otherwise nothing would ever show the hidden window.
        getCurrentWindow()
          .show()
          .catch(() => {});
      },
    );
  }, []);
  if (failed) return <p className="selectable p-6 text-destructive">{failed}</p>;
  if (!startup) return null;
  return <Shell startup={startup} />;
}

function Shell({ startup: { app, dataFolder } }: { startup: Startup }) {
  const i18n = useSettings((s) => s.i18n);
  const theme = useSettings((s) => s.settings.theme);
  const keys = useKeysLabels();
  const sessions = useSessions((s) => s.sessions);
  const terminal = useSettings((s) => s.settings.terminal);
  const { tabs, active, activate, open, step } = useTabs();
  const activeTab = tabs.find((tab) => tab.id === active);

  // The window starts hidden and is shown with the right theme, so it never
  // flashes white.
  useEffect(() => applyTheme(theme), [theme]);
  useEffect(() => {
    getCurrentWindow()
      .show()
      .catch(() => {});
  }, []);
  useEffect(() => {
    document.documentElement.lang = i18n.language;
  }, [i18n.language]);

  // Terminals take the colours of the window, also when the system changes
  // them.
  useEffect(() => {
    applyTerminalSettings(terminal);
    const observer = new MutationObserver(() => applyTerminalSettings(terminal));
    observer.observe(document.documentElement, { attributeFilter: ["class"] });
    return () => observer.disconnect();
  }, [terminal]);

  useEffect(() => loadSessions(keepTabs), []);
  useEffect(loadBookmarks, []);
  useEffect(listenToWorker, []);
  useEffect(listenToTransfers, []);
  useEffect(listenToEdits, []);
  useEffect(listenToDrops, []);
  useEffect(listenToUpdates, []);

  // The queue is below the files, and elsewhere if there is something in
  // it or the user opened it.
  const openQueue = useTransfers((s) => s.open[whereOf(activeTab?.kind)]);
  const busy = useTransfers((s) => s.summary.queued + s.summary.failed > 0);
  const showQueue = activeTab?.kind === "files" || busy || openQueue;
  const [queueHeight] = useState(() => Number(localStorage.getItem(QUEUE_KEY)) || 150);

  const sidebarRef = usePanelRef();
  const [sidebar] = useState(loadSidebar);
  const [collapsed, setCollapsed] = useState(sidebar.collapsed);
  const toggleSidebar = () => {
    if (sidebarRef.current?.isCollapsed()) sidebarRef.current.expand();
    else sidebarRef.current?.collapse();
  };
  useEffect(() => {
    if (sidebar.collapsed) sidebarRef.current?.collapse();
  }, [sidebar.collapsed, sidebarRef]);

  const closeActive = () => active && closeTab(active);
  const quit = () => {
    void settingsSaved().then(() => getCurrentWindow().close());
  };
  useShortcuts(
    {
      "session.new": () => newSession(),
      "tab.new": () => open("start"),
      "tab.close": closeActive,
      "tab.next": () => step(1),
      "tab.previous": () => step(-1),
      "terminal.copy": () => activePane()?.view.copy(),
      "terminal.paste": () => activePane()?.view.pasteClipboard(),
      "terminal.search": () => useTerminals.setState({ searching: activePane()?.id ?? null }),
      "terminal.split": () => {
        const pane = activePane();
        if (pane) split(pane.id, "horizontal");
      },
      "terminal.other": focusOtherPane,
      "snippets.open": showSnippets,
      "files.toggle": () => toggleFiles(),
      "files.compare": toggleCompare,
      "edits.open": () => useEdits.setState({ shown: true }),
      "transfers.toggle": toggleTransfers,
      "transfers.pause": () => pauseTransfers(!useTransfers.getState().summary.paused),
      "tunnels.open": () => showTunnels(),
      "sidebar.toggle": toggleSidebar,
      "settings.open": () => useApp.setState({ settingsPage: "general" }),
      "log.open": () => open("log"),
      "app.quit": quit,
    },
    // Ctrl+1 to Ctrl+8 choose a tab, Ctrl+9 the last one, as in browsers.
    (digit) => {
      const tab = digit === 9 ? tabs.at(-1) : tabs[digit - 1];
      if (tab) activate(tab.id);
    },
  );

  const markOf = (tab: Tab) =>
    "session" in tab ? sessions.find((session) => session.id === tab.session)?.color : undefined;

  const showSidebar = withKeys(i18n.t("shell.toggle_sidebar"), keys("sidebar.toggle"));
  return (
    <I18nContext.Provider value={i18n}>
      <div className="flex h-full flex-col">
        <MenuBar onCloseTab={closeActive} onToggleSidebar={toggleSidebar} onQuit={quit} />
        <ResizablePanelGroup orientation="horizontal" className="min-h-0 flex-1">
          <ResizablePanel
            panelRef={sidebarRef}
            defaultSize={sidebar.width}
            minSize={SIDEBAR_WIDTHS[0]}
            maxSize={SIDEBAR_WIDTHS[1]}
            collapsible
            collapsedSize={0}
            // The side panel keeps its width when the window changes its own.
            groupResizeBehavior="preserve-pixel-size"
            onResize={({ inPixels }) => {
              const collapsed = inPixels === 0;
              setCollapsed(collapsed);
              // A window without room for both hides the panel by itself;
              // that is not the choice of the user.
              if (window.innerWidth < SIDEBAR_WIDTHS[0] + MAIN_WIDTH) return;
              saveSidebar({ width: collapsed ? loadSidebar().width : inPixels, collapsed });
            }}
          >
            <Sidebar onCollapse={toggleSidebar} />
          </ResizablePanel>
          <ResizableHandle />
          <ResizablePanel minSize={MAIN_WIDTH}>
            <main className="flex h-full min-w-0 flex-col">
              <TabBar
                tabs={tabs.map((tab) => {
                  const color = markOf(tab);
                  const info = describeTab(tab, i18n);
                  if (!color || color === "none") return info;
                  const hint = `${info.title} · ${i18n.t(`session.color_${color}`)}`;
                  return { ...info, hint, color: colorOf(color) };
                })}
                active={active}
                onSelect={activate}
                onClose={closeTab}
                onEnter={(id) => {
                  const tab = tabs.find((tab) => tab.id === id);
                  if (tab?.kind === "kept") openKept(tab);
                }}
                onNew={() => open("start")}
                leading={
                  collapsed && (
                    <Button
                      variant="ghost"
                      size="icon"
                      className="m-1 size-7"
                      title={showSidebar}
                      aria-label={showSidebar}
                      onClick={toggleSidebar}
                    >
                      <PanelLeftOpen className="size-4" />
                    </Button>
                  )
                }
              />
              <ResizablePanelGroup orientation="vertical" className="min-h-0 flex-1">
                <ResizablePanel key="tab" id="tab" minSize={100}>
                  <div
                    id="tab-panel"
                    role="tabpanel"
                    aria-labelledby={active ? `tab-${active}` : undefined}
                    className="h-full"
                  >
                    {/* Terminals go on while another tab is shown, and file
                    panels stay as they are. */}
                    {tabs.map(
                      (tab) =>
                        (tab.kind === "terminal" || tab.kind === "files") && (
                          <div
                            key={tab.id}
                            className={tab.id === active ? "h-full" : "hidden"}
                            style={{ borderTop: colorOf(markOf(tab)) && `3px solid ${colorOf(markOf(tab))}` }}
                          >
                            {tab.kind === "files" ? (
                              <FilesTab tab={tab} visible={tab.id === active} />
                            ) : (
                              <TerminalTab tab={tab} visible={tab.id === active} />
                            )}
                          </div>
                        ),
                    )}
                    {activeTab?.kind === "terminal" || activeTab?.kind === "files" ? null : activeTab ? (
                      <ErrorBoundary key={activeTab.id}>
                        {activeTab.kind === "start" ? (
                          <StartTab app={app} />
                        ) : activeTab.kind === "kept" ? (
                          <KeptTab tab={activeTab} />
                        ) : (
                          <LogTab />
                        )}
                      </ErrorBoundary>
                    ) : (
                      <div className="grid h-full place-items-center text-muted-foreground">
                        {i18n.t("shell.no_tabs")}
                      </div>
                    )}
                  </div>
                </ResizablePanel>
                {openQueue && <ResizableHandle />}
                {openQueue && (
                  <ResizablePanel
                    key="queue"
                    id="queue"
                    defaultSize={queueHeight}
                    minSize={70}
                    groupResizeBehavior="preserve-pixel-size"
                    onResize={({ inPixels }) => localStorage.setItem(QUEUE_KEY, String(Math.round(inPixels)))}
                  >
                    <ErrorBoundary>
                      <TransferList />
                    </ErrorBoundary>
                  </ResizablePanel>
                )}
              </ResizablePanelGroup>
              {showQueue && <TransferBar open={openQueue} />}
            </main>
          </ResizablePanel>
        </ResizablePanelGroup>
        <StatusBar app={app} />
      </div>
      <SettingsDialog dataFolder={dataFolder} />
      <SessionDialog />
      <ImportDialog />
      <DeleteSessionDialog />
      <ConnectDialog />
      <TerminalDialogs />
      <FilesDialogs />
      <EditDialogs />
      <TransferDialogs />
      <TunnelsDialog />
      <SnippetsDialog />
      <DragLabel />
      <AboutDialog app={app} />
    </I18nContext.Provider>
  );
}

function describeTab(tab: Tab, { t }: I18n): TabInfo {
  const { id } = tab;
  const icon = "size-3.5 shrink-0";
  switch (tab.kind) {
    case "terminal":
    case "files":
      return { id, title: tab.title, icon: <ConnectionMark tab={tab} /> };
    case "kept": {
      const Icon = tab.layout.kind === "files" ? Folder : SquareTerminal;
      return { id, title: tab.title, icon: <Icon className={`${icon} opacity-60`} /> };
    }
    case "start":
      return { id, title: t("shell.start_tab"), icon: <House className={icon} /> };
    case "log":
      return { id, title: t("shell.log_tab"), icon: <ScrollText className={icon} /> };
  }
}
