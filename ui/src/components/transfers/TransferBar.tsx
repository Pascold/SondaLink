import { ChevronDown, ChevronUp, CircleHelp, CircleX, Pause, Play } from "lucide-react";

import { sizeText, timeText } from "@/lib/files";
import { useI18n } from "@/lib/i18n";
import { useKeysLabels, withKeys } from "@/lib/keymap";
import { pauseTransfers, toggleTransfers, useTransfers } from "@/stores/transfers";

const TOOL =
  "flex h-5 shrink-0 items-center gap-1 rounded-sm px-1.5 outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/60 [&_svg]:size-3.5";

/** The queue in one line: how far everything is. */
export function TransferBar({ open }: { open: boolean }) {
  const { t, tf, language } = useI18n();
  const keys = useKeysLabels();
  const { queued, failed, paused, question, totals, speed, connecting, moving, problems } = useTransfers(
    (s) => s.summary,
  );
  const part =
    totals.bytes > 0 ? totals.bytesDone / totals.bytes : totals.files > 0 ? totals.filesDone / totals.files : 0;
  const Chevron = open ? ChevronDown : ChevronUp;
  const state = paused
    ? t("transfers.paused")
    : moving.length > 0
      ? `${sizeText(speed, language)}/s`
      : problems.length > 0
        ? t("transfers.waiting")
        : t(connecting ? "transfers.connecting" : "transfers.waiting");
  const left = !paused && moving.length > 0 && speed > 0 ? timeText((totals.bytes - totals.bytesDone) / speed) : "";
  return (
    <section
      aria-label={t("transfers.title")}
      className="@container flex h-7 shrink-0 items-center gap-2 border-t bg-sidebar px-1.5 text-xs text-muted-foreground"
    >
      <button
        type="button"
        aria-expanded={open}
        onClick={toggleTransfers}
        title={withKeys(t(open ? "transfers.hide" : "transfers.show"), keys("transfers.toggle"))}
        className={`${TOOL} text-foreground`}
      >
        <Chevron />
        {t("transfers.title")}
      </button>
      {queued > 0 && (
        <>
          <button type="button" onClick={() => pauseTransfers(!paused)} className={`${TOOL} text-foreground`}>
            {paused ? <Play /> : <Pause />}
            {t(paused ? "transfers.resume" : "transfers.pause")}
          </button>
          <div
            role="progressbar"
            aria-label={t("transfers.title")}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.floor(part * 100)}
            className="h-1.5 min-w-8 flex-1 overflow-hidden rounded-full bg-muted"
          >
            <div className="h-full origin-left bg-primary" style={{ transform: `scaleX(${Math.min(1, part)})` }} />
          </div>
          <span className="hidden shrink-0 tabular-nums @xl:inline">
            {tf("transfers.files_of", {
              done: totals.filesDone.toLocaleString(language),
              count: totals.files.toLocaleString(language),
            })}
          </span>
          <span className="hidden shrink-0 tabular-nums @md:inline">
            {sizeText(totals.bytesDone, language)} / {sizeText(totals.bytes, language)}
          </span>
          <span className="shrink-0 tabular-nums">{state}</span>
          {left && <span className="shrink-0 tabular-nums">{tf("transfers.left", { time: left })}</span>}
        </>
      )}
      {queued === 0 && (
        <span className="flex-1 truncate">{t(failed > 0 ? "transfers.all_tried" : "transfers.nothing")}</span>
      )}
      {question && (
        <button
          type="button"
          onClick={() => useTransfers.setState({ asking: true, answered: null })}
          className={`${TOOL} bg-warning/20 text-foreground`}
        >
          <CircleHelp />
          {t("transfers.answer")}
        </button>
      )}
      {failed > 0 && (
        <button
          type="button"
          onClick={() => {
            useTransfers.setState({ tab: "failed" });
            if (!open) toggleTransfers();
          }}
          className={`${TOOL} text-destructive`}
        >
          <CircleX />
          {tf("transfers.failed_count", { count: failed })}
        </button>
      )}
    </section>
  );
}
