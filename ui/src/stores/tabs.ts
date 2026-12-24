// Tabs of the main area.
import { create } from "zustand";

/** The start tab and the program log; each is open at most once. */
export type TabKind = "start" | "log";

export interface Tab {
  id: string;
  kind: TabKind;
}

interface TabsStore {
  tabs: Tab[];
  active: string | null;
  activate: (id: string) => void;
  /** Shows the tab of `kind`, opening it if it is not there. */
  open: (kind: TabKind) => void;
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
