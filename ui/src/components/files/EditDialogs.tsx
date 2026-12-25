import { CircleAlert, FolderOpen, Loader2, SquarePen, Upload, X } from "lucide-react";
import { type ReactNode, useState } from "react";

import { Details } from "@/components/sessions/ConnectBody";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { Edited } from "@/lib/api";
import { shownName, sizeText } from "@/lib/files";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { askEdit, closeEdit, isUnsent, needsUser, revealEdit, sendEdit, showEdit, useEdits } from "@/stores/edits";

const LOOK = "max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto";

/** The question about a file that was saved, and the list of all files
 *  that are open in other programs. */
export function EditDialogs() {
  const { t } = useI18n();
  const { list, shown, asking } = useEdits();
  const edit = list.find(({ id }) => id === asking);
  return (
    <>
      <Dialog open={edit !== undefined} onOpenChange={(open) => !open && useEdits.setState({ asking: null })}>
        <DialogContent
          className={cn(LOOK, "sm:max-w-md")}
          onInteractOutside={(event) => event.preventDefault()}
          // No button has the keyboard at first: Enter that was meant for
          // the other program must not send anything.
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            (event.currentTarget as HTMLElement).focus();
          }}
          tabIndex={-1}
        >
          {edit && <Question key={edit.id} edit={edit} />}
        </DialogContent>
      </Dialog>
      <Dialog open={shown} onOpenChange={(shown) => useEdits.setState({ shown })}>
        <DialogContent className={cn(LOOK, "sm:max-w-xl")}>
          <DialogHeader>
            <DialogTitle>{t("edits.title")}</DialogTitle>
            <DialogDescription>{t("edits.hint")}</DialogDescription>
          </DialogHeader>
          {list.length === 0 ? (
            <p className="rounded-md border border-dashed p-4 text-center text-sm text-muted-foreground">
              {t("edits.none")}
            </p>
          ) : (
            <ul className="divide-y rounded-md border">
              {list.map((edit) => (
                <Line key={edit.id} edit={edit} />
              ))}
            </ul>
          )}
          <Button className="justify-self-end" onClick={() => useEdits.setState({ shown: false })}>
            {t("common.close")}
          </Button>
        </DialogContent>
      </Dialog>
    </>
  );
}

const whereOf = ({ server, folder }: Edited) => `${server}: ${shownName(folder)}`;

