// The settings in use. A change applies at once and is saved behind it.
import { create } from "zustand";

import { api, type Settings, type TerminalSettings, type TransferSettings } from "@/lib/api";
import { type I18n, makeI18n } from "@/lib/i18n";
import { keymapOf, useKeymap } from "@/lib/keymap";

import { useApp } from "./app";

/** Until the saved ones are there. */
const DEFAULT_TERMINAL: TerminalSettings = {
  font: "",
  fontSize: 14,
  scheme: "auto",
  scrollback: 10_000,
  serverClipboard: false,
};

const DEFAULT_TRANSFERS: TransferSettings = { connections: 2, uploadLimit: 0, downloadLimit: 0 };

interface SettingsStore {
  settings: Settings;
  i18n: I18n;
}

export const useSettings = create<SettingsStore>(() => ({
  settings: {
    language: null,
    theme: "system",
    checkUpdates: true,
    restoreTabs: true,
    shortcuts: {},
    terminal: DEFAULT_TERMINAL,
    transfers: DEFAULT_TRANSFERS,
    editor: "",
  },
  i18n: makeI18n("en", {}),
}));

/** Saves run one after another, so the last change is the one kept. */
let saving: Promise<void> = Promise.resolve();

export function changeSettings(change: Partial<Settings>) {
  const before = useSettings.getState().settings;
  const settings = { ...before, ...change };
  useSettings.setState({ settings });
  useKeymap.getState().set(keymapOf(settings.shortcuts));
  saving = saving
    .then(() => api.saveSettings(settings))
    .catch((error) => useApp.setState({ notice: { text: String(error) } }));
  if (settings.language !== before.language) {
    api.texts(settings.language).then(
      (reply) => {
        // Another language may have been chosen meanwhile.
        if (useSettings.getState().settings.language !== settings.language) return;
        useSettings.setState({ i18n: makeI18n(reply.language, reply.texts) });
      },
      (error) => useApp.setState({ notice: { text: String(error) } }),
    );
  }
}

/** Takes the editor a command resolved to. */
export function setEditor(work: Promise<string>) {
  work.then(
    (editor) => useSettings.setState(({ settings }) => ({ settings: { ...settings, editor } })),
    (error) => useApp.setState({ notice: { text: String(error) } }),
  );
}

/** Waits until every change is saved, before the window closes. */
export const settingsSaved = () => saving;
