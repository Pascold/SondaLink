// The connection test that is shown, one at a time. It runs on the Rust
// side; its steps, questions and end come as events.
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";

import {
  type Answer,
  api,
  type ConnectError,
  type FormError,
  type Question,
  type ServerInfo,
  type Session,
  type SessionForm,
  type WorkerEvent,
} from "@/lib/api";

import { useApp } from "./app";
import { loadSessions } from "./sessions";

export type Outcome = { ok: ServerInfo } | { error: ConnectError };

export interface Connecting {
  request: number;
  name: string;
  host: string;
  port: number;
  step: "connecting" | "loggingIn";
  question: { id: number; question: Question } | null;
  outcome: Outcome | null;
  /** Runs the same test again. */
  start: (request: number) => Promise<void>;
}

export const useConnect = create<{ current: Connecting | null }>(() => ({ current: null }));

let lastRequest = 0;

function update(request: number, change: Partial<Connecting>) {
  const { current } = useConnect.getState();
  // What an older test says does not matter any more.
  if (current?.request === request) useConnect.setState({ current: { ...current, ...change } });
}

function onEvent(event: WorkerEvent) {
  switch (event.event) {
    case "step":
      return update(event.request, { step: event.step });
    case "asked":
      return update(event.request, { question: { id: event.id, question: event.question } });
    case "tested": {
      if (event.remembered) loadSessions();
      const { result } = event;
      if ("Err" in result && result.Err.cancelled) return closeConnect();
      return update(event.request, {
        question: null,
        outcome: "Ok" in result ? { ok: result.Ok } : { error: result.Err },
      });
    }
  }
}

/** Listens to the worker as long as the window is there. */
export function listenToWorker(): () => void {
  const listening = listen<WorkerEvent>("worker", ({ payload }) => onEvent(payload));
  return () => void listening.then((stop) => stop());
}

async function begin(what: Pick<Connecting, "name" | "host" | "port" | "start">) {
  const request = ++lastRequest;
  useConnect.setState({
    current: { ...what, request, step: "connecting", question: null, outcome: null },
  });
  try {
    await what.start(request);
  } catch (error) {
    if (useConnect.getState().current?.request === request) useConnect.setState({ current: null });
    throw error;
  }
}

/** Tests a saved session. */
export function testSession({ id, name, host, port }: Session) {
  const start = async (request: number) => {
    if (!(await api.testSession(request, id))) throw new Error(id);
  };
  begin({ name, host, port, start }).catch(() => loadSessions());
}

/** Tests a form; resolves to what is wrong with it, or `null`. */
export async function testForm(form: SessionForm): Promise<FormError | null> {
  const { name, host } = form.session;
  try {
    await begin({
      name: name.trim() || host.trim(),
      host: host.trim(),
      port: Number(form.port),
      start: (request) => api.testForm(request, form),
    });
    return null;
  } catch (error) {
    return error as FormError;
  }
}

export function retry() {
  const { current } = useConnect.getState();
  if (current) begin(current).catch((error) => useApp.setState({ notice: { text: String(error) } }));
}

export function answer(answer: Answer | null) {
  const { current } = useConnect.getState();
  if (!current?.question) return;
  api.answer(current.question.id, answer).catch(() => {});
  update(current.request, { question: null });
}

/** Closes the window of the test and ends it if it still runs. */
export function closeConnect() {
  const { current } = useConnect.getState();
  if (current && !current.outcome) api.cancel(current.request).catch(() => {});
  useConnect.setState({ current: null });
}

/** Forgets the trusted key of the server and connects again, which asks
 *  about the new one. */
export function forgetKeyAndRetry() {
  const { current } = useConnect.getState();
  if (!current) return;
  api
    .forgetHostKey(current.host, current.port)
    .then(retry, (error) => useApp.setState({ notice: { text: String(error) } }));
}
