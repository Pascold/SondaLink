import { Plus, X } from "lucide-react";
import { type KeyboardEvent, type ReactNode, useEffect, useRef } from "react";

import { useI18n } from "@/lib/i18n";
import { useKeysLabels, withKeys } from "@/lib/keymap";
import { cn } from "@/lib/utils";

export interface TabInfo {
  id: string;
  title: string;
  icon: ReactNode;
  /** More than the title, for the mouse. */
  hint?: string;
  /** The colour of its session. */
  color?: string;
}

interface Props {
  tabs: TabInfo[];
  active: string | null;
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
  /** Enter on a tab. */
  onEnter: (id: string) => void;
  /** The plus after the tabs. */
  onNew: () => void;
  /** Shown on the left of the bar: the button that opens the side panel
   *  again. */
  leading?: ReactNode;
}

/** Tabs of the main area. The arrow keys move between them, Delete closes
 *  one. */
export function TabBar({ tabs, active, onSelect, onClose, onEnter, onNew, leading }: Props) {
  const { t } = useI18n();
  const keys = useKeysLabels();
  const list = useRef<HTMLDivElement>(null);
  // The keyboard focus follows the active tab while it is on the tabs.
  useEffect(() => {
    const tab = list.current?.querySelector<HTMLElement>('[aria-selected="true"]');
    tab?.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (list.current?.contains(document.activeElement)) tab?.focus();
  }, [active]);

  const onKeyDown = (event: KeyboardEvent, index: number) => {
    if (event.ctrlKey || event.metaKey || event.altKey || event.target !== event.currentTarget) return;
    const last = tabs.length - 1;
    const target = { ArrowRight: index === last ? 0 : index + 1, ArrowLeft: index === 0 ? last : index - 1, Home: 0, End: last }[
      event.key
    ];
    if (target !== undefined) onSelect(tabs[target].id);
    else if (event.key === "Delete") onClose(tabs[index].id);
    else if (event.key === "Enter") onEnter(tabs[index].id);
    else return;
    event.preventDefault();
  };

  return (
    <div className="flex h-9 shrink-0 items-stretch border-b bg-sidebar">
      {leading}
      {/* The plus follows the last tab and stays in view when the tabs scroll. */}
      <div ref={list} className="flex min-w-0 items-stretch overflow-x-auto" role="tablist">
        {tabs.map((tab, index) => {
          const selected = tab.id === active;
          return (
            <div
              key={tab.id}
              id={`tab-${tab.id}`}
              role="tab"
              aria-selected={selected}
              aria-controls="tab-panel"
              tabIndex={selected ? 0 : -1}
              title={tab.hint ?? tab.title}
              onKeyDown={(event) => onKeyDown(event, index)}
              onMouseDown={(event) => {
                // A middle click closes the tab, like in browsers.
                if (event.button === 1) {
                  event.preventDefault();
                  onClose(tab.id);
                } else if (event.button === 0) {
                  onSelect(tab.id);
                }
              }}
              className={cn(
                "group relative flex max-w-56 min-w-28 cursor-default items-center gap-2 border-r pr-1.5 pl-3 outline-none",
                "focus-visible:inset-ring-2 focus-visible:inset-ring-ring/60",
                selected
                  ? "bg-background text-foreground"
                  : "text-muted-foreground hover:bg-accent/50 hover:text-foreground",
              )}
            >
              {tab.color && (
                <span
                  className={cn("pointer-events-none absolute inset-0", selected ? "opacity-20" : "opacity-10")}
                  style={{ backgroundColor: tab.color }}
                />
              )}
              {(selected || tab.color) && (
                <span
                  className={cn("absolute inset-x-0 top-0", tab.color ? "h-[3px]" : "h-0.5 bg-primary")}
                  style={{ backgroundColor: tab.color }}
                />
              )}
              {tab.icon}
              <span className="truncate">{tab.title}</span>
              <button
                type="button"
                tabIndex={-1}
                title={withKeys(t("shell.close_tab"), keys("tab.close"))}
                aria-label={t("shell.close_tab")}
                onMouseDown={(event) => event.stopPropagation()}
                onClick={() => onClose(tab.id)}
                className={cn(
                  "ml-auto grid size-5 shrink-0 place-items-center rounded-sm hover:bg-accent",
                  selected ? "opacity-70" : "opacity-0 group-hover:opacity-70",
                )}
              >
                <X className="size-3.5" />
              </button>
            </div>
          );
        })}
      </div>
      <button
        type="button"
        title={withKeys(t("shell.new_tab"), keys("tab.new"))}
        aria-label={t("shell.new_tab")}
        onClick={onNew}
        className="m-1 grid size-7 shrink-0 place-items-center rounded-sm text-muted-foreground hover:bg-accent hover:text-foreground"
      >
        <Plus className="size-4" />
      </button>
    </div>
  );
}
