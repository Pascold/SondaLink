// The tunnels saved in sessions, and the ones that are open. An open one
// is a connection of its own (see `connect.ts`).
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";

import { api, type FormError, type Session, type Tunnel, type TunnelForm } from "@/lib/api";

import { useApp } from "./app";
import { connectionOf, dropConnection, isConnected, newConnection, useConnect } from "./connect";
import { useSessions } from "./sessions";

/** A tunnel in its form; one without an id is new. */
export interface EditedTunnel {
  /** The id of its session. */
  session: string;
  tunnel: Tunnel;
}

interface TunnelsStore {
  shown: boolean;
  editing: EditedTunnel | null;
  /** The requests of the tunnels that were started, by `keyOf`. */
  started: Record<string, number>;
}

export const useTunnels = create<TunnelsStore>(() => ({ shown: false, editing: null, started: {} }));

export const keyOf = (session: string, tunnel: string) => `${session}/${tunnel}`;

const fail = (error: unknown) => useApp.setState({ notice: { text: String(error) } });

export const newTunnel = (session: string): EditedTunnel => ({
  session,
  tunnel: { id: "", name: "", kind: "local", listen: "127.0.0.1", port: 0, host: "", hostPort: 0 },
});

/** Opens the window with all tunnels, or the form of the first one of
 *  `session`. */
export function showTunnels(session?: Session) {
  const editing = session && session.tunnels.length === 0 ? newTunnel(session.id) : null;
  useTunnels.setState({ shown: true, editing });
}

export function startTunnel(session: Session, { id }: Tunnel) {
  stopTunnel(session.id, id);
  const request = newConnection(session);
  useTunnels.setState(({ started }) => ({ started: { ...started, [keyOf(session.id, id)]: request } }));
  api.openTunnel(request, session.id, id).catch((error) => {
    stopTunnel(session.id, id);
    fail(error);
  });
}

export function stopTunnel(session: string, id: string) {
  const { [keyOf(session, id)]: request, ...started } = useTunnels.getState().started;
  if (request === undefined) return;
  dropConnection(request);
  useTunnels.setState({ started });
}

/** Saves the form; an open tunnel starts again the new way. Resolves to
 *  what is wrong, or `null`. */
export async function saveTunnel(session: string, form: TunnelForm): Promise<FormError | null> {
  try {
    const sessions = await api.saveTunnel(session, form);
    useSessions.setState({ sessions });
  } catch (error) {
    return typeof error === "object" ? (error as FormError) : { kind: "failed", message: String(error) };
  }
  const { id } = form.tunnel;
  const request = useTunnels.getState().started[keyOf(session, id)];
  if (request !== undefined) {
    const saved = useSessions.getState().sessions.find((s) => s.id === session);
    const tunnel = saved?.tunnels.find((t) => t.id === id);
    if (saved && tunnel && !connectionOf(request)?.ended) startTunnel(saved, tunnel);
  }
  useTunnels.setState({ editing: null });
  return null;
}

export function deleteTunnel(session: string, id: string) {
  stopTunnel(session, id);
  api.deleteTunnel(session, id).then((sessions) => useSessions.setState({ sessions }), fail);
}

/** How many are open. */
export function useOpenTunnels(): number {
  const requests = useTunnels(useShallow((s) => Object.values(s.started)));
  // Again whenever a connection changes.
  return useConnect(() => requests.filter(isConnected).length);
}
