import { X } from "lucide-react";
import { type FormEvent, type ReactNode, useId, useState } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Unencrypted } from "@/components/sessions/ConnectBody";
import { api, type Charset, type Color, type FormError, type Protocol, type Session, type SessionForm } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { testForm } from "@/stores/connect";
import { colorOf, COLORS, isSsh, PORTS, sessionsChanged, useSessions } from "@/stores/sessions";

const AUTHS = ["password", "key", "agent", "interactive"] as const;
const PROTOCOLS = Object.keys(PORTS) as Protocol[];
const CHARSETS: Charset[] = ["utf8", "windows-1250", "iso-8859-2"];
/** No jump host; an id is never this. */
const DIRECT = "-";
const close = () => useSessions.setState({ editing: null });

/** The form of a new or saved session. */
export function SessionDialog() {
  const { t } = useI18n();
  const editing = useSessions((s) => s.editing);
  return (
    <Dialog open={editing !== null} onOpenChange={(open) => !open && close()}>
      <DialogContent className="max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{t(editing?.id ? "session.edit_title" : "session.new_title")}</DialogTitle>
          <DialogDescription>{t("session.form_hint")}</DialogDescription>
        </DialogHeader>
        {editing && <Form initial={editing} />}
      </DialogContent>
    </Dialog>
  );
}

