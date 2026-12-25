import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect } from "react";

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
import { api } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { activePane, useTerminals } from "@/stores/terminals";

/** The questions before lines are pasted and before connections close. */
export function TerminalDialogs() {
  const { t, tf } = useI18n();
  const { pasting, closing } = useTerminals();

  // The window asks before it closes with open terminals or transfers.
  useEffect(() => {
    type Open = { terminals: number; transfers: number; tunnels: number; edits: number };
    const listening = listen<Open>("close-asked", ({ payload: { terminals, ...others } }) => {
      const close = () => void getCurrentWindow().close();
      useTerminals.setState({ closing: { count: terminals, ...others, quit: true, close } });
    });
    return () => void listening.then((stop) => stop());
  }, []);

  const toTerminal = (event: Event) => {
    event.preventDefault();
    activePane()?.view.focus();
  };
  const paste = () => {
    if (pasting) useTerminals.getState().panes[pasting.pane]?.view.paste(pasting.text, true);
  };
  const lines = pasting ? pasting.text.replace(/(\r\n|\r|\n)$/, "").split(/\r\n|\r|\n/).length : 0;

  return (
    <>
      <AlertDialog open={pasting !== null} onOpenChange={(open) => !open && useTerminals.setState({ pasting: null })}>
        <AlertDialogContent className="grid-cols-[minmax(0,1fr)]" onCloseAutoFocus={toTerminal}>
          <AlertDialogHeader>
            <AlertDialogTitle>{tf("terminal.paste_title", { count: lines })}</AlertDialogTitle>
            <AlertDialogDescription>{t("terminal.paste_text")}</AlertDialogDescription>
          </AlertDialogHeader>
          <pre className="selectable max-h-40 overflow-auto rounded-md border bg-muted p-2 font-mono text-xs">
            {pasting?.text.slice(0, 5000)}
            {(pasting?.text.length ?? 0) > 5000 && "…"}
          </pre>
          <AlertDialogFooter>
            <AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel>
            <AlertDialogAction onClick={paste}>{t("terminal.paste")}</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <AlertDialog
        open={closing !== null}
        onOpenChange={(open) => {
          if (open) return;
          useTerminals.setState({ closing: null });
        }}
      >
        <AlertDialogContent onCloseAutoFocus={toTerminal}>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {closing?.quit ? t("terminal.quit_title") : tf("terminal.close_title", { count: closing?.count ?? 0 })}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {closing !== null &&
                closing.count > 0 &&
                tf(closing.quit ? "terminal.quit_text" : "terminal.close_text", { count: closing.count })}{" "}
              {closing !== null && closing.transfers > 0 && t("transfers.quit_text")}{" "}
              {closing !== null && closing.tunnels > 0 && tf("tunnels.quit_text", { count: closing.tunnels })}{" "}
              {closing !== null && closing.edits > 0 && tf("edits.quit_text", { count: closing.edits })}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel onClick={() => closing?.quit && api.keepOpen().catch(() => {})}>
              {t("common.cancel")}
            </AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={() => closing?.close()}>
              {t(closing?.quit ? "terminal.close_quit" : "common.close")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
