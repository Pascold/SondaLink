import { ArrowRight, CircleAlert, Loader2, Pencil, Play, Plus, Square, Trash2, TriangleAlert } from "lucide-react";
import { type FormEvent, type ReactNode, useId, useState } from "react";

import { ConnectBody, Details } from "@/components/sessions/ConnectBody";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { ConnectError, FormError, Session, Tunnel, TunnelKind } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { type Connection, useConnect } from "@/stores/connect";
import { useFiles } from "@/stores/files";
import { isSsh, useSessions } from "@/stores/sessions";
import { activeTab } from "@/stores/tabs";
import { useTerminals } from "@/stores/terminals";
import {
  deleteTunnel,
  type EditedTunnel,
  keyOf,
  newTunnel,
  saveTunnel,
  startTunnel,
  stopTunnel,
  useTunnels,
} from "@/stores/tunnels";

const KINDS: TunnelKind[] = ["local", "remote", "socks"];
const OWN = /^(127\.\d+\.\d+\.\d+|localhost|::1|\[::1\])?$/i;
const SCROLLS = "max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto";

const address = (host: string, port: number) => (host.includes(":") ? `[${host}]:${port}` : `${host}:${port}`);

/** The window with the tunnels of all sessions, and the questions of their
 *  connections. */
export function TunnelsDialog() {
  const { t } = useI18n();
  const { shown, editing, started } = useTunnels();
  const all = useSessions((s) => s.sessions);
  const connections = useConnect((s) => s.connections);
  const sessions = all.filter((s) => isSsh(s.protocol));
  const listed = sessions.filter((s) => s.tunnels.length > 0);
  const close = () => useTunnels.setState({ shown: false, editing: null });

  // Only the user can go on: a question, or a key that changed.
  const waiting = Object.entries(started)
    .map(([key, request]) => ({ key, connection: connections[request] }))
    .find(({ connection }) => {
      const outcome = connection?.outcome;
      return connection?.question || (outcome && "error" in outcome && outcome.error.changedKey);
    });
  const [session, tunnel] = waiting?.key.split("/") ?? ["", ""];
  const again = () => {
    const known = sessions.find((s) => s.id === session);
    const wanted = known?.tunnels.find((t) => t.id === tunnel);
    if (known && wanted) startTunnel(known, wanted);
  };
  return (
    <>
      <Dialog open={shown} onOpenChange={(open) => !open && close()}>
        <DialogContent
          className={cn(SCROLLS, "sm:max-w-xl")}
          // Only the list goes away with a click beside it.
          onInteractOutside={(event) => editing && event.preventDefault()}
        >
          <DialogHeader>
            <DialogTitle>
              {t(!editing ? "tunnels.title" : editing.tunnel.id ? "tunnels.edit_title" : "tunnels.new_title")}
            </DialogTitle>
            <DialogDescription>{t(editing ? "tunnels.form_hint" : "tunnels.hint")}</DialogDescription>
          </DialogHeader>
          {editing ? (
            <TunnelForm key={editing.tunnel.id} initial={editing} sessions={sessions} />
          ) : (
            <>
              {listed.length === 0 && (
                <p className="rounded-md border border-dashed p-4 text-center text-sm text-muted-foreground">
                  {t(sessions.length === 0 ? "tunnels.no_sessions" : "tunnels.none")}
                </p>
              )}
              {listed.map((session) => (
                <section key={session.id} className="grid gap-1.5" aria-label={session.name}>
                  <h3 className="truncate text-xs font-medium text-muted-foreground">{session.name}</h3>
                  <ul className="divide-y rounded-md border">
                    {session.tunnels.map((tunnel) => (
                      <Line
                        key={tunnel.id}
                        session={session}
                        tunnel={tunnel}
                        connection={connections[started[keyOf(session.id, tunnel.id)]]}
                      />
                    ))}
                  </ul>
                </section>
              ))}
              <div className="flex flex-wrap justify-end gap-2">
                <Button
                  variant="outline"
                  disabled={sessions.length === 0}
                  className="mr-auto"
                  onClick={() =>
                    useTunnels.setState({
                      editing: newTunnel((sessions.find(isOnScreen) ?? listed[0] ?? sessions[0]).id),
                    })
                  }
                >
                  <Plus className="size-4" />
                  {t("tunnels.add")}
                </Button>
                <Button onClick={close}>{t("common.close")}</Button>
              </div>
            </>
          )}
        </DialogContent>
      </Dialog>
      <Dialog open={waiting !== undefined} onOpenChange={(open) => !open && stopTunnel(session, tunnel)}>
        <DialogContent
          className={cn(SCROLLS, "sm:max-w-md")}
          aria-describedby={undefined}
          onInteractOutside={(event) => event.preventDefault()}
        >
          <DialogTitle className="pr-6 leading-snug wrap-anywhere">{t("tunnels.login_title")}</DialogTitle>
          {waiting && (
            <ConnectBody connection={waiting.connection} onClose={() => stopTunnel(session, tunnel)} onRetry={again} />
          )}
        </DialogContent>
      </Dialog>
    </>
  );
}

