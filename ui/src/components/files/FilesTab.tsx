import { useEffect, useRef } from "react";

import { ErrorBoundary } from "@/components/shell/ErrorBoundary";
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable";
import { useI18n } from "@/lib/i18n";
import type { Tab } from "@/stores/tabs";
import { closeTab, giveUp } from "@/stores/terminals";

import { FilePanel } from "./FilePanel";

/** The files of this computer on the left, those of a server on the right. */
export function FilesTab({ tab, visible }: { tab: Extract<Tab, { kind: "files" }>; visible: boolean }) {
  const { t } = useI18n();
  const place = useRef<HTMLDivElement>(null);
  /** The list that had the keyboard last. */
  const last = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (!visible || document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
    const lists = place.current?.querySelectorAll<HTMLElement>('[role="grid"]');
    (last.current?.isConnected ? last.current : lists?.[lists.length - 1])?.focus();
  }, [visible]);
  return (
    <div
      ref={place}
      className="h-full"
      onFocus={({ target }) => {
        if (target.role === "grid") last.current = target;
      }}
    >
      <ResizablePanelGroup orientation="horizontal">
        <ResizablePanel id="local" minSize={160}>
          <ErrorBoundary>
            <FilePanel id={tab.local} other={tab.remote} title={t("files.this_computer")} onClose={() => closeTab(tab.id)} />
          </ErrorBoundary>
        </ResizablePanel>
        <ResizableHandle />
        <ResizablePanel id="remote" minSize={160}>
          <ErrorBoundary>
            <FilePanel id={tab.remote} other={tab.local} title={tab.title} onClose={() => giveUp(tab)} />
          </ErrorBoundary>
        </ResizablePanel>
      </ResizablePanelGroup>
    </div>
  );
}
