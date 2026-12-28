// The saved sessions, and the dialogs that work on them.
import { create } from "zustand";

import { api, type Color, type Protocol, type SavedSessions, type Session } from "@/lib/api";

import { useApp } from "./app";
import { changeSettings } from "./settings";

/** The kinds of connections in the order the form offers them, with their
 *  usual ports. FTP without encryption is the last resort. */
export const PORTS: Record<Protocol, number> = { ssh: 22, sftp: 22, ftps: 21, "ftps-implicit": 990, ftp: 21 };

/** True for a connection over SSH, whatever it opens. */
export const isSsh = (protocol: Protocol) => protocol === "ssh" || protocol === "sftp";

/** The colours a session can have, as the window draws them. */
export const COLORS: Record<Exclude<Color, "none">, string> = {
  red: "var(--mark-red)",
  orange: "var(--mark-orange)",
  yellow: "var(--mark-yellow)",
  green: "var(--mark-green)",
  blue: "var(--mark-blue)",
  purple: "var(--mark-purple)",
};

/** The colour to draw, `undefined` for none. */
export const colorOf = (color: Color | undefined) => (color && color !== "none" ? COLORS[color] : undefined);

interface SessionsStore {
  sessions: Session[];
  /** The session in the form; one without an id is new. */
  editing: Session | null;
  deleting: Session | null;
}

export const useSessions = create<SessionsStore>(() => ({ sessions: [], editing: null, deleting: null }));

const fail = (error: unknown) => useApp.setState({ notice: { text: String(error) } });

/** Reads the saved sessions, then does `next` unless that failed. */
export function loadSessions(next?: () => void) {
  api.sessions().then((sessions) => {
    useSessions.setState({ sessions });
    next?.();
  }, fail);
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
      color: "none",
      protocol: "ssh",
      host: "",
      port: PORTS.ssh,
      user: "",
      auth: "password",
      keyFile: "",
      savePassword: false,
      jump: "",
      charset: "utf8",
      remoteFolder: "",
      localFolder: "",
      command: "",
      bookmarks: [],
      tunnels: [],
    },
  });
}

/** Opens the form with a copy, which is not saved yet. It has no password:
 *  that belongs to the session it was saved for. */
export function duplicateSession(session: Session, name: string) {
  useSessions.setState({ editing: { ...session, id: "", name, savePassword: false } });
}

/** The sessions that cannot connect without `session`: it is on their
 *  way. */
export const through = (sessions: Session[], { id }: Session) => sessions.filter((s) => s.jump === id);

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
    const args = { count: String(reply.added), commands: String(reply.commands) };
    const key = reply.commands > 0 ? "session.imported_no_commands" : "session.imported";
    useApp.setState({ notice: { key, args, info: true } });
  }, fail);
}
