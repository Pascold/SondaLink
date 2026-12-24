import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { useI18n } from "@/lib/i18n";
import { closeTest, retryTest, useConnect } from "@/stores/connect";

import { ConnectBody } from "./ConnectBody";

/** The window of a connection test. */
export function ConnectDialog() {
  const { tf } = useI18n();
  const connection = useConnect((s) => (s.testing === null ? undefined : s.connections[s.testing]));
  return (
    <Dialog open={connection !== undefined} onOpenChange={(open) => !open && closeTest()}>
      <DialogContent
        className="max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto sm:max-w-md"
        aria-describedby={undefined}
        // A click beside it would throw a typed password away.
        onInteractOutside={(e) => e.preventDefault()}
      >
        <DialogTitle className="pr-6 leading-snug wrap-anywhere">
          {tf("connect.title", { name: connection?.name ?? "" })}
        </DialogTitle>
        {connection && <ConnectBody connection={connection} onClose={closeTest} onRetry={retryTest} />}
      </DialogContent>
    </Dialog>
  );
}
