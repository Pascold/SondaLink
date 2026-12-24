import { CircleCheck, CircleX, Loader2, ShieldAlert } from "lucide-react";
import { type FormEvent, type ReactNode, useState } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import type { ConnectError, HostKey, Question, ServerInfo } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { answer, closeConnect, type Connecting, forgetKeyAndRetry, retry, useConnect } from "@/stores/connect";

/** A connection test: how far it is, what it asks and how it ended. */
export function ConnectDialog() {
  const { tf } = useI18n();
  const current = useConnect((s) => s.current);
  return (
    <Dialog open={current !== null} onOpenChange={(open) => !open && closeConnect()}>
      <DialogContent
        className="max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto sm:max-w-md"
        // A click beside it would throw a typed password away.
        onInteractOutside={(e) => e.preventDefault()}
      >
        <DialogTitle className="pr-6 leading-snug wrap-anywhere">
          {tf("connect.title", { name: current?.name ?? "" })}
        </DialogTitle>
        {current && <Body current={current} />}
      </DialogContent>
    </Dialog>
  );
}

function Body({ current }: { current: Connecting }) {
  const { t } = useI18n();
  const { question, outcome, step } = current;
  if (question) return <QuestionForm key={question.id} question={question.question} />;
  if (outcome) return "ok" in outcome ? <Success server={outcome.ok} /> : <Failure error={outcome.error} />;
  return (
    <>
      <DialogDescription className="flex items-center gap-2" role="status">
        <Loader2 className="size-4 animate-spin" />
        {t(step === "connecting" ? "connect.step_connecting" : "connect.step_logging_in")}
      </DialogDescription>
      <Buttons>
        <Button variant="outline" onClick={closeConnect}>
          {t("common.cancel")}
        </Button>
      </Buttons>
    </>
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

function Success({ server }: { server: ServerInfo }) {
  const { t } = useI18n();
  return (
    <>
      <DialogDescription className="flex items-center gap-2 text-foreground" role="status">
        <CircleCheck className="size-5 text-green-600 dark:text-green-500" />
        {t("connect.ok")}
      </DialogDescription>
      <p className="selectable text-xs wrap-anywhere text-muted-foreground">
        {t("connect.software")}: {server.software}
      </p>
      <Key title={t("connect.host_key")} hostKey={server.hostKey} />
      <Buttons>
        <Button autoFocus onClick={closeConnect}>
          {t("common.close")}
        </Button>
      </Buttons>
    </>
  );
}

function Failure({ error }: { error: ConnectError }) {
  const { t, tf } = useI18n();
  const Icon = error.changedKey ? ShieldAlert : CircleX;
  return (
    <>
      <DialogDescription className="selectable flex gap-2 wrap-anywhere text-foreground" role="alert">
        <Icon className="size-5 shrink-0 text-destructive" />
        <span className="min-w-0">{tf(error.key, error.args)}</span>
      </DialogDescription>
      {error.changedKey && (
        <>
          <Key title={t("connect.known_key")} hostKey={error.changedKey.known} />
          <Key title={t("connect.shown_key")} hostKey={error.changedKey.shown} />
          <p className="text-xs text-muted-foreground">{t("connect.forget_text")}</p>
        </>
      )}
      {error.detail && !error.changedKey && (
        <details className="text-xs text-muted-foreground">
          <summary className="cursor-default">{t("connect.details")}</summary>
          <p className="selectable mt-1.5 rounded-md bg-muted p-2 font-mono break-words whitespace-pre-wrap">{error.detail}</p>
        </details>
      )}
      <Buttons>
        {error.changedKey ? (
          <Button variant="destructive" className="mr-auto" onClick={forgetKeyAndRetry}>
            {t("connect.forget_key")}
          </Button>
        ) : (
          <Button variant="outline" onClick={retry}>
            {t("connect.retry")}
          </Button>
        )}
        <Button autoFocus onClick={closeConnect}>
          {t("common.close")}
        </Button>
      </Buttons>
    </>
  );
}

function QuestionForm({ question }: { question: Question }) {
  const { t, tf } = useI18n();
  const count = question.kind === "hostKey" ? 0 : question.kind === "interactive" ? question.prompts.length : 1;
  const [values, setValues] = useState<string[]>(() => Array(count).fill(""));
  const [remember, setRemember] = useState("remember" in question && question.remember);
  const send = (event: FormEvent) => {
    event.preventDefault();
    answer({ values, remember });
  };
  const input = (index: number, echo: boolean, label: string) => (
    <Input
      type={echo ? "text" : "password"}
      aria-label={label}
      id={`answer-${index}`}
      autoFocus={index === 0}
      autoComplete="off"
      spellCheck={false}
      value={values[index]}
      onChange={(e) => setValues((values) => values.map((v, i) => (i === index ? e.target.value : v)))}
    />
  );
  const cancel = (
    <Button type="button" variant="outline" onClick={closeConnect}>
      {t("common.cancel")}
    </Button>
  );

  if (question.kind === "hostKey") {
    const { host, port, key } = question;
    return (
      <form onSubmit={send} className="grid gap-4">
        <h3 className="font-medium">{t("connect.trust_title")}</h3>
        <DialogDescription className="wrap-anywhere">{tf("connect.trust_text", { host, port })}</DialogDescription>
        <Key hostKey={key} />
        <Buttons>
          {cancel}
          <Button type="submit">{t("connect.trust")}</Button>
        </Buttons>
      </form>
    );
  }

  if (question.kind === "interactive") {
    const { host, name, instructions, prompts } = question;
    return (
      <form onSubmit={send} className="grid gap-4">
        <h3 className="font-medium wrap-anywhere">{tf("connect.interactive_title", { host })}</h3>
        <DialogDescription>{t("connect.interactive_hint")}</DialogDescription>
        {(name || instructions) && (
          <p className="selectable max-h-40 overflow-auto rounded-md bg-muted p-2 text-xs wrap-anywhere whitespace-pre-wrap">
            {[name, instructions].filter(Boolean).join("\n")}
          </p>
        )}
        {prompts.map((prompt, index) => (
          <div key={index} className="grid gap-1.5">
            <Label htmlFor={`answer-${index}`} className="leading-snug wrap-anywhere">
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
      <DialogDescription className="wrap-anywhere text-foreground">{title}</DialogDescription>
      {question.again && (
        <p role="alert" className="text-xs text-destructive">
          {t(password ? "connect.password_again" : "connect.passphrase_again")}
        </p>
      )}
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
