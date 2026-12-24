import { Ban, Copy, FolderInput } from "lucide-react";

import { shownName } from "@/lib/files";
import { useDrag } from "@/lib/drag";
import { useI18n } from "@/lib/i18n";

/** What is being dragged, beside the pointer. */
export function DragLabel() {
  const { tf } = useI18n();
  const { drag, x, y, target } = useDrag();
  if (!drag) return null;
  const Icon = !target ? Ban : target.panel === drag.panel ? FolderInput : Copy;
  return (
    <div
      aria-hidden
      className="pointer-events-none fixed top-0 left-0 z-50 flex max-w-64 items-center gap-1.5 rounded-md border bg-popover px-2 py-1 text-xs text-popover-foreground shadow-md"
      style={{
        transform: `translate(${Math.min(x + 12, window.innerWidth - 150)}px, ${Math.min(y + 12, window.innerHeight - 32)}px)`,
      }}
    >
      <Icon className="size-3.5 shrink-0" />
      <span className="truncate">
        {drag.names.length === 1 ? shownName(drag.names[0]) : tf("files.count", { count: drag.names.length })}
      </span>
    </div>
  );
}
