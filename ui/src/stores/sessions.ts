// The saved sessions, and the dialogs that work on them.
import { create } from "zustand";

import { api, type SavedSessions, type Session } from "@/lib/api";

import { useApp } from "./app";
import { changeSettings } from "./settings";

export const SSH_PORT = 22;

interface SessionsStore {
  sessions: Session[];
  /** The session in the form; one without an id is new. */
  editing: Session | null;
  deleting: Session | null;
}

export const useSessions = create<SessionsStore>(() => ({ sessions: [], editing: null, deleting: null }));

const fail = (error: unknown) => useApp.setState({ notice: { text: String(error) } });

export function loadSessions() {
  api.sessions().then((sessions) => useSessions.setState({ sessions }), fail);
}

/** Takes the list after a change, and tells what went wrong beside it. */
export function sessionsChanged({ sessions, warning }: SavedSessions) {
  useSessions.setState({ sessions });
  if (warning) useApp.setState({ notice: { text: warning } });
}

export function newSession(folder = "") {
  useSessions.setState({
    editing: {
      id: "",
      name: "",
      folder,
      host: "",
      port: SSH_PORT,
      user: "",
      auth: "password",
      keyFile: "",
      savePassword: false,
      bookmarks: [],
    },
  });
}

/** Opens the form with a copy, which is not saved yet. It has no password:
 *  that belongs to the session it was saved for. */
export function duplicateSession(session: Session, name: string) {
  useSessions.setState({ editing: { ...session, id: "", name, savePassword: false } });
}

export function deleteSession(session: Session) {
  api.deleteSession(session.id).then(sessionsChanged, fail);
}

export function exportConfig() {
  api
    .exportConfig()
    .then((path) => path && useApp.setState({ notice: { key: "session.exported", args: { path }, info: true } }), fail);
}

export function importConfig() {
  api.importConfig().then((reply) => {
    if (!reply) return;
    useSessions.setState({ sessions: reply.sessions });
    changeSettings(reply.settings);
    const args = { count: String(reply.added) };
    useApp.setState({ notice: { key: "session.imported", args, info: true } });
  }, fail);
}
