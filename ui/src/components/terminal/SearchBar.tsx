import { CaseSensitive, ChevronDown, ChevronUp, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { Input } from "@/components/ui/input";
import { useI18n } from "@/lib/i18n";
import type { TerminalView } from "@/lib/terminal";
import { cn } from "@/lib/utils";
import { useTerminals } from "@/stores/terminals";

/** Colours of the matches; good on dark and light. */
const decorations = {
  matchBackground: "#7a6a2f",
  activeMatchBackground: "#c77f1a",
  matchOverviewRuler: "#b59b3a",
  activeMatchColorOverviewRuler: "#c77f1a",
};

/** Finds text in a terminal. Enter goes to the match above, as the newest
 *  output is at the bottom, and Shift+Enter to the one below. */
export function SearchBar({ view }: { view: TerminalView }) {
  const { t, tf } = useI18n();
  const [text, setText] = useState("");
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [found, setFound] = useState({ index: -1, count: 0 });
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    input.current?.focus();
    const listening = view.search.onDidChangeResults(({ resultIndex, resultCount }) =>
      setFound({ index: resultIndex, count: resultCount }),
    );
    return () => {
      listening.dispose();
      view.search.clearDecorations();
    };
  }, [view]);

  const find = (value: string, matchCase: boolean, step: "previous" | "next", incremental = false) => {
    if (!value) return view.search.clearDecorations();
    const options = { caseSensitive: matchCase, decorations, incremental };
    if (step === "next") view.search.findNext(value, options);
    else view.search.findPrevious(value, options);
  };
  const close = () => {
    useTerminals.setState({ searching: null });
    view.term.clearSelection();
    view.focus();
  };
  const button = (label: string, onClick: () => void, icon: ReactNode, pressed?: boolean) => (
    <button
      type="button"
      title={t(label)}
      aria-label={t(label)}
      aria-pressed={pressed}
      onClick={onClick}
      className={cn("grid size-6 shrink-0 place-items-center rounded-sm hover:bg-accent", pressed && "bg-accent text-primary")}
    >
      {icon}
    </button>
  );

  return (
    <div role="search" className="flex shrink-0 items-center gap-1 border-b bg-sidebar px-2 py-1">
      <Input
        ref={input}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          find(e.target.value, caseSensitive, "previous", true);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") find(text, caseSensitive, e.shiftKey ? "next" : "previous");
          else if (e.key === "Escape") close();
          else return;
          e.preventDefault();
        }}
        placeholder={t("terminal.search_text")}
        aria-label={t("terminal.search_text")}
        spellCheck={false}
        className="h-6 max-w-64 min-w-0 flex-1 text-xs md:text-xs"
      />
      {button(
        "terminal.search_case",
        () => {
          setCaseSensitive(!caseSensitive);
          find(text, !caseSensitive, "previous", true);
        },
        <CaseSensitive className="size-4" />,
        caseSensitive,
      )}
      {button("terminal.search_previous", () => find(text, caseSensitive, "previous"), <ChevronUp className="size-4" />)}
      {button("terminal.search_next", () => find(text, caseSensitive, "next"), <ChevronDown className="size-4" />)}
      <span role="status" className="min-w-0 truncate px-1 text-xs text-muted-foreground tabular-nums">
        {text &&
          (found.count === 0
            ? t("terminal.search_none")
            : tf("terminal.search_count", { index: found.index + 1 || "…", count: found.count }))}
      </span>
      <span className="ml-auto" />
      {button("common.close", close, <X className="size-4" />)}
    </div>
  );
}
