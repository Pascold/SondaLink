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
import { deleteSession, useSessions } from "@/stores/sessions";

export function DeleteSessionDialog() {
  const { t, tf } = useI18n();
  const session = useSessions((s) => s.deleting);
  return (
    <AlertDialog open={session !== null} onOpenChange={(open) => !open && useSessions.setState({ deleting: null })}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle className="wrap-anywhere">
            {tf("session.delete_title", { name: session?.name ?? "" })}
          </AlertDialogTitle>
          <AlertDialogDescription>{t("session.delete_text")}</AlertDialogDescription>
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
