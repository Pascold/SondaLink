import { CircleCheck, CircleX, Loader2, LockOpen, ShieldAlert, Waypoints } from "lucide-react";
import { type FormEvent, type ReactNode, useId, useState } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import type { ConnectError, HostKey, JumpHost, Question, ServerInfo } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { answer, type Connection, forgetKey } from "@/stores/connect";

interface Props {
  connection: Connection;
  /** Gives up, or closes what is left. */
  onClose: () => void;
  onRetry: () => void;
}

/** A connection that is being made: how far it is, what it asks and how it
 *  ended. */
export function ConnectBody({ connection, onClose, onRetry }: Props) {
  const { t } = useI18n();
  const { question, outcome, step } = connection;
  if (question)
    return (
      <>
        {question.jump && <AtJump jump={question.jump} />}
        <QuestionForm key={question.id} connection={connection} question={question.question} onClose={onClose} />
      </>
    );
  if (outcome) {
    if ("ok" in outcome) return <Success server={outcome.ok} onClose={onClose} />;
    return <Failure connection={connection} error={outcome.error} onClose={onClose} onRetry={onRetry} />;
  }
  return (
    <>
      <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
        <Loader2 className="size-4 animate-spin" />
        {t(step === "connecting" ? "connect.step_connecting" : "connect.step_logging_in")}
      </p>
      <Buttons>
        <Button variant="outline" onClick={onClose}>
          {t("common.cancel")}
        </Button>
      </Buttons>
    </>
  );
}

/** What follows is about this server and not about the one at the end. */
function AtJump({ jump }: { jump: JumpHost }) {
  const { tf } = useI18n();
  return (
    <p className="flex items-center gap-2 text-xs wrap-anywhere text-muted-foreground">
      <Waypoints className="size-4 shrink-0" />
      <span className="min-w-0">{tf("connect.at_jump", { name: jump.name })}</span>
    </p>
  );
}

const Buttons = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-wrap justify-end gap-2">{children}</div>
);

function Key({ title, hostKey }: { title?: string; hostKey: HostKey }) {
  const { t } = useI18n();
  return (
    <div className="rounded-md border bg-muted/40 p-3 text-xs">
      {title && <p className="mb-1.5 font-medium">{title}</p>}
      <dl className="selectable grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1">
        <dt className="text-muted-foreground">{t("connect.algorithm")}</dt>
        <dd className="font-mono">{hostKey.algorithm}</dd>
        <dt className="text-muted-foreground">{t("connect.fingerprint")}</dt>
        <dd className="font-mono break-all">{hostKey.fingerprint}</dd>
      </dl>
    </div>
  );
}

/** Everyone on the way can read along. */
export function Unencrypted() {
  const { t } = useI18n();
  return (
    <p className="flex gap-2 rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-foreground">
      <LockOpen className="size-4 shrink-0 text-destructive" />
      <span className="min-w-0">{t("connect.plain_password")}</span>
    </p>
  );
}

function Success({ server, onClose }: { server: ServerInfo; onClose: () => void }) {
  const { t } = useI18n();
  return (
    <>
      <p className="text-sm flex items-center gap-2 text-foreground" role="status">
        <CircleCheck className="size-5 text-green-600 dark:text-green-500" />
        {t("connect.ok")}
      </p>
      <p className="selectable text-xs wrap-anywhere text-muted-foreground">
        {t("connect.software")}: {server.software}
      </p>
      {server.hostKey ? (
        <Key
          title={t(server.hostKey.algorithm === "X.509" ? "connect.certificate" : "connect.host_key")}
          hostKey={server.hostKey}
        />
      ) : (
        <Unencrypted />
      )}
      <Buttons>
        <Button autoFocus onClick={onClose}>
          {t("common.close")}
        </Button>
      </Buttons>
    </>
  );
}

/** The raw message of a server or a library. */
export function Details({ text }: { text: string }) {
  const { t } = useI18n();
  return (
    <details className="text-xs text-muted-foreground">
      <summary className="cursor-default">{t("connect.details")}</summary>
      <p className="selectable mt-1.5 rounded-md bg-muted p-2 font-mono break-words whitespace-pre-wrap">{text}</p>
    </details>
  );
}

function Failure({ connection, error, onClose, onRetry }: Props & { error: ConnectError }) {
  const { t, tf } = useI18n();
  const Icon = error.changedKey ? ShieldAlert : CircleX;
  return (
    <>
      {error.jump && <AtJump jump={error.jump} />}
      <p className="text-sm selectable flex gap-2 wrap-anywhere text-foreground" role="alert">
        <Icon className="size-5 shrink-0 text-destructive" />
        <span className="min-w-0">{tf(error.key, error.args)}</span>
      </p>
      {error.changedKey && (
        <>
          <Key title={t("connect.known_key")} hostKey={error.changedKey.known} />
          <Key title={t("connect.shown_key")} hostKey={error.changedKey.shown} />
          <p className="text-xs text-muted-foreground">{t("connect.forget_text")}</p>
        </>
      )}
      {error.detail && !error.changedKey && <Details text={error.detail} />}
      <Buttons>
        {error.changedKey ? (
          <Button
            variant="destructive"
            className="mr-auto"
            onClick={() => forgetKey(error.jump ?? connection, onRetry)}
          >
            {t("connect.forget_key")}
          </Button>
        ) : (
          <Button variant="outline" onClick={onRetry}>
            {t("connect.retry")}
          </Button>
        )}
        <Button autoFocus onClick={onClose}>
          {t("common.close")}
        </Button>
      </Buttons>
    </>
  );
}