/** Whether the tab on the screen is connected to this session. */
function isOnScreen({ id }: Session) {
  const tab = activeTab();
  const place =
    tab?.kind === "terminal"
      ? useTerminals.getState().panes[tab.focused]?.place
      : tab?.kind === "files"
        ? useFiles.getState().panels[tab.remote]?.remote?.place
        : undefined;
  return place?.kind === "saved" && place.id === id;
}

/** What a tunnel is doing. */
function stateOf(connection: Connection | undefined) {
  if (!connection) return { state: "stopped" as const, error: null };
  const { outcome, ended, tunnel } = connection;
  if (!outcome) return { state: "connecting" as const, error: null };
  if ("error" in outcome) return { state: "failed" as const, error: outcome.error };
  if (ended) return { state: "lost" as const, error: ended.kind === "lost" ? ended.error : null };
  return { state: "open" as const, error: tunnel?.trouble ?? null };
}

function Line({
  session,
  tunnel,
  connection,
}: {
  session: Session;
  tunnel: Tunnel;
  connection: Connection | undefined;
}) {
  const { t, tf } = useI18n();
  const [deleting, setDeleting] = useState(false);
  const { state, error } = stateOf(connection);
  const runs = state === "open" || state === "connecting";
  const from = address(tunnel.listen, tunnel.port);
  const name = tunnel.name || from;
  const count = connection?.tunnel?.open ?? 0;
  const icon = "size-4";
  return (
    <li className="grid gap-1.5 p-2.5">
      <div className="flex items-center gap-2">
        <div className="min-w-0 flex-1">
          {tunnel.name && <p className="truncate text-sm font-medium">{tunnel.name}</p>}
          <p className="selectable flex flex-wrap items-center gap-x-1.5 text-xs text-muted-foreground">
            <span>{t(`tunnels.kind_${tunnel.kind}_short`)}</span>
            <span className="font-mono wrap-anywhere text-foreground">{from}</span>
            {tunnel.kind !== "socks" && (
              <>
                <ArrowRight className="size-3 shrink-0" />
                <span className="font-mono wrap-anywhere text-foreground">{address(tunnel.host, tunnel.hostPort)}</span>
              </>
            )}
          </p>
        </div>
        <span
          role="status"
          className={cn(
            "flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground",
            state === "open" && "text-success",
            (state === "failed" || state === "lost") && "text-destructive",
          )}
        >
          {state === "connecting" && <Loader2 className="size-3.5 animate-spin" />}
          {state === "open" && count > 0 ? tf("tunnels.state_busy", { count }) : t(`tunnels.state_${state}`)}
        </span>
        <div className="flex shrink-0">
          <IconButton
            label={tf(runs ? "tunnels.stop" : "tunnels.start", { name })}
            onClick={() => (runs ? stopTunnel(session.id, tunnel.id) : startTunnel(session, tunnel))}
          >
            {runs ? <Square className={icon} /> : <Play className={icon} />}
          </IconButton>
          <IconButton
            label={tf("tunnels.edit", { name })}
            onClick={() => useTunnels.setState({ editing: { session: session.id, tunnel } })}
          >
            <Pencil className={icon} />
          </IconButton>
          <IconButton label={tf("tunnels.delete", { name })} onClick={() => setDeleting(true)}>
            <Trash2 className={icon} />
          </IconButton>
        </div>
      </div>
      {deleting && (
        <div role="alert" className="flex flex-wrap items-center justify-end gap-2 text-sm">
          <span className="mr-auto min-w-0 wrap-anywhere">{tf("tunnels.delete_title", { name })}</span>
          <Button size="sm" variant="outline" autoFocus onClick={() => setDeleting(false)}>
            {t("common.cancel")}
          </Button>
          <Button size="sm" variant="destructive" onClick={() => deleteTunnel(session.id, tunnel.id)}>
            {t("common.delete")}
          </Button>
        </div>
      )}
      {error && !error.cancelled && <Trouble error={error} />}
    </li>
  );
}

function Trouble({ error }: { error: ConnectError }) {
  const { tf } = useI18n();
  return (
    <div className="grid gap-1">
      <p role="alert" className="selectable flex gap-1.5 text-xs wrap-anywhere text-foreground">
        <CircleAlert className="size-3.5 shrink-0 text-destructive" />
        <span className="min-w-0">
          {error.jump && `${tf("connect.at_jump", { name: error.jump.name })} `}
          {tf(error.key, error.args)}
        </span>
      </p>
      {error.detail && <Details text={error.detail} />}
    </div>
  );
}

const IconButton = ({ label, onClick, children }: { label: string; onClick: () => void; children: ReactNode }) => (
  <Button
    type="button"
    variant="ghost"
    size="icon"
    className="size-7"
    title={label}
    aria-label={label}
    onClick={onClick}
  >
    {children}
  </Button>
);

