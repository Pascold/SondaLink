import { useState } from "react";

import { ConnectBody } from "@/components/sessions/ConnectBody";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { Decision, Meta, Taken } from "@/lib/api";
import { dateText, shownName, sizeText } from "@/lib/files";
import { useI18n } from "@/lib/i18n";
import { refuse, useConnect } from "@/stores/connect";
import { answerTransfer, changeTransfers, useTransfers } from "@/stores/transfers";

/** The questions of transfers: names that are taken, logins of their own
 *  connections, and cancelling many. */
export function TransferDialogs() {
  const { t, tf } = useI18n();
  const { summary, asking, answered, removing } = useTransfers();
  const { question } = summary;
  const login = useConnect((s) => s.background.find((connection) => connection.question !== null));
  const cancel = () => {
    if (removing) changeTransfers(removing, { kind: "remove" });
  };
  return (
    <>
      <Dialog
        open={asking && question !== null && question.id !== answered}
        // The file waits; the others go on.
        onOpenChange={(open) => !open && useTransfers.setState({ asking: false })}
      >
        <DialogContent
          className="max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto sm:max-w-md"
          // No button has the keyboard at first: Enter that was meant for
          // something else must not overwrite a file.
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            (event.currentTarget as HTMLElement).focus();
          }}
          tabIndex={-1}
        >
          {question && <TakenQuestion key={question.id} question={question} />}
        </DialogContent>
      </Dialog>
      <Dialog open={login !== undefined} onOpenChange={(open) => !open && login && refuse(login)}>
        <DialogContent
          className="max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto sm:max-w-md"
          onInteractOutside={(event) => event.preventDefault()}
        >
          <DialogHeader>
            <DialogTitle>{t("transfers.login_title")}</DialogTitle>
            <DialogDescription>{t("transfers.login_text")}</DialogDescription>
          </DialogHeader>
          {login && <ConnectBody connection={login} onClose={() => refuse(login)} onRetry={() => {}} />}
        </DialogContent>
      </Dialog>
      <AlertDialog open={removing !== null} onOpenChange={(open) => !open && useTransfers.setState({ removing: null })}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{tf("transfers.cancel_title", { count: removing?.length ?? 0 })}</AlertDialogTitle>
            <AlertDialogDescription>{t("transfers.cancel_text")}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t("transfers.keep")}</AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={cancel}>
              {t("transfers.cancel")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}

function TakenQuestion({ question }: { question: Taken }) {
  const { t, tf } = useI18n();
  const { id, name, to, source, target, more, direction } = question;
  const [forAll, setForAll] = useState(false);
  const decide = (decision: Decision) => () => answerTransfer(id, decision, forAll);
  const files = source.kind === "file" && target.kind === "file";
  const resumable = files && target.size !== null && source.size !== null && target.size < source.size;
  const choice = (decision: Decision, text: string, enabled = true) => (
    <Button
      variant="outline"
      size="sm"
      className="h-auto min-h-8 whitespace-normal"
      disabled={!enabled}
      onClick={decide(decision)}
    >
      {t(text)}
    </Button>
  );
  return (
    <>
      <DialogHeader>
        <DialogTitle className="pr-6 leading-snug wrap-anywhere">
          {tf("transfers.taken_title", { name: shownName(name) })}
        </DialogTitle>
        <DialogDescription className="wrap-anywhere">
          {tf(direction === "upload" ? "transfers.taken_server" : "transfers.taken_here", {
            path: shownName(to),
          })}
        </DialogDescription>
      </DialogHeader>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 text-sm">
        <dt className="text-muted-foreground">{t("transfers.is_there")}</dt>
        <Facts meta={target} other={source} />
        <dt className="text-muted-foreground">{t("transfers.comes")}</dt>
        <Facts meta={source} other={target} />
      </dl>
      <div className="grid grid-cols-2 gap-2">
        <Button
          size="sm"
          variant="destructive"
          className="h-auto min-h-8 whitespace-normal"
          disabled={!files}
          onClick={decide("overwrite")}
        >
          {t("transfers.overwrite")}
        </Button>
        {choice("keepBoth", "transfers.keep_both")}
        {choice("ifNewer", "transfers.if_newer", files)}
        {choice("ifSizeDiffers", "transfers.if_size", files)}
        {choice("resume", "transfers.continue", resumable)}
        {choice("skip", "transfers.skip")}
      </div>
      <label className="flex items-center gap-2 text-sm">
        <Checkbox checked={forAll} onCheckedChange={(on) => setForAll(on === true)} />
        {more > 0 ? tf("transfers.for_all_more", { count: more }) : t("transfers.for_all")}
      </label>
    </>
  );
}

function Facts({ meta, other }: { meta: Meta; other: Meta }) {
  const { t, language } = useI18n();
  const newer = meta.modified !== null && other.modified !== null && meta.modified > other.modified;
  return (
    <dd className="tabular-nums">
      {meta.kind === "folder" ? t("transfers.a_folder") : meta.size === null ? "" : sizeText(meta.size, language)}
      {meta.modified !== null && `, ${dateText(meta.modified, language)}`}
      {newer && <span className="text-muted-foreground"> ({t("transfers.newer")})</span>}
    </dd>
  );
}
