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
import { useI18n } from "@/lib/i18n";
import { deleteSession, through, useSessions } from "@/stores/sessions";

export function DeleteSessionDialog() {
  const { t, tf } = useI18n();
  const session = useSessions((s) => s.deleting);
  const sessions = useSessions((s) => s.sessions);
  const others = session ? through(sessions, session).length : 0;
  return (
    <AlertDialog open={session !== null} onOpenChange={(open) => !open && useSessions.setState({ deleting: null })}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle className="wrap-anywhere">
            {tf("session.delete_title", { name: session?.name ?? "" })}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {t("session.delete_text")} {others > 0 && tf("session.delete_jump", { count: others })}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel>
          <AlertDialogAction variant="destructive" onClick={() => session && deleteSession(session)}>
            {t("common.delete")}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
