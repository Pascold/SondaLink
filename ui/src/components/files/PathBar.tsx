import { ChevronRight, Monitor, Pencil } from "lucide-react";
import { Fragment, useEffect, useRef, useState } from "react";

import { Input } from "@/components/ui/input";
import type { Listing } from "@/lib/api";
import { shownName } from "@/lib/files";
import { useI18n } from "@/lib/i18n";

interface Props {
  listing: Listing | null;
  disabled: boolean;
  /** Opens a folder on the way. */
  onOpen: (path: string) => void;
  onType: (text: string) => void;
}

/** The path of the folder: its parts can be clicked, and it can be typed. */
export function PathBar({ listing, disabled, onOpen, onType }: Props) {
  const { t } = useI18n();
  const [typed, setTyped] = useState<string | null>(null);
  const parts = useRef<HTMLDivElement>(null);
  const path = listing?.path ?? "";
  // The end of a long path says more than its start.
  useEffect(() => {
    if (parts.current) parts.current.scrollLeft = parts.current.scrollWidth;
  }, [path, typed]);

  if (typed !== null) {
    return (
      <form
        className="shrink-0 border-b px-1 py-0.5"
        onSubmit={(e) => {
          e.preventDefault();
          setTyped(null);
          onType(typed);
        }}
      >
        <Input
          autoFocus
          value={typed}
          onFocus={(e) => e.target.select()}
          onChange={(e) => setTyped(e.target.value)}
          onBlur={() => setTyped(null)}
          onKeyDown={(e) => e.key === "Escape" && setTyped(null)}
          aria-label={t("files.path")}
          placeholder={t("files.path_hint")}
          spellCheck={false}
          autoComplete="off"
          className="h-6 px-1.5 text-xs md:text-xs"
        />
      </form>
    );
  }
  const last = (listing?.crumbs.length ?? 0) - 1;
  return (
    <nav aria-label={t("files.path")} className="flex h-7 shrink-0 items-center border-b px-1 text-xs">
      <div
        ref={parts}
        onClick={(e) => !disabled && e.target === e.currentTarget && setTyped(path)}
        className="flex h-full min-w-0 flex-1 items-center overflow-x-auto [scrollbar-width:none]"
      >
        {listing?.crumbs.map((crumb, index) => (
          <Fragment key={crumb.path}>
            {index > 0 && <ChevronRight className="size-3 shrink-0 text-muted-foreground" />}
            <button
              type="button"
              disabled={disabled}
              aria-current={index === last ? "location" : undefined}
              onClick={() => onOpen(crumb.path)}
              className="shrink-0 rounded-sm px-1 py-0.5 outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/60 aria-[current]:font-medium"
            >
              {crumb.name ? shownName(crumb.name) : <Monitor className="size-3.5" aria-label={t("files.this_computer")} />}
            </button>
          </Fragment>
        ))}
      </div>
      <button
        type="button"
        data-edit-path
        disabled={disabled}
        title={t("files.type_path")}
        aria-label={t("files.type_path")}
        onClick={() => setTyped(path)}
        className="grid size-5 shrink-0 place-items-center rounded-sm text-muted-foreground outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/60 disabled:opacity-40"
      >
        <Pencil className="size-3" />
      </button>
    </nav>
  );
}
