import { ArrowLeft, CircleAlert, FolderOpen, KeyRound, Loader2, TriangleAlert } from "lucide-react";
import { type FormEvent, useId, useState } from "react";

import { Details } from "@/components/sessions/ConnectBody";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import type { Findings, FoundSession, ImportError, ImportSource } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { closeImport, findSessions, neededBy, otherSource, takeSessions, useImports } from "@/stores/imports";
import { PORTS } from "@/stores/sessions";

/** Names of programs are the same in every language. */
const NAMES: Record<ImportSource, string> = {
  filezilla: "FileZilla",
  putty: "PuTTY",
  openssh: "OpenSSH",
  mobaxterm: "MobaXterm",
};

/** Takes over the sessions of other programs: first which one, then which
 *  of its sessions. */
export function ImportDialog() {
  const { t, tf } = useI18n();
  const { shown, source, findings } = useImports();
  return (
    <Dialog open={shown} onOpenChange={(open) => !open && closeImport()}>
      <DialogContent
        className="flex max-h-[calc(100%-2rem)] flex-col sm:max-w-2xl"
        // A click beside it does not throw the choice away.
        onInteractOutside={(event) => findings && event.preventDefault()}
      >
        <DialogHeader>
          <DialogTitle>{source ? tf("import.title_from", { program: NAMES[source] }) : t("import.title")}</DialogTitle>
          <DialogDescription className="wrap-anywhere">
            {findings ? tf("import.found_in", { place: findings.place }) : t("import.hint")}
          </DialogDescription>
        </DialogHeader>
        {findings ? <Choice key={findings.number} findings={findings} /> : <Sources />}
      </DialogContent>
    </Dialog>
  );
}

function Problem({ error }: { error: ImportError | string }) {
  const { t } = useI18n();
  return (
    <div role="alert" className="grid gap-1 text-sm">
      <p className="flex gap-2 text-destructive">
        <CircleAlert className="mt-0.5 size-4 shrink-0" />
        <span className="selectable min-w-0 wrap-anywhere">{typeof error === "string" ? error : t(error.key)}</span>
      </p>
      {typeof error !== "string" && error.details && <Details text={error.details} />}
    </div>
  );
}

function Sources() {
  const { t, tf } = useI18n();
  const { sources, busy, error } = useImports();
  if (!sources) {
    return <Loader2 className="mx-auto size-5 animate-spin text-muted-foreground" aria-label={t("import.looking")} />;
  }
  return (
    <div className="-mx-1 grid min-h-0 gap-4 overflow-auto px-1">
      <ul className="divide-y rounded-md border">
        {sources.map(({ source, place, hasFiles }, index) => (
          <li key={source} className="flex flex-wrap items-center gap-2 p-2.5">
            <div className="min-w-0 flex-1 basis-56">
              <p className="text-sm font-medium">{NAMES[source]}</p>
              <p className="selectable text-xs wrap-anywhere text-muted-foreground">{place ?? t("import.not_here")}</p>
            </div>
            {hasFiles && (
              <Button
                size="sm"
                variant="ghost"
                disabled={busy}
                aria-label={tf("import.pick_for", { program: NAMES[source] })}
                onClick={() => void findSessions(source, true)}
              >
                <FolderOpen className="size-4" />
                {t("import.pick")}
              </Button>
            )}
            {place !== null && (
              <Button
                size="sm"
                variant="outline"
                autoFocus={index === sources.findIndex((s) => s.place !== null)}
                disabled={busy}
                aria-label={tf("import.show_for", { program: NAMES[source] })}
                onClick={() => void findSessions(source, false)}
              >
                {t("import.show")}
              </Button>
            )}
          </li>
        ))}
      </ul>
      {error && <Problem error={error} />}
      <div className="flex justify-end">
        <Button variant="ghost" onClick={closeImport}>
          {t("common.cancel")}
        </Button>
      </div>
    </div>
  );
}

