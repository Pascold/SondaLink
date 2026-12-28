import { useEffect, useRef, useState } from "react";

import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { Connection } from "@/stores/connect";

import { ConnectBody } from "./ConnectBody";

interface Props {
  connection: Connection;
  /** Something is below it that may shine through. */
  covers: boolean;
  onClose: () => void;
  onRetry: () => void;
}

/** A connection that is being made, over the panel or terminal it is for.
 *  Whether to trust a server is asked in a window of its own if the panel
 *  is too small: nobody should decide about half of a fingerprint. */
export function ConnectOverlay({ connection, covers, onClose, onRetry }: Props) {
  const { tf } = useI18n();
  const place = useRef<HTMLDivElement>(null);
  // The question that did not fit.
  const [tooLarge, setTooLarge] = useState<number | null>(null);
  const { question } = connection;
  const kind = question?.question.kind;
  // Others have fields, and what was typed would not move along.
  const asked = question && (kind === "hostKey" || kind === "certificate") ? question.id : null;
  const inWindow = asked !== null && tooLarge === asked;

  useEffect(() => {
    const element = place.current;
    if (asked === null || !element) return;
    // It has no size while another tab is shown, and is looked at again
    // when that changes.
    const look = () => {
      if (element.clientHeight > 0 && element.scrollHeight > element.clientHeight) setTooLarge(asked);
    };
    look();
    const observer = new ResizeObserver(look);
    observer.observe(element);
    return () => observer.disconnect();
  }, [asked]);

  const title = tf("connect.title", { name: connection.name });
  const body = <ConnectBody connection={connection} onClose={onClose} onRetry={onRetry} />;
  return (
    <div
      ref={place}
      className={cn("absolute inset-0 z-20 grid overflow-auto p-3", covers ? "bg-background/60" : "bg-background")}
      onContextMenu={(e) => e.stopPropagation()}
    >
      {inWindow ? (
        <Dialog open onOpenChange={(open) => !open && onClose()}>
          <DialogContent
            className="max-h-[calc(100%-1rem)] grid-cols-[minmax(0,1fr)] gap-3 overflow-auto p-5 sm:max-w-xl"
            aria-describedby={undefined}
            onInteractOutside={(e) => e.preventDefault()}
          >
            <DialogTitle className="pr-6 text-base leading-snug wrap-anywhere">{title}</DialogTitle>
            {body}
          </DialogContent>
        </Dialog>
      ) : (
        <section
          aria-label={title}
          className="m-auto grid w-full max-w-md gap-4 rounded-lg border bg-card p-4 shadow-sm"
        >
          <h3 className="text-sm leading-snug font-semibold wrap-anywhere">{title}</h3>
          {body}
        </section>
      )}
    </div>
  );
}
