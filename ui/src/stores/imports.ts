// The window that takes over the sessions of other programs.
import { create } from "zustand";

import { api, type Findings, type FoundSession, type ImportError, type ImportSource, type SourceView } from "@/lib/api";

import { useApp } from "./app";
import { useSessions } from "./sessions";

interface ImportsStore {
  shown: boolean;
  /** `null` until they are looked up. */
  sources: SourceView[] | null;
  /** The program the sessions below are from. */
  source: ImportSource | null;
  findings: Findings | null;
  /** The ids that are ticked. */
  picked: ReadonlySet<string>;
  /** Something is read or saved. */
  busy: boolean;
  /** What went wrong: from reading, or a translated message. */
  error: ImportError | string | null;
}

const EMPTY = { sources: null, source: null, findings: null, picked: new Set<string>(), busy: false, error: null };

export const useImports = create<ImportsStore>(() => ({ shown: false, ...EMPTY }));

/** Counts up with every window, so that a late answer to an old one is
 *  dropped. */
let current = 0;

export function showImport() {
  const mine = ++current;
  useImports.setState({ shown: true, ...EMPTY });
  api.importSources().then(
    (sources) => mine === current && useImports.setState({ sources }),
    (error) => mine === current && useImports.setState({ sources: [], error: String(error) }),
  );
}

export function closeImport() {
  current++;
  useImports.setState({ shown: false, ...EMPTY });
  void api.forgetFound();
}

/** Back to the list of programs. */
export function otherSource() {
  useImports.setState({ source: null, findings: null, picked: new Set(), error: null });
  void api.forgetFound();
}

export async function findSessions(source: ImportSource, pick: boolean) {
  const mine = current;
  useImports.setState({ busy: true, error: null });
  try {
    const findings = await api.findSessions(source, pick);
    if (mine !== current) return void api.forgetFound();
    if (!findings) return useImports.setState({ busy: false });
    const picked = new Set(findings.sessions.filter((s) => !s.known).map((s) => s.id));
    useImports.setState({ busy: false, source, findings, picked });
  } catch (error) {
    if (mine !== current) return;
    const known = typeof error === "object" && error !== null && "key" in error;
    useImports.setState({ busy: false, error: known ? (error as ImportError) : String(error) });
  }
}

/** The jump hosts the ticked sessions need, without those ticked. */
export function neededBy(sessions: FoundSession[], picked: ReadonlySet<string>): Set<string> {
  const byId = new Map(sessions.map((session) => [session.id, session]));
  const needed = new Set<string>();
  for (const id of picked) {
    let jump = byId.get(id)?.jump;
    while (jump && !needed.has(jump)) {
      needed.add(jump);
      jump = byId.get(jump)?.jump;
    }
  }
  for (const id of picked) needed.delete(id);
  return needed;
}

export async function takeSessions(user: string, passwords: boolean) {
  const mine = current;
  const { findings, picked } = useImports.getState();
  if (!findings) return;
  useImports.setState({ busy: true, error: null });
  try {
    const taken = await api.takeSessions(findings.number, [...picked], user, passwords);
    useSessions.setState({ sessions: taken.sessions });
    const args = { added: String(taken.added), passwords: String(taken.passwords), known: String(taken.known) };
    const key = taken.passwords > 0 ? "import.done_passwords" : taken.known > 0 ? "import.done_known" : "import.done";
    useApp.setState({ notice: taken.warning ? { text: taken.warning } : { key, args, info: true } });
    if (mine === current) closeImport();
  } catch (error) {
    if (mine === current) useImports.setState({ busy: false, error: String(error) });
  }
}