function Choice({ findings: { sessions, skipped } }: { findings: Findings }) {
  const { t, tf } = useI18n();
  const id = useId();
  const { picked, busy, error } = useImports();
  const [user, setUser] = useState("");
  const [passwords, setPasswords] = useState(false);

  const needed = neededBy(sessions, picked);
  const taken = sessions.filter((s) => picked.has(s.id) || needed.has(s.id));
  const withPassword = taken.filter((s) => s.hasPassword).length;
  const withoutUser = taken.filter((s) => !s.user).length;
  const names = new Map(sessions.map((s) => [s.id, s.name]));
  const folders = [...new Set(sessions.map((s) => s.folder))];
  const all = sessions.length > 0 && sessions.every((s) => picked.has(s.id));

  const setPicked = (picked: ReadonlySet<string>) => useImports.setState({ picked });
  const toggle = (session: FoundSession, on: boolean) => {
    const next = new Set(picked);
    if (on) next.add(session.id);
    else next.delete(session.id);
    setPicked(next);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void takeSessions(user, passwords && withPassword > 0);
  };

  return (
    <form onSubmit={submit} className="-mx-1 flex min-h-0 flex-col gap-3 overflow-auto px-1 pb-1">
      {sessions.length === 0 ? (
        <p className="rounded-md border border-dashed p-4 text-center text-sm text-muted-foreground">
          {t("import.nothing")}
        </p>
      ) : (
        <>
          <label className="flex items-center gap-2 px-2.5 text-sm">
            <Checkbox
              autoFocus
              checked={all || (picked.size > 0 && "indeterminate")}
              onCheckedChange={(on) => setPicked(new Set(on === true ? sessions.map((s) => s.id) : []))}
            />
            {t("import.all")}
            <span className="ml-auto text-xs text-muted-foreground">
              {tf("import.chosen", { count: taken.length, total: sessions.length })}
            </span>
          </label>
          <div className="min-h-24 flex-1 overflow-auto rounded-md border" role="group" aria-label={t("import.list")}>
            {folders.map((folder) => (
              <section key={folder}>
                {folder && (
                  <h3 className="border-b bg-muted/50 px-2.5 py-1 text-xs font-medium wrap-anywhere text-muted-foreground">
                    {folder}
                  </h3>
                )}
                {sessions
                  .filter((session) => session.folder === folder)
                  .map((session) => (
                    <Line
                      key={session.id}
                      session={session}
                      through={names.get(session.jump)}
                      picked={picked.has(session.id)}
                      needed={needed.has(session.id)}
                      onToggle={(on) => toggle(session, on)}
                    />
                  ))}
              </section>
            ))}
          </div>
        </>
      )}
      {skipped.length > 0 && (
        <details className="shrink-0 text-xs">
          <summary className="cursor-pointer text-muted-foreground">
            {tf("import.skipped", { count: skipped.length })}
          </summary>
          <ul className="selectable mt-1.5 max-h-24 overflow-auto pl-4">
            {skipped.map(({ name, reason }) => (
              <li key={`${name}/${reason}`} className="wrap-anywhere">
                {name || "–"}: <span className="text-muted-foreground">{t(`import.reason_${reason}`)}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
      {(withoutUser > 0 || withPassword > 0) && (
        <div className="flex shrink-0 flex-wrap gap-x-6 gap-y-3">
          {withoutUser > 0 && (
            <div className="grid flex-1 basis-60 content-start gap-1.5">
              <Label htmlFor={`${id}-user`}>{tf("import.user", { count: withoutUser })}</Label>
              <Input
                id={`${id}-user`}
                className="max-w-64"
                value={user}
                onChange={(e) => setUser(e.target.value)}
                spellCheck={false}
                autoComplete="off"
                autoCapitalize="off"
              />
            </div>
          )}
          {withPassword > 0 && (
            <label className="flex flex-1 basis-60 items-start gap-2 text-sm">
              <Checkbox className="mt-0.5" checked={passwords} onCheckedChange={(on) => setPasswords(on === true)} />
              <span>
                {tf("import.passwords", { count: withPassword })}
                <span className="block text-xs text-muted-foreground">{t("import.passwords_hint")}</span>
              </span>
            </label>
          )}
        </div>
      )}
      {error && <Problem error={error} />}
      <div className="flex shrink-0 flex-wrap gap-2">
        <Button type="button" variant="outline" className="mr-auto" disabled={busy} onClick={otherSource}>
          <ArrowLeft className="size-4" />
          {t("import.back")}
        </Button>
        <Button type="button" variant="ghost" onClick={closeImport}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={busy || taken.length === 0 || (withoutUser > 0 && !user.trim())}>
          {busy && <Loader2 className="size-4 animate-spin" />}
          {tf("import.take", { count: taken.length })}
        </Button>
      </div>
    </form>
  );
}

function Line(props: {
  session: FoundSession;
  /** The name of its jump host. */
  through: string | undefined;
  picked: boolean;
  /** It comes along as the jump host of another one. */
  needed: boolean;
  onToggle: (on: boolean) => void;
}) {
  const { session, through, picked, needed, onToggle } = props;
  const { t, tf } = useI18n();
  const { protocol, user, host, port, auth, tunnels } = session;
  const place = host.includes(":") ? `[${host}]` : host;
  const about = [
    protocol !== "ssh" && t(`import.kind_${protocol}`),
    auth !== "password" && t(`session.auth_${auth}`),
    through && tf("import.through", { name: through }),
    tunnels > 0 && tf("import.tunnels", { count: tunnels }),
    needed && t("import.needed"),
    session.known && t("import.known"),
  ].filter(Boolean);
  return (
    <label className="flex items-start gap-2 border-b px-2.5 py-1.5 last:border-b-0 hover:bg-accent/50">
      <Checkbox
        className="mt-0.5"
        checked={picked || needed}
        disabled={needed}
        onCheckedChange={(on) => onToggle(on === true)}
      />
      <span className="min-w-0 flex-1 text-sm">
        <span className="flex items-center gap-1.5">
          <span className="truncate" title={session.name}>
            {session.name}
          </span>
          {session.hasPassword && (
            <span title={t("import.has_password")}>
              <KeyRound className="size-3.5 text-muted-foreground" aria-label={t("import.has_password")} />
            </span>
          )}
        </span>
        <span className="block text-xs wrap-anywhere text-muted-foreground">
          {[`${user ? `${user}@` : ""}${place}${port === PORTS[protocol] ? "" : `:${port}`}`, ...about].join(" · ")}
        </span>
        {session.notes.map((note) => (
          <span key={note} className="flex gap-1 text-xs text-warning">
            <TriangleAlert className="mt-0.5 size-3 shrink-0" />
            {t(`import.note_${note}`)}
          </span>
        ))}
      </span>
    </label>
  );
}