function Question({ edit }: { edit: Edited }) {
  const { t, tf } = useI18n();
  const [always, setAlways] = useState(edit.always);
  const { id, state } = edit;
  const name = shownName(edit.name);
  const later = () => useEdits.setState({ asking: null });
  const title = {
    clash: edit.state === "clash" ? `edits.clash_${edit.clash}_title` : "",
    notSent: "edits.not_sent_title",
    notOpened: "edits.not_opened_title",
    sending: "edits.sending_title",
  }[state as string];
  const wrap = "h-auto min-h-9 whitespace-normal";
  return (
    <>
      <DialogHeader>
        <DialogTitle className="pr-6 leading-snug wrap-anywhere">
          {tf(title ?? "edits.changed_title", { name })}
        </DialogTitle>
        <DialogDescription className="wrap-anywhere">{whereOf(edit)}</DialogDescription>
      </DialogHeader>
      {state === "clash" && <p className="text-sm">{t(`edits.clash_${edit.clash}_text`)}</p>}
      <Trouble edit={edit} />
      {state === "sending" ? (
        <p role="status" className="flex items-center gap-2 text-sm text-muted-foreground">
          <Loader2 className="size-4 animate-spin" />
          <Amount edit={edit} />
        </p>
      ) : state === "notOpened" ? (
        <div className="flex justify-end">
          <Button onClick={() => void closeEdit(id, true)}>{t("common.close")}</Button>
        </div>
      ) : (
        <>
          {state !== "clash" && (
            <label className="flex items-center gap-2 text-sm">
              <Checkbox checked={always} onCheckedChange={(on) => setAlways(on === true)} />
              {t("edits.always")}
            </label>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            <Button variant="ghost" className={wrap} onClick={later}>
              {t("edits.later")}
            </Button>
            {state === "clash" ? (
              <>
                {edit.clash !== "gone" && (
                  <Button variant="outline" className={wrap} onClick={() => sendEdit(id, "beside", always)}>
                    {t("edits.beside")}
                  </Button>
                )}
                <Button
                  variant={edit.clash === "gone" ? "default" : "destructive"}
                  className={wrap}
                  onClick={() => sendEdit(id, "overwrite", always)}
                >
                  {t(edit.clash === "gone" ? "edits.send_anyway" : "edits.overwrite")}
                </Button>
              </>
            ) : (
              <Button className={wrap} onClick={() => sendEdit(id, null, always)}>
                {t("edits.send")}
              </Button>
            )}
          </div>
        </>
      )}
    </>
  );
}

/** How much of it is there. */
function Amount({ edit: { done, size } }: { edit: Edited }) {
  const { language } = useI18n();
  return (
    <span className="tabular-nums">
      {sizeText(done, language)}
      {size !== null && ` / ${sizeText(size, language)}`}
    </span>
  );
}

function Trouble({ edit }: { edit: Edited }) {
  const { t } = useI18n();
  const error = edit.state === "notSent" || edit.state === "notOpened" ? edit.error : null;
  if (!error && !edit.notShown) return null;
  const text = error ? (error.closed ? "edits.need_files" : error.key) : "edits.not_shown";
  const detail = error ? error.detail : edit.notShown;
  return (
    <div className="grid gap-1">
      <p role="alert" className="flex gap-1.5 text-sm wrap-anywhere">
        <CircleAlert className="mt-0.5 size-4 shrink-0 text-destructive" />
        <span className="selectable min-w-0">{t(text)}</span>
      </p>
      {detail && <Details text={shownName(detail)} />}
    </div>
  );
}

function Line({ edit }: { edit: Edited }) {
  const { t, tf } = useI18n();
  const [closing, setClosing] = useState(false);
  const { id, state } = edit;
  const name = shownName(edit.name);
  const busy = state === "opening" || state === "sending";
  const close = async (discard: boolean) => setClosing(!(await closeEdit(id, discard)));
  const icon = "size-4";
  return (
    <li className="grid gap-1.5 p-2.5">
      <div className="flex flex-wrap items-center gap-2">
        <div className="min-w-0 flex-1 basis-48">
          <p className="truncate text-sm font-medium" title={name}>
            {name}
          </p>
          <p className="selectable truncate text-xs text-muted-foreground" title={whereOf(edit)}>
            {whereOf(edit)}
          </p>
        </div>
        <span
          role="status"
          className={cn("flex items-center gap-1.5 text-xs text-muted-foreground", isUnsent(edit) && "text-warning")}
        >
          {busy && <Loader2 className="size-3.5 animate-spin" />}
          {t(`edits.state_${state}`)} {busy && <Amount edit={edit} />}
        </span>
        <div className="flex shrink-0">
          {needsUser(edit) && state !== "notOpened" && (
            <Tool label={tf("edits.send_name", { name })} onClick={() => sendEdit(id, null, edit.always)}>
              <Upload className={icon} />
            </Tool>
          )}
          {!busy && state !== "notOpened" && (
            <Tool label={tf("edits.show_name", { name })} onClick={() => showEdit(id)}>
              <SquarePen className={icon} />
            </Tool>
          )}
          {!busy && state !== "notOpened" && (
            <Tool label={tf("edits.reveal_name", { name })} onClick={() => revealEdit(id)}>
              <FolderOpen className={icon} />
            </Tool>
          )}
          <Tool
            label={tf("edits.close_name", { name })}
            disabled={state === "sending"}
            onClick={() => void close(false)}
          >
            <X className={icon} />
          </Tool>
        </div>
      </div>
      {edit.always && (
        <label className="flex items-center gap-2 text-xs">
          <Checkbox checked onCheckedChange={() => askEdit(id)} />
          {t("edits.always")}
        </label>
      )}
      {closing && isUnsent(edit) && (
        <div role="alert" className="flex flex-wrap items-center justify-end gap-2 text-sm">
          <span className="mr-auto min-w-0 wrap-anywhere">{t("edits.discard_text")}</span>
          <Button size="sm" variant="outline" autoFocus onClick={() => setClosing(false)}>
            {t("common.cancel")}
          </Button>
          <Button size="sm" variant="destructive" onClick={() => void close(true)}>
            {t("edits.discard")}
          </Button>
        </div>
      )}
      <Trouble edit={edit} />
    </li>
  );
}

const Tool = ({
  label,
  disabled,
  onClick,
  children,
}: {
  label: string;
  disabled?: boolean;
  onClick: () => void;
  children: ReactNode;
}) => (
  <Button
    type="button"
    variant="ghost"
    size="icon"
    className="size-7"
    title={label}
    aria-label={label}
    disabled={disabled}
    onClick={onClick}
  >
    {children}
  </Button>
);
