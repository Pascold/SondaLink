// Tabs of the main area.
import { create } from "zustand";

/** The start tab and the program log; each is open at most once. */
export type PageKind = "start" | "log";

export type Tab =
  | { id: string; kind: PageKind }
  | {
      id: string;
      kind: "terminal";
      title: string;
      /** The id of its saved session, `null` for a server that is not
       *  saved. */
      session: string | null;
      /** One terminal, or two beside each other. */
      panes: string[];
      direction?: "horizontal" | "vertical";
      /** The pane that has the keyboard, or had it last. */
      focused: string;
      /** The file panel beside the terminals is shown. */
      showFiles: boolean;
      /** That panel, once it was opened. */
      files?: string;
    }
  /** Files of this computer and of a server, side by side. */
  | { id: string; kind: "files"; title: string; session: string | null; local: string; remote: string };

type TerminalTab = Extract<Tab, { kind: "terminal" }>;

interface TabsStore {
  tabs: Tab[];
  active: string | null;
  activate: (id: string) => void;
  /** Shows the page `kind`, opening it if it is not there. */
  open: (kind: PageKind) => void;
  /** Opens a new tab and shows it. */
  add: (tab: Tab) => void;
  change: (id: string, change: Partial<Omit<TerminalTab, "id" | "kind">>) => void;
  focusPane: (pane: string) => void;
  close: (id: string) => void;
  /** The next (1) or previous (-1) tab, round. */
  step: (by: 1 | -1) => void;
}

export const useTabs = create<TabsStore>((set) => ({
  tabs: [{ id: "start", kind: "start" }],
  active: "start",

  activate: (active) => set({ active }),

  open: (kind) =>
    set(({ tabs }) => ({
      tabs: tabs.some((tab) => tab.id === kind) ? tabs : [...tabs, { id: kind, kind }],
      active: kind,
    })),

  add: (tab) => set(({ tabs }) => ({ tabs: [...tabs, tab], active: tab.id })),

  change: (id, change) =>
    set(({ tabs }) => ({
      tabs: tabs.map((tab) => (tab.id === id && tab.kind === "terminal" ? { ...tab, ...change } : tab)),
    })),

  focusPane: (pane) =>
    set(({ tabs }) => {
      const tab = tabs.find((tab) => tab.kind === "terminal" && tab.panes.includes(pane));
      if (tab?.kind !== "terminal" || tab.focused === pane) return {};
      return { tabs: tabs.map((other) => (other === tab ? { ...tab, focused: pane } : other)) };
    }),

  close: (id) =>
    set(({ tabs, active }) => {
      const index = tabs.findIndex((tab) => tab.id === id);
      if (index < 0) return {};
      const rest = tabs.filter((tab) => tab.id !== id);
      // The tab that takes the place of the closed one, or the last.
      const next = rest[Math.min(index, rest.length - 1)]?.id ?? null;
      return { tabs: rest, active: active === id ? next : active };
    }),

  step: (by) =>
    set(({ tabs, active }) => {
      if (tabs.length === 0) return {};
      const at = tabs.findIndex((tab) => tab.id === active);
      return { active: tabs[(at + by + tabs.length) % tabs.length].id };
    }),
}));

/** The tab on the screen. */
export function activeTab(): Tab | undefined {
  const { tabs, active } = useTabs.getState();
  return tabs.find((tab) => tab.id === active);
}
