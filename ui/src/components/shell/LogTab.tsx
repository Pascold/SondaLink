import { Check, Copy, FolderOpen } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { api, type LogReply } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { openOutside, useApp } from "@/stores/app";

/** How often the shown log is read again, in milliseconds. */
const REFRESH = 2000;

/** The end of the program log, kept up to date while it is shown. */
export function LogTab() {
  const { t, tf } = useI18n();
  const [log, setLog] = useState<LogReply | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  /** The view follows new lines until the user scrolls up. */
  const follow = useRef(true);

  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const read = async () => {
      try {
        const next = await api.readLog();
        if (!live) return;
        setFailed(null);
        // The same text keeps the selection of the user.
        setLog((before) => (before?.text === next.text ? before : next));
      } catch (error) {
        if (live) setFailed(String(error));
      }
      if (live) timer = setTimeout(read, REFRESH);
    };
    void read();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, []);

  useEffect(() => {
    if (box.current && follow.current) box.current.scrollTop = box.current.scrollHeight;
  }, [log]);

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(timer);
  }, [copied]);

  const copy = () =>
    navigator.clipboard.writeText(log?.text ?? "").then(
      () => setCopied(true),
      (error) => useApp.setState({ notice: { key: "log.copy_failed", args: { error: String(error) } } }),
    );

  return (
    <div className="flex h-full flex-col">
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b px-3 py-2">
        <p className="min-w-48 flex-1 text-xs text-muted-foreground">
          {t("log.hint")} {log?.cut && t("log.cut")}
        </p>
        <Button size="sm" variant="outline" className="h-7 gap-1.5" disabled={!log?.text} onClick={copy}>
          {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
          {t(copied ? "log.copied" : "log.copy")}
        </Button>
        <Button size="sm" variant="outline" className="h-7 gap-1.5" onClick={() => openOutside("log")}>
          <FolderOpen className="size-3.5" />
          {t("log.folder")}
        </Button>
      </div>
      {failed && (
        <p role="alert" className="selectable px-3 pt-2 text-destructive">
          {tf("log.unreadable", { error: failed })}
        </p>
      )}
      <div
        ref={box}
        tabIndex={0}
        className="min-h-0 flex-1 overflow-auto p-3 outline-none focus-visible:inset-ring-2 focus-visible:inset-ring-ring/60"
        onScroll={({ currentTarget: at }) => {
          follow.current = at.scrollHeight - at.scrollTop - at.clientHeight < 24;
        }}
      >
        {log && (
          <pre className="selectable font-mono text-xs leading-relaxed break-words whitespace-pre-wrap">
            {log.text || t("log.empty")}
          </pre>
        )}
      </div>
    </div>
  );
}
