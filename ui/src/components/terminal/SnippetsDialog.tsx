import { Pencil, Plus, Trash2 } from "lucide-react";
import { type FormEvent, type KeyboardEvent, useId, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import type { Snippet } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import {
  deleteSnippet,
  type EditedSnippet,
  hideSnippets,
  insertSnippet,
  saveSnippet,
  useSnippets,
} from "@/stores/snippets";

/** The saved commands: finds one and puts it into the terminal. */
export function SnippetsDialog() {
  const { t } = useI18n();
  const { shown, editing, pane } = useSnippets();
  return (
    <Dialog open={shown} onOpenChange={(open) => !open && hideSnippets()}>
      <DialogContent
        className="max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto sm:max-w-xl"
        onInteractOutside={(event) => editing && event.preventDefault()}
        // Esc leaves the form first, then the window.
        onEscapeKeyDown={(event) => {
          if (!editing) return;
          event.preventDefault();
          useSnippets.setState({ editing: null });
        }}
        onCloseAutoFocus={(event) => {
          if (!pane) return;
          event.preventDefault();
          // Not from the question about several lines.
          if (!document.querySelector('[role="alertdialog"]')) pane.view.focus();
        }}
      >
        <DialogHeader>
          <DialogTitle>
            {t(!editing ? "snippets.title" : editing.index === null ? "snippets.new_title" : "snippets.edit_title")}
          </DialogTitle>
          <DialogDescription>
            {t(editing ? "snippets.form_hint" : pane ? "snippets.hint" : "snippets.no_terminal")}
          </DialogDescription>
        </DialogHeader>
        {editing ? <SnippetForm initial={editing} /> : <SnippetList />}
      </DialogContent>
    </Dialog>
  );
}

function SnippetList() {
  const { t } = useI18n();
  const snippets = useSnippets((s) => s.snippets);
  const pane = useSnippets((s) => s.pane);
  const [search, setSearch] = useState("");
  const [chosen, setChosen] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  const found = snippets
    .map((snippet, index) => ({ snippet, index }))
    .filter(({ snippet }) => {
      const text = `${snippet.name}\n${snippet.text}`.toLowerCase();
      return words.every((word) => text.includes(word));
    })
    .sort((a, b) => a.snippet.name.localeCompare(b.snippet.name));
  const at = Math.min(chosen, found.length - 1);

  const choose = (next: number) => {
    setChosen(next);
    list.current?.children[next]?.scrollIntoView({ block: "nearest" });
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown") choose(Math.min(at + 1, found.length - 1));
    else if (event.key === "ArrowUp") choose(Math.max(at - 1, 0));
    else if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      if (found[at]) insertSnippet(found[at].snippet);
    } else return;
    event.preventDefault();
  };
  return (
    <>
      {snippets.length === 0 ? (
        <p className="rounded-md border border-dashed p-4 text-center text-sm text-muted-foreground">
          {t("snippets.none")}
        </p>
      ) : (
        <>
          <Input
            autoFocus
            spellCheck={false}
            autoComplete="off"
            placeholder={t("snippets.search")}
            aria-label={t("snippets.search")}
            value={search}
            onKeyDown={onKeyDown}
            onChange={(e) => {
              setSearch(e.target.value);
              setChosen(0);
            }}
          />
          {found.length === 0 && <p className="text-sm text-muted-foreground">{t("snippets.search_none")}</p>}
          {found.length > 0 && (
            <ul ref={list} className="max-h-80 divide-y overflow-auto rounded-md border">
              {found.map(({ snippet, index }, position) => (
                <Line
                  key={`${index} ${snippet.name}`}
                  snippet={snippet}
                  index={index}
                  chosen={position === at}
                  usable={pane !== null}
                />
              ))}
            </ul>
          )}
        </>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <Button
          variant="outline"
          className="mr-auto"
          autoFocus={snippets.length === 0}
          onClick={() => useSnippets.setState({ editing: { index: null, snippet: { name: "", text: "" } } })}
        >
          <Plus className="size-4" />
          {t("snippets.add")}
        </Button>
        <Button variant="ghost" onClick={hideSnippets}>
          {t("common.close")}
        </Button>
      </div>
    </>
  );
}

interface LineProps {
  snippet: Snippet;
  index: number;
  /** Enter takes this one. */
  chosen: boolean;
  usable: boolean;
}

function Line({ snippet, index, chosen, usable }: LineProps) {
  const { t, tf } = useI18n();
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { name, text } = snippet;
  const edit = tf("snippets.edit", { name });
  const remove = tf("snippets.delete", { name });
  return (
    <li className={cn("grid gap-1.5 p-1.5", chosen && "bg-accent")}>
      <div className="flex items-center gap-1">
        <button
          type="button"
          disabled={!usable}
          aria-label={tf("snippets.insert", { name })}
          title={text}
          onClick={() => insertSnippet(snippet)}
          className="min-w-0 flex-1 rounded-sm px-1.5 py-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/60 enabled:hover:bg-accent"
        >
          <span className="block truncate text-sm">{name}</span>
          <span className="block truncate font-mono text-xs text-muted-foreground">
            {text.split("\n").join(" ⏎ ")}
          </span>
        </button>
        <Button
          variant="ghost"
          size="icon"
          className="size-7"
          title={edit}
          aria-label={edit}
          onClick={() => useSnippets.setState({ editing: { index, snippet } })}
        >
          <Pencil className="size-4" />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          className="size-7"
          title={remove}
          aria-label={remove}
          onClick={() => setDeleting(true)}
        >
          <Trash2 className="size-4" />
        </Button>
      </div>
      {deleting && (
        <div role="alert" className="flex flex-wrap items-center justify-end gap-2 px-1.5 text-sm">
          <span className="mr-auto min-w-0 wrap-anywhere">{tf("snippets.delete_title", { name })}</span>
          <Button size="sm" variant="outline" autoFocus onClick={() => setDeleting(false)}>
            {t("common.cancel")}
          </Button>
          <Button size="sm" variant="destructive" onClick={() => void deleteSnippet(index).then(setError)}>
            {t("common.delete")}
          </Button>
        </div>
      )}
      {error && <p className="selectable px-1.5 text-xs wrap-anywhere text-destructive">{error}</p>}
    </li>
  );
}

function SnippetForm({ initial }: { initial: EditedSnippet }) {
  const { t } = useI18n();
  const id = useId();
  const [snippet, setSnippet] = useState(initial.snippet);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(await saveSnippet({ index: initial.index, snippet }));
    setBusy(false);
  };
  const plain = { spellCheck: false, autoComplete: "off", autoCapitalize: "off" };
  return (
    <form onSubmit={(event) => void save(event)} className="grid gap-3">
      <div className="grid gap-1.5">
        <Label htmlFor={`${id}-text`}>{t("snippets.text")}</Label>
        <textarea
          {...plain}
          id={`${id}-text`}
          autoFocus
          required
          rows={4}
          value={snippet.text}
          onChange={(e) => setSnippet({ ...snippet, text: e.target.value })}
          className="w-full resize-y rounded-md border border-input bg-transparent px-3 py-2 font-mono text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
        />
      </div>
      <div className="grid gap-1.5">
        <Label htmlFor={`${id}-name`}>{t("snippets.name")}</Label>
        <Input
          {...plain}
          id={`${id}-name`}
          placeholder={t("snippets.name_hint")}
          value={snippet.name}
          onChange={(e) => setSnippet({ ...snippet, name: e.target.value })}
        />
      </div>
      {error && (
        <p role="alert" className="selectable text-sm wrap-anywhere text-destructive">
          {error}
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <Button type="button" variant="ghost" onClick={() => useSnippets.setState({ editing: null })}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={busy || !snippet.text.trim()}>
          {t("common.save")}
        </Button>
      </div>
    </form>
  );
}