function TunnelForm({ initial, sessions }: { initial: EditedTunnel; sessions: Session[] }) {
  const { t } = useI18n();
  const id = useId();
  const [session, setSession] = useState(initial.session);
  const [tunnel, setTunnel] = useState(initial.tunnel);
  const [port, setPort] = useState(initial.tunnel.port ? String(initial.tunnel.port) : "");
  const [hostPort, setHostPort] = useState(initial.tunnel.hostPort ? String(initial.tunnel.hostPort) : "");
  const [error, setError] = useState<FormError | null>(null);
  const [busy, setBusy] = useState(false);
  const set = (change: Partial<Tunnel>) => setTunnel((tunnel) => ({ ...tunnel, ...change }));
  const { kind } = tunnel;
  const problem = (key: string) => error?.kind === "invalid" && error.problems.includes(key);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(await saveTunnel(session, { tunnel, port, hostPort }));
    setBusy(false);
  };
  const plain = { spellCheck: false, autoComplete: "off", autoCapitalize: "off" };
  const row = (name: string, label: string, input: (id: string) => ReactNode) => (
    <>
      <Label htmlFor={`${id}-${name}`} className="mt-2.5 self-start">
        {t(label)}
      </Label>
      <div className="min-w-0">{input(`${id}-${name}`)}</div>
    </>
  );
  /** An address with its port, and what is wrong with them. */
  const place = (
    fieldId: string,
    host: { value: string; label: string; problem: string; placeholder?: string; set: (value: string) => void },
    port: { value: string; problem: string; focus?: boolean; set: (value: string) => void },
  ) => (
    <>
      <div className="flex items-center gap-2">
        <Input
          {...plain}
          id={fieldId}
          aria-label={t(host.label)}
          aria-invalid={problem(host.problem)}
          placeholder={host.placeholder}
          value={host.value}
          onChange={(e) => host.set(e.target.value)}
        />
        <Input
          {...plain}
          aria-label={`${t(host.label)}: ${t("session.port")}`}
          aria-invalid={problem(port.problem)}
          autoFocus={port.focus}
          inputMode="numeric"
          className="w-24 shrink-0"
          placeholder={t("session.port")}
          value={port.value}
          onChange={(e) => port.set(e.target.value)}
        />
      </div>
      {[host.problem, port.problem].filter(problem).map((key) => (
        <p key={key} role="alert" className="mt-1 text-xs text-destructive">
          {t(key)}
        </p>
      ))}
    </>
  );
  return (
    <form onSubmit={(event) => void save(event)} className="grid gap-4">
      <div className="grid grid-cols-[7rem_minmax(0,1fr)] gap-x-4 gap-y-3">
        {row("session", "tunnels.session", (id) => (
          <Select value={session} onValueChange={setSession} disabled={tunnel.id !== ""}>
            <SelectTrigger id={id} className="w-full min-w-0">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {sessions.map(({ id, name }) => (
                <SelectItem key={id} value={id}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ))}
        {row("kind", "tunnels.kind", (id) => (
          <>
            <Select value={kind} onValueChange={(kind) => set({ kind: kind as TunnelKind })}>
              <SelectTrigger id={id} className="w-full min-w-0">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {KINDS.map((kind) => (
                  <SelectItem key={kind} value={kind}>
                    {t(`tunnels.kind_${kind}`)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <p className="mt-1.5 text-xs text-muted-foreground">{t(`tunnels.kind_${kind}_hint`)}</p>
          </>
        ))}
        {row("listen", kind === "remote" ? "tunnels.listen_server" : "tunnels.listen_here", (id) => (
          <>
            {place(
              id,
              {
                value: tunnel.listen,
                label: kind === "remote" ? "tunnels.listen_server" : "tunnels.listen_here",
                problem: "tunnels.problem_listen",
                placeholder: "127.0.0.1",
                set: (listen) => set({ listen }),
              },
              { value: port, problem: "session.problem_port", focus: true, set: setPort },
            )}
            {!OWN.test(tunnel.listen.trim()) && (
              <p role="status" className="mt-1.5 flex gap-1.5 text-xs">
                <TriangleAlert className="size-3.5 shrink-0 text-destructive" />
                <span className="min-w-0">{t(kind === "remote" ? "tunnels.wide_server" : "tunnels.wide_here")}</span>
              </p>
            )}
          </>
        ))}
        {kind !== "socks" &&
          row("target", "tunnels.target", (id) =>
            place(
              id,
              {
                value: tunnel.host,
                label: "tunnels.target",
                problem: "session.problem_host",
                placeholder: "localhost",
                set: (host) => set({ host }),
              },
              { value: hostPort, problem: "tunnels.problem_host_port", set: setHostPort },
            ),
          )}
        {row("name", "session.name", (id) => (
          <Input
            {...plain}
            id={id}
            placeholder={t("tunnels.name_hint")}
            value={tunnel.name}
            onChange={(e) => set({ name: e.target.value })}
          />
        ))}
      </div>
      {error?.kind === "failed" && (
        <p role="alert" className="selectable text-sm wrap-anywhere text-destructive">
          {error.message}
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <Button type="button" variant="ghost" onClick={() => useTunnels.setState({ editing: null })}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={busy}>
          {t("common.save")}
        </Button>
      </div>
    </form>
  );
}
