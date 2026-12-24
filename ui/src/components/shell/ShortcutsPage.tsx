import { RotateCcw, Search } from "lucide-react";
import { type KeyboardEvent, useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useI18n } from "@/lib/i18n";
import {
  type CommandId,
  commandLabelKey,
  COMMANDS,
  commandWithKeys,
  DEFAULT_KEYMAP,
  eventKeys,
  isReserved,
  type Keymap,
  keysLabel,
  stopsTyping,
} from "@/lib/keymap";
import { cn } from "@/lib/utils";

interface Props {
  keymap: Keymap;
  onChange: (keymap: Keymap) => void;
  /** True while a shortcut waits for its keys: Esc then stops it, not the
   *  window. */
  onRecording: (recording: boolean) => void;
}

/** What a message above the list says; a command is named by its id, so it
 *  follows the language. */
type Message = { key: string; keys: string; command?: CommandId } | null;

/** The keyboard shortcuts of the settings window: every command, its keys
 *  and a way to change them. */
export function ShortcutsPage({ keymap, onChange, onRecording }: Props) {
  const { t, tf } = useI18n();
  const [recording, setRecording] = useState<CommandId | null>(null);
  const [search, setSearch] = useState("");
  const [message, setMessage] = useState<Message>(null);
  useEffect(() => {
    onRecording(recording !== null);
    return () => onRecording(false);
  });

  const assign = (id: CommandId, keys: string) => {
    const next = { ...keymap, [id]: keys };
    const other = commandWithKeys(keymap, keys, id);
    if (other) next[other] = "";
    setMessage(other && { key: "shortcuts.taken", keys, command: other });
    onChange(next);
  };

  const onKey = (id: CommandId, event: KeyboardEvent) => {
    if (recording !== id) return;
    event.preventDefault();
    event.stopPropagation();
    const keys = eventKeys(event.nativeEvent);
    if (!keys) return;
    if (keys !== "escape" && keys !== "backspace" && keys !== "delete") {
      if (isReserved(keys)) return setMessage({ key: "shortcuts.reserved", keys });
      if (stopsTyping(keys)) return setMessage({ key: "shortcuts.needs_modifier", keys });
    }
    setRecording(null);
    setMessage(null);
    if (keys !== "escape") assign(id, keys === "backspace" || keys === "delete" ? "" : keys);
  };

  const needle = search.trim().toLowerCase();
  const shown = COMMANDS.filter(({ id }) =>
    `${t(commandLabelKey(id))} ${keysLabel(keymap[id])}`.toLowerCase().includes(needle),
  );
  const changed = COMMANDS.some(({ id, keys }) => keymap[id] !== keys);

  return (
    <div className="flex min-h-0 flex-col gap-3">
      <p className="text-xs text-muted-foreground">{t("shortcuts.text")}</p>
      <div className="flex items-center gap-2">
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("shortcuts.search")}
            aria-label={t("shortcuts.search")}
            className="h-8 pl-7"
          />
        </div>
        <Button
          size="sm"
          variant="outline"
          className="h-8 gap-1.5"
          disabled={!changed}
          onClick={() => {
            setMessage(null);
            onChange({ ...DEFAULT_KEYMAP });
          }}
        >
          <RotateCcw className="size-3.5" />
          {t("shortcuts.reset_all")}
        </Button>
      </div>
      {message && (
        <p role="status" className={cn("text-xs", message.command ? "text-muted-foreground" : "text-destructive")}>
          {tf(message.key, {
            keys: keysLabel(message.keys),
            command: message.command ? t(commandLabelKey(message.command)) : "",
          })}
        </p>
      )}
      <div>
        {shown.map(({ id, keys: standard }) => {
          const keys = keymap[id];
          const isChanged = keys !== standard;
          const waiting = recording === id;
          const name = t(commandLabelKey(id));
          const reset = `${t("shortcuts.reset")}: ${keysLabel(standard) || t("shortcuts.none")}`;
          return (
            <div key={id} className="flex h-8 items-center gap-2 rounded-sm px-1 text-sm hover:bg-accent/40">
              <span className="min-w-0 flex-1 truncate">{name}</span>
              {isChanged && <span className="text-[11px] text-primary">{t("shortcuts.changed")}</span>}
              <button
                type="button"
                aria-label={`${name}: ${keysLabel(keys) || t("shortcuts.none")}`}
                onClick={() => {
                  setMessage(null);
                  setRecording(waiting ? null : id);
                }}
                onKeyDown={(e) => onKey(id, e)}
                onBlur={() => waiting && setRecording(null)}
                className={cn(
                  "h-6 min-w-32 rounded border px-2 font-mono text-[11px]",
                  waiting && "border-primary bg-primary/10 text-foreground",
                  !waiting && keys && "bg-muted text-foreground/80 hover:border-foreground/40",
                  !waiting && !keys && "border-dashed text-muted-foreground hover:border-foreground/40",
                )}
              >
                {waiting ? t("shortcuts.press") : keysLabel(keys) || t("shortcuts.none")}
              </button>
              <button
                type="button"
                title={reset}
                aria-label={reset}
                disabled={!isChanged}
                onClick={() => assign(id, standard)}
                className="grid size-6 place-items-center rounded-sm text-muted-foreground hover:bg-accent hover:text-foreground disabled:invisible"
              >
                <RotateCcw className="size-3.5" />
              </button>
            </div>
          );
        })}
        {shown.length === 0 && <p className="px-1 text-sm text-muted-foreground">{t("shortcuts.search_none")}</p>}
        {!needle && (
          <section className="mt-3">
            <h3 className="mb-1 text-xs font-medium text-muted-foreground">{t("shortcuts.fixed")}</h3>
            {[
              [t("shortcuts.fixed_tabs"), `${keysLabel("mod+1")} … ${keysLabel("mod+8")}, ${keysLabel("mod+9")}`],
              [t("shortcuts.fixed_text"), ["mod+c", "mod+x", "mod+v", "mod+z"].map(keysLabel).join(", ")],
            ].map(([name, keys]) => (
              <div key={name} className="flex min-h-8 items-center gap-2 px-1 text-sm text-muted-foreground">
                <span className="min-w-0 flex-1">{name}</span>
                <span className="font-mono text-[11px]">{keys}</span>
              </div>
            ))}
          </section>
        )}
      </div>
    </div>
  );
}