function Form({ initial }: { initial: Session }) {
  const { t } = useI18n();
  const id = useId();
  const sessions = useSessions((s) => s.sessions);
  const [session, setSession] = useState(initial);
  const [port, setPort] = useState(String(initial.port));
  const [password, setPassword] = useState("");
  const [error, setError] = useState<FormError | null>(null);
  const [busy, setBusy] = useState(false);
  const set = (change: Partial<Session>) => setSession((session) => ({ ...session, ...change }));

  // Once open it stays, whatever is typed into it.
  const [more, setMore] = useState(!!(initial.remoteFolder || initial.localFolder || initial.command));

  const { auth, protocol } = session;
  const isFtp = !isSsh(protocol);
  const hasSecret = auth === "password" || auth === "key";
  const saved = initial.savePassword && initial.auth === auth;
  const folders = [...new Set(sessions.map((s) => s.folder).filter(Boolean))].sort();
  const jumps = sessions.filter((s) => isSsh(s.protocol) && s.id !== session.id && s.jump !== (session.id || null));
  const form: SessionForm = { session, port, password: hasSecret ? password : "" };
  const problem = (key: string) => error?.kind === "invalid" && error.problems.includes(key);

  const run = async (work: () => Promise<FormError | null>) => {
    setBusy(true);
    setError(await work());
    setBusy(false);
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    void run(async () => {
      try {
        sessionsChanged(await api.saveSession(form));
        close();
        return null;
      } catch (error) {
        return error as FormError;
      }
    });
  };
  const setProtocol = (next: Protocol) => {
    // A port of one's own stays.
    if (port.trim() === String(PORTS[protocol])) setPort(String(PORTS[next]));
    if (!isSsh(next) && auth !== "password") {
      setPassword("");
      set({ protocol: next, auth: "password" });
    } else set({ protocol: next });
  };
  const pickFailed = (error: unknown) => setError({ kind: "failed", message: String(error) });
  const browse = () => {
    api.pickKeyFile().then((keyFile) => keyFile && set({ keyFile }), pickFailed);
  };
  const browseFolder = () => {
    api.pickFolder().then((localFolder) => localFolder && set({ localFolder }), pickFailed);
  };

  /** A field with its label and what is wrong with it. */
  const field = (
    name: string,
    label: string,
    problemKey: string | null,
    input: (id: string, wrong: boolean) => ReactNode,
  ) => {
    const wrong = problemKey !== null && problem(problemKey);
    return (
      <>
        <Label htmlFor={`${id}-${name}`} className="mt-2.5 self-start">
          {t(label)}
        </Label>
        <div className="min-w-0">
          {input(`${id}-${name}`, wrong)}
          {wrong && (
            <p role="alert" className="mt-1 text-xs text-destructive">
              {t(problemKey)}
            </p>
          )}
        </div>
      </>
    );
  };
  const choice = <T extends string>(
    id: string,
    value: T,
    values: readonly T[],
    text: string,
    onChange: (value: T) => void,
  ) => (
    <Select value={value} onValueChange={(value) => onChange(value as T)}>
      <SelectTrigger id={id} className="w-full">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {values.map((value) => (
          <SelectItem key={value} value={value}>
            {t(`${text}_${value}`)}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
  const plain = { spellCheck: false, autoComplete: "off", autoCapitalize: "off" };

  return (
    <form onSubmit={save} className="grid gap-4">
      <div className="grid grid-cols-[7rem_minmax(0,1fr)] gap-x-4 gap-y-3">
        {field("protocol", "session.protocol", null, (id) => (
          <>
            {choice(id, protocol, PROTOCOLS, "session.protocol", setProtocol)}
            {protocol === "ftp" && (
              <div className="mt-2">
                <Unencrypted />
              </div>
            )}
          </>
        ))}
        {field("host", "session.host", "session.problem_host", (id, wrong) => (
          <Input
            {...plain}
            id={id}
            autoFocus
            aria-invalid={wrong}
            value={session.host}
            onChange={(e) => set({ host: e.target.value })}
          />
        ))}
        {field("port", "session.port", "session.problem_port", (id, wrong) => (
          <Input
            {...plain}
            id={id}
            inputMode="numeric"
            className="w-24"
            aria-invalid={wrong}
            value={port}
            onChange={(e) => setPort(e.target.value)}
          />
        ))}
        {field("user", "session.user", "session.problem_user", (id, wrong) => (
          <Input
            {...plain}
            id={id}
            aria-invalid={wrong}
            placeholder={isFtp ? "anonymous" : undefined}
            value={session.user}
            onChange={(e) => set({ user: e.target.value })}
          />
        ))}
        {!isFtp &&
          field("auth", "session.auth", null, (id) =>
            choice(id, auth, AUTHS, "session.auth", (auth) => {
              // What was typed for one kind of login is not for another.
              setPassword("");
              set({ auth });
            }),
          )}
        {auth === "key" &&
          field("key", "session.key_file", "session.problem_key_file", (id, wrong) => (
            <div className="flex gap-2">
              <Input
                {...plain}
                id={id}
                aria-invalid={wrong}
                placeholder="~/.ssh/id_ed25519"
                value={session.keyFile}
                onChange={(e) => set({ keyFile: e.target.value })}
              />
              <Button type="button" variant="outline" onClick={browse}>
                {t("session.browse")}
              </Button>
            </div>
          ))}
        {hasSecret &&
          field("password", auth === "key" ? "session.passphrase" : "session.password", null, (id) => (
            <>
              <Input
                id={id}
                type="password"
                autoComplete="new-password"
                placeholder={t(saved && session.savePassword ? "session.saved_secret" : "session.ask_later")}
                value={password}
                onChange={(e) => {
                  setPassword(e.target.value);
                }}
              />
              <label className="mt-2 flex items-center gap-2 text-xs text-muted-foreground">
                <Checkbox checked={session.savePassword} onCheckedChange={(on) => set({ savePassword: on === true })} />
                {t("session.save_password")}
              </label>
            </>
          ))}
        {!isFtp &&
          jumps.length > 0 &&
          field("jump", "session.jump", null, (id) => (
            <Select value={session.jump || DIRECT} onValueChange={(jump) => set({ jump: jump === DIRECT ? "" : jump })}>
              <SelectTrigger id={id} className="w-full min-w-0">
                <SelectValue placeholder={t("session.jump_gone")} />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={DIRECT}>{t("session.jump_none")}</SelectItem>
                {jumps.map(({ id, name }) => (
                  <SelectItem key={id} value={id}>
                    {name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          ))}
        {isFtp &&
          field("charset", "session.charset", null, (id) =>
            choice(id, session.charset, CHARSETS, "session.charset", (charset) => set({ charset })),
          )}
        {field("name", "session.name", null, (id) => (
          <Input
            {...plain}
            id={id}
            placeholder={t("session.name_hint")}
            value={session.name}
            onChange={(e) => set({ name: e.target.value })}
          />
        ))}
        {field("folder", "session.folder", null, (id) => (
          <>
            <Input
              {...plain}
              id={id}
              list={`${id}-list`}
              placeholder={t("session.folder_hint")}
              value={session.folder}
              onChange={(e) => set({ folder: e.target.value })}
            />
            <datalist id={`${id}-list`}>
              {folders.map((folder) => (
                <option key={folder} value={folder} />
              ))}
            </datalist>
          </>
        ))}
        <span id={`${id}-color`} className="self-center text-sm leading-none font-medium">
          {t("session.color")}
        </span>
        <div role="radiogroup" aria-labelledby={`${id}-color`} className="flex flex-wrap items-center gap-2">
          {(["none", ...Object.keys(COLORS)] as Color[]).map((color) => (
            <label
              key={color}
              title={t(`session.color_${color}`)}
              className="grid size-6 place-items-center rounded-full border-2 border-transparent has-checked:border-foreground has-focus-visible:ring-2 has-focus-visible:ring-ring/60"
            >
              <input
                type="radio"
                name={`${id}-color`}
                className="sr-only"
                aria-label={t(`session.color_${color}`)}
                checked={session.color === color}
                onChange={() => set({ color })}
              />
              <span
                className="grid size-4 place-items-center rounded-full border text-muted-foreground"
                style={{ backgroundColor: colorOf(color) }}
              >
                {color === "none" && <X className="size-3" />}
              </span>
            </label>
          ))}
        </div>
      </div>
      <details open={more} onToggle={(e) => setMore(e.currentTarget.open)}>
        <summary className="w-fit cursor-default rounded-sm text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring/60">
          {t("session.more")}
        </summary>
        <div className="mt-3 grid grid-cols-[7rem_minmax(0,1fr)] gap-x-4 gap-y-3">
          {field("remote-folder", "session.remote_folder", null, (id) => (
            <Input
              {...plain}
              id={id}
              placeholder={t("session.remote_folder_hint")}
              value={session.remoteFolder}
              onChange={(e) => set({ remoteFolder: e.target.value })}
            />
          ))}
          {field("local-folder", "session.local_folder", null, (id) => (
            <div className="flex gap-2">
              <Input
                {...plain}
                id={id}
                placeholder={t("session.local_folder_hint")}
                value={session.localFolder}
                onChange={(e) => set({ localFolder: e.target.value })}
              />
              <Button type="button" variant="outline" onClick={browseFolder}>
                {t("session.browse")}
              </Button>
            </div>
          ))}
          {protocol === "ssh" &&
            field("command", "session.command", null, (id) => (
              <>
                <Input
                  {...plain}
                  id={id}
                  aria-describedby={`${id}-hint`}
                  placeholder="tmux attach || tmux"
                  className="font-mono"
                  value={session.command}
                  onChange={(e) => set({ command: e.target.value })}
                />
                <p id={`${id}-hint`} className="mt-1 text-xs text-muted-foreground">
                  {t("session.command_hint")}
                </p>
              </>
            ))}
        </div>
      </details>
      {error?.kind === "failed" && (
        <p role="alert" className="selectable text-sm wrap-anywhere text-destructive">
          {error.message}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          type="button"
          variant="outline"
          disabled={busy}
          className="mr-auto"
          onClick={() => void run(() => testForm(form))}
        >
          {t("session.test")}
        </Button>
        <Button type="button" variant="ghost" onClick={close}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={busy}>
          {t("common.save")}
        </Button>
      </div>
    </form>
  );
}