function QuestionForm({ connection, question, onClose }: Omit<Props, "onRetry"> & { question: Question }) {
  const { t, tf } = useI18n();
  const count =
    question.kind === "hostKey" || question.kind === "certificate"
      ? 0
      : question.kind === "interactive"
        ? question.prompts.length
        : 1;
  const [values, setValues] = useState<string[]>(() => Array(count).fill(""));
  const id = useId();
  const [remember, setRemember] = useState("remember" in question && question.remember);
  const send = (event: FormEvent) => {
    event.preventDefault();
    answer(connection, { values, remember });
  };
  const input = (index: number, echo: boolean, label: string) => (
    <Input
      type={echo ? "text" : "password"}
      aria-label={label}
      id={`${id}-${index}`}
      autoFocus={index === 0}
      autoComplete="off"
      spellCheck={false}
      value={values[index]}
      onChange={(e) => setValues((values) => values.map((v, i) => (i === index ? e.target.value : v)))}
    />
  );
  const cancel = (
    <Button type="button" variant="outline" onClick={onClose}>
      {t("common.cancel")}
    </Button>
  );

  if (question.kind === "hostKey") {
    const { host, port, key } = question;
    return (
      <form onSubmit={send} className="grid gap-4">
        <h3 className="font-medium">{t("connect.trust_title")}</h3>
        <p className="text-sm wrap-anywhere text-muted-foreground">{tf("connect.trust_text", { host, port })}</p>
        <Key hostKey={key} />
        <Buttons>
          {cancel}
          <Button type="submit">{t("connect.trust")}</Button>
        </Buttons>
      </form>
    );
  }

  if (question.kind === "certificate") {
    const { host, port, key, reason, detail, changed } = question;
    return (
      <form onSubmit={send} className="grid gap-4">
        <h3 className="flex items-center gap-2 font-medium">
          <ShieldAlert className="size-5 shrink-0 text-destructive" />
          {t("connect.certificate_title")}
        </h3>
        <div role="alert" className="grid gap-1 text-sm">
          {changed && <p className="font-medium text-destructive">{t("connect.certificate_changed")}</p>}
          <p>{t(reason)}</p>
        </div>
        <p className="text-sm wrap-anywhere text-muted-foreground">{tf("connect.certificate_text", { host, port })}</p>
        <Key hostKey={key} />
        <Details text={detail} />
        <Buttons>
          {cancel}
          <Button type="submit" variant={changed ? "destructive" : "default"}>
            {t("connect.trust")}
          </Button>
        </Buttons>
      </form>
    );
  }

  if (question.kind === "interactive") {
    const { host, name, instructions, prompts } = question;
    return (
      <form onSubmit={send} className="grid gap-4">
        <h3 className="font-medium wrap-anywhere">{tf("connect.interactive_title", { host })}</h3>
        <p className="text-sm text-muted-foreground">{t("connect.interactive_hint")}</p>
        {(name || instructions) && (
          <p className="selectable max-h-40 overflow-auto rounded-md bg-muted p-2 text-xs wrap-anywhere whitespace-pre-wrap">
            {[name, instructions].filter(Boolean).join("\n")}
          </p>
        )}
        {prompts.map((prompt, index) => (
          <div key={index} className="grid gap-1.5">
            <Label htmlFor={`${id}-${index}`} className="leading-snug wrap-anywhere">
              {prompt.text || t("connect.answer")}
            </Label>
            {input(index, prompt.echo, prompt.text || t("connect.answer"))}
          </div>
        ))}
        <Buttons>
          {cancel}
          <Button type="submit">{t("connect.continue")}</Button>
        </Buttons>
      </form>
    );
  }

  const password = question.kind === "password";
  const title = password
    ? tf("connect.password_title", { user: question.user, host: question.host })
    : tf("connect.passphrase_title", { file: question.file });
  return (
    <form onSubmit={send} className="grid gap-3">
      <p className="text-sm wrap-anywhere text-foreground">{title}</p>
      {question.again && (
        <p role="alert" className="text-xs text-destructive">
          {t(password ? "connect.password_again" : "connect.passphrase_again")}
        </p>
      )}
      {password && question.plain && <Unencrypted />}
      {input(0, false, title)}
      {question.canRemember && (
        <label className="flex items-center gap-2 text-xs text-muted-foreground">
          <Checkbox checked={remember} onCheckedChange={(on) => setRemember(on === true)} />
          {t("session.save_password")}
        </label>
      )}
      <Buttons>
        {cancel}
        <Button type="submit">{t("connect.continue")}</Button>
      </Buttons>
    </form>
  );
}
