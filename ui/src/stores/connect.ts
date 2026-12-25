// Connections: tests, terminals and files. They run on the Rust side; their
// steps, questions and end come as events.
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";

import {
  type Answer,
  api,
  type ConnectError,
  type Ended,
  type FormError,
  type JumpHost,
  type Question,
  type ServerInfo,
  type Session,
  type SessionForm,
  type WorkerEvent,
} from "@/lib/api";

import { useApp } from "./app";
import { loadSessions } from "./sessions";

export type Outcome = { ok: ServerInfo } | { error: ConnectError };

export interface Connection {
  request: number;
  name: string;
  host: string;
  port: number;
  step: "connecting" | "loggingIn";
  /** `jump` is the server on the way that it is about. */
  question: { id: number; question: Question; jump: JumpHost | null } | null;
  /** Whether it worked, once that is known. */
  outcome: Outcome | null;
  /** How it ended after it was open. */
  ended: Ended | null;
  /** What goes on in a tunnel. */
  tunnel?: { open: number; trouble: ConnectError | null };
}

interface ConnectStore {
  connections: Record<number, Connection>;
  /** The test whose window is open. */
  testing: number | null;
  /** Connections that transfers make for themselves. */
  background: Connection[];
}

/** Transfers number their connections from here on. */
const FIRST_BACKGROUND = 2 ** 50;

export const useConnect = create<ConnectStore>(() => ({ connections: {}, testing: null, background: [] }));

export const connectionOf = (request: number): Connection | undefined => useConnect.getState().connections[request];

/** It is open. */
export function isConnected(request: number): boolean {
  const connection = connectionOf(request);
  return !!connection?.outcome && "ok" in connection.outcome && !connection.ended;
}

let lastRequest = 0;

/** Lists a connection that is about to start. */
export function newConnection(server: Pick<Connection, "name" | "host" | "port">): number {
  const request = ++lastRequest;
  const connection: Connection = {
    name: server.name,
    host: server.host,
    port: server.port,
    request,
    step: "connecting",
    question: null,
    outcome: null,
    ended: null,
  };
  useConnect.setState(({ connections }) => ({ connections: { ...connections, [request]: connection } }));
  return request;
}

export function updateConnection(request: number, change: Partial<Connection>) {
  useConnect.setState(({ connections }) => {
    const connection = connections[request];
    // What a connection says that was given up does not matter any more.
    return connection ? { connections: { ...connections, [request]: { ...connection, ...change } } } : {};
  });
}

/** Ends a connection, whatever it is doing, and forgets it. */
export function dropConnection(request: number) {
  api.cancel(request).catch(() => {});
  useConnect.setState(({ connections }) => {
    const { [request]: _, ...rest } = connections;
    return { connections: rest };
  });
}

/** Only the questions of these matter; the queue tells the rest. */
function onBackground(event: Exclude<WorkerEvent, { event: "transfers" | "edits" | "passwordSaved" }>) {
  if (event.event === "step") return;
  const { request } = event;
  const connection: Connection = {
    request,
    name: "",
    host: "",
    port: 0,
    step: "loggingIn",
    question: event.event === "asked" ? event : null,
    outcome: null,
    ended: null,
  };
  useConnect.setState(({ background }) => {
    const others = background.filter((other) => other.request !== request);
    return { background: connection.question ? [...others, connection] : others };
  });
}

function onEvent(event: WorkerEvent) {
  if (event.event === "transfers" || event.event === "edits") return;
  if (event.event === "passwordSaved") return loadSessions();
  if (event.request >= FIRST_BACKGROUND) return onBackground(event);
  const { request } = event;
  switch (event.event) {
    case "step":
      return updateConnection(request, { step: event.step });
    case "asked":
      return updateConnection(request, { question: event });
    case "connected": {
      const { result } = event;
      const outcome = "Ok" in result ? { ok: result.Ok } : { error: result.Err };
      return updateConnection(request, { question: null, outcome });
    }
    case "tunnel":
      return updateConnection(request, { tunnel: { open: event.open, trouble: event.trouble } });
    case "closed":
      return updateConnection(request, { ended: event.ended });
  }
}

/** Listens to the worker as long as the window is there. */
export function listenToWorker(): () => void {
  const listening = listen<WorkerEvent>("worker", ({ payload }) => onEvent(payload));
  return () => void listening.then((stop) => stop());
}

export function answer(connection: Connection, answer: Answer) {
  if (!connection.question) return;
  api.answer(connection.question.id, answer).catch(() => {});
  if (connection.request >= FIRST_BACKGROUND) forgetBackground(connection);
  else updateConnection(connection.request, { question: null });
}

const forgetBackground = ({ request }: Connection) =>
  useConnect.setState(({ background }) => ({ background: background.filter((other) => other.request !== request) }));

/** Gives up on a login of transfers; the queue shows that it waits. */
export function refuse(connection: Connection) {
  if (connection.question) api.answer(connection.question.id, null).catch(() => {});
  forgetBackground(connection);
}

/** Runs the last test again. */
let again: () => Promise<void> = async () => {};

async function test(server: Pick<Connection, "name" | "host" | "port">, start: (request: number) => Promise<void>) {
  again = () => test(server, start);
  closeTest();
  const request = newConnection(server);
  useConnect.setState({ testing: request });
  try {
    await start(request);
  } catch (error) {
    closeTest();
    throw error;
  }
}

/** Tests a saved session. */
export function testSession(session: Session) {
  test(session, async (request) => {
    if (!(await api.testSession(request, session.id))) throw new Error(session.id);
  }).catch(() => loadSessions());
}

/** Tests a form; resolves to what is wrong with it, or `null`. */
export async function testForm(form: SessionForm): Promise<FormError | null> {
  const { name, host } = form.session;
  const server = { name: name.trim() || host.trim(), host: host.trim(), port: Number(form.port) };
  try {
    await test(server, (request) => api.testForm(request, form));
    return null;
  } catch (error) {
    return error as FormError;
  }
}

export function retryTest() {
  again().catch((error) => useApp.setState({ notice: { text: String(error) } }));
}

/** Closes the window of the test and ends it if it still runs. */
export function closeTest() {
  const { testing } = useConnect.getState();
  if (testing === null) return;
  dropConnection(testing);
  useConnect.setState({ testing: null });
}

/** Forgets the trusted key of a server, so that `then` asks about the new
 *  one. */
export function forgetKey({ host, port }: Pick<Connection, "host" | "port">, then: () => void) {
  api.forgetHostKey(host, port).then(then, (error) => useApp.setState({ notice: { text: String(error) } }));
}
