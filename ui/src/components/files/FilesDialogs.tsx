import { CircleX, Loader2 } from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { api, type FileError, type Inside, type NewFile, type Progress, type Report } from "@/lib/api";
import { isFolder, modeText, shownName, sizeText } from "@/lib/files";
import { useI18n } from "@/lib/i18n";
import { change, changed, type FilesDialog, startJob, useFiles, type Work } from "@/stores/files";
import { useTerminals } from "@/stores/terminals";

type Of<K extends FilesDialog["kind"]> = Extract<FilesDialog, { kind: K }>;

const close = () => useFiles.setState({ dialog: null });

/** The questions about files. */
export function FilesDialogs() {
  const dialog = useFiles((s) => s.dialog);
  /** What the question was about gets the keyboard back. */
  const last = useRef<FilesDialog | null>(null);
  useEffect(() => {
    if (dialog) last.current = dialog;
  }, [dialog]);
  return (
    <Dialog open={dialog !== null} onOpenChange={(open) => !open && close()}>
      <DialogContent
        className="max-h-[calc(100%-2rem)] grid-cols-[minmax(0,1fr)] overflow-auto"
        // `autoFocus` would lose against a menu that is just closing.
        onOpenAutoFocus={(event) => {
          const first = (event.currentTarget as Element).querySelector<HTMLElement>("[data-first]");
          if (!first) return;
          event.preventDefault();
          first.focus();
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (last.current?.kind === "report") useTerminals.getState().panes[last.current.pane]?.view.focus();
          else if (last.current) document.getElementById(`${last.current.spot.panel}-list`)?.focus();
        }}
      >
        {dialog?.kind === "name" && <NewForm dialog={dialog} />}
        {dialog?.kind === "rename" && <RenameForm dialog={dialog} />}
        {dialog?.kind === "delete" && <DeleteForm dialog={dialog} />}
        {dialog?.kind === "mode" && <ModeForm dialog={dialog} />}
        {dialog?.kind === "move" && <MoveForm dialog={dialog} />}
        {dialog?.kind === "report" && <ReportHelp dialog={dialog} />}
      </DialogContent>
    </Dialog>
  );
}

const Buttons = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-wrap justify-end gap-2">{children}</div>
);

function Problem({ error }: { error: FileError }) {
  const { t } = useI18n();
  return (
    <div role="alert" className="selectable flex gap-2 text-sm wrap-anywhere">
      <CircleX className="size-5 shrink-0 text-destructive" />
      <div className="min-w-0">
        {t(error.key)}
        {error.detail && <p className="mt-1 font-mono text-xs text-muted-foreground">{shownName(error.detail)}</p>}
      </div>
    </div>
  );
}

function NewForm({ dialog: { spot, what } }: { dialog: Of<"name"> }) {
  const { t, tf } = useI18n();
  const id = useId();
  const [name, setName] = useState("");
  const [target, setTarget] = useState("");
  const [error, setError] = useState<FileError | null>(null);
  const [busy, setBusy] = useState(false);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    const made: NewFile = what === "link" ? { kind: "link", target } : { kind: what };
    const error = await change(spot, name, api.createFile(spot.disk, spot.folder, name, made));
    setBusy(false);
    setError(error);
    if (!error) close();
  };
  return (
    <form onSubmit={(e) => void save(e)} className="grid gap-4">
      <DialogHeader>
        <DialogTitle>{t(`files.new_${what}`)}</DialogTitle>
        <DialogDescription className="wrap-anywhere">{tf("files.in_folder", { path: shownName(spot.folder) })}</DialogDescription>
      </DialogHeader>
      <div className="grid gap-1.5">
        <Label htmlFor={`${id}-name`}>{t("files.name")}</Label>
        <Input id={`${id}-name`} data-first value={name} onChange={(e) => setName(e.target.value)} spellCheck={false} autoComplete="off" />
      </div>
      {what === "link" && (
        <div className="grid gap-1.5">
          <Label htmlFor={`${id}-target`}>{t("files.target")}</Label>
          <Input id={`${id}-target`} value={target} onChange={(e) => setTarget(e.target.value)} spellCheck={false} autoComplete="off" />
          <p className="text-xs text-muted-foreground">{t("files.target_hint")}</p>
        </div>
      )}
      {error && <Problem error={error} />}
      <Buttons>
        <Button type="button" variant="outline" onClick={close}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={busy || !name || (what === "link" && !target)}>
          {t("files.create")}
        </Button>
      </Buttons>
    </form>
  );
}

function MoveForm({ dialog: { spot, names, folder } }: { dialog: Of<"move"> }) {
  const { t, tf } = useI18n();
  const [error, setError] = useState<FileError | null>(null);
  const [busy, setBusy] = useState(false);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    const { disk } = spot;
    const work = api.folderIn(disk, spot.folder, folder).then((to) => api.moveFiles({ disk, folder: spot.folder, names }, to));
    const error = await change(spot, folder, work);
    setBusy(false);
    setError(error);
    // Those before the one that failed are moved.
    if (error) changed(spot);
    else close();
  };
  const to = shownName(folder);
  return (
    <form onSubmit={(e) => void save(e)} className="grid gap-4">
      <DialogHeader>
        <DialogTitle className="pr-6 leading-snug wrap-anywhere">
          {names.length === 1
            ? tf("files.move_one", { name: shownName(names[0]), folder: to })
            : tf("files.move_many", { count: names.length, folder: to })}
        </DialogTitle>
        <DialogDescription className="wrap-anywhere">{tf("files.in_folder", { path: shownName(spot.folder) })}</DialogDescription>
      </DialogHeader>
      {error && <Problem error={error} />}
      <Buttons>
        <Button type="button" variant="outline" onClick={close}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" data-first disabled={busy}>
          {t("files.move")}
        </Button>
      </Buttons>
    </form>
  );
}

function RenameForm({ dialog: { spot, entry } }: { dialog: Of<"rename"> }) {
  const { t } = useI18n();
  const [name, setName] = useState(entry.name);
  const [error, setError] = useState<FileError | null>(null);
  const [busy, setBusy] = useState(false);
  const [target, setTarget] = useState<string | null>(null);
  useEffect(() => {
    if (entry.kind !== "link") return;
    api.readLink(spot.disk, spot.folder, entry.name).then(setTarget, () => {});
  }, [spot, entry]);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (name === entry.name) return close();
    setBusy(true);
    const error = await change(spot, name, api.renameFile(spot.disk, spot.folder, entry.name, name));
    setBusy(false);
    setError(error);
    if (!error) close();
  };
  return (
    <form onSubmit={(e) => void save(e)} className="grid gap-4">
      <DialogHeader>
        <DialogTitle>{t("files.rename_title")}</DialogTitle>
        <DialogDescription className="wrap-anywhere">
          {shownName(entry.name)}
          {target !== null && ` → ${shownName(target)}`}
        </DialogDescription>
      </DialogHeader>
      <Input
        data-first
        aria-label={t("files.name")}
        value={name}
        // The part before the last dot is what usually changes.
        onFocus={({ target }) => {
          const dot = isFolder(entry) ? -1 : target.value.lastIndexOf(".");
          target.setSelectionRange(0, dot > 0 ? dot : target.value.length);
        }}
        onChange={(e) => setName(e.target.value)}
        spellCheck={false}
        autoComplete="off"
      />
      {error && <Problem error={error} />}
      <Buttons>
        <Button type="button" variant="outline" onClick={close}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" disabled={busy || !name}>
          {t("files.rename_do")}
        </Button>
      </Buttons>
    </form>
  );
}

const ZERO: Progress = { files: 0, folders: 0, bytes: 0, failed: 0 };

/** Long work of a dialog; it stops when the dialog closes. */
function useWork() {
  const [progress, setProgress] = useState(ZERO);
  const [result, setResult] = useState<Report | FileError | null>(null);
  const [running, setRunning] = useState(false);
  const work = useRef<Work | null>(null);
  useEffect(() => () => work.current?.stop(), []);
  const run = async (start: (onProgress: (progress: Progress) => void) => Work) => {
    work.current?.stop();
    const now = start((progress) => work.current === now && setProgress(progress));
    work.current = now;
    setProgress(ZERO);
    setResult(null);
    setRunning(true);
    const result = await now.done;
    if (work.current !== now) return null;
    setRunning(false);
    setResult(result);
    if ("done" in result) setProgress(result.done);
    return result;
  };
  return { progress, result, running, run, stop: () => work.current?.stop() };
}

/** What did not work, one by one. */
function Failures({ result }: { result: Report | FileError }) {
  const { t, tf } = useI18n();
  if ("key" in result) return <Problem error={result} />;
  const { done, failures, stopped } = result;
  return (
    <>
      {stopped && <p className="text-sm">{t("files.stopped")}</p>}
      {done.failed > 0 && (
        <div role="alert" className="grid gap-2 text-sm">
          <p className="flex gap-2">
            <CircleX className="size-5 shrink-0 text-destructive" />
            {tf("files.failed", { count: done.failed })}
          </p>
          <ul className="selectable max-h-48 overflow-auto rounded-md border p-2 text-xs">
            {failures.map(({ path, error }) => (
              <li key={path} title={error.detail} className="py-0.5 wrap-anywhere">
                <span className="font-medium">{shownName(path)}</span>
                <span className="text-muted-foreground"> {t(error.key)}</span>
              </li>
            ))}
            {done.failed > failures.length && <li>{tf("files.failed_more", { count: done.failed - failures.length })}</li>}
          </ul>
        </div>
      )}
    </>
  );
}

const isClean = (result: Report | FileError | null) => !!result && "done" in result && !result.stopped && result.done.failed === 0;

/** Names listed one by one. */
const LISTED = 8;

function DeleteForm({ dialog: { spot, entries, trash } }: { dialog: Of<"delete"> }) {
  const { t, tf, language } = useI18n();
  const count = useWork();
  const removal = useWork();
  const started = removal.running || removal.result !== null;
  const { run } = count;
  useEffect(() => {
    void run((onProgress) => startJob(spot, entries, api.measureFiles, onProgress));
    // Once, when the question opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const amount = ({ files, folders, bytes }: Progress) =>
    [
      files > 0 && tf("files.count_files", { count: files }),
      folders > 0 && tf("files.count_folders", { count: folders }),
      files > 0 && sizeText(bytes, language),
    ]
      .filter(Boolean)
      .join(", ");
  const remove = async () => {
    count.stop();
    const result = await removal.run((onProgress) => startJob(spot, entries, api.deleteFiles, onProgress));
    changed(spot);
    if (isClean(result)) close();
  };
  const unsure = count.result && (!("done" in count.result) || count.result.done.failed > 0);
  return (
    <>
      <DialogHeader>
        <DialogTitle className="wrap-anywhere">
          {entries.length === 1
            ? tf(trash ? "files.trash_one" : "files.delete_one", { name: shownName(entries[0].name) })
            : tf(trash ? "files.trash_many" : "files.delete_many", { count: entries.length })}
        </DialogTitle>
        <DialogDescription>{t(trash ? "files.trash_text" : "files.delete_text")}</DialogDescription>
      </DialogHeader>
      {started ? (
        <>
          {removal.running && (
            <p role="status" className="flex items-center gap-2 text-sm">
              <Loader2 className="size-4 animate-spin" />
              {t("files.deleting")} {!trash && amount(removal.progress)}
            </p>
          )}
          {removal.result && <Failures result={removal.result} />}
        </>
      ) : (
        <div className="grid gap-2 text-sm">
          {entries.length > 1 && (
            <ul className="rounded-md border p-2 text-xs">
              {entries.slice(0, LISTED).map(({ name }) => (
                <li key={name} className="truncate">
                  {shownName(name)}
                </li>
              ))}
              {entries.length > LISTED && <li>{tf("files.more_names", { count: entries.length - LISTED })}</li>}
            </ul>
          )}
          <p role="status" className="flex items-center gap-2">
            {count.running && <Loader2 className="size-4 animate-spin" />}
            {tf(count.running ? "files.counting" : "files.together", { amount: amount(count.progress) || "0" })}
          </p>
          {unsure && <p className="text-muted-foreground">{t("files.count_unsure")}</p>}
        </div>
      )}
      <Buttons>
        {removal.running ? (
          !trash && (
            <Button variant="outline" onClick={removal.stop}>
              {t("files.stop")}
            </Button>
          )
        ) : (
          <Button variant="outline" data-first onClick={close}>
            {t(started ? "common.close" : "common.cancel")}
          </Button>
        )}
        {!started && (
          <Button variant="destructive" onClick={() => void remove()}>
            {t(trash ? "files.trash_do" : "common.delete")}
          </Button>
        )}
      </Buttons>
    </>
  );
}

const WHO = ["owner", "group", "others"] as const;
const WHAT = [
  ["read", 4],
  ["write", 2],
  ["run", 1],
] as const;
const SPECIAL = [
  ["setuid", 0o4000],
  ["setgid", 0o2000],
  ["sticky", 0o1000],
] as const;

function ModeForm({ dialog: { spot, entries } }: { dialog: Of<"mode"> }) {
  const { t, tf } = useI18n();
  const id = useId();
  const first = entries[0]?.mode ?? 0o644;
  const [octal, setOctal] = useState(first.toString(8).padStart(3, "0"));
  const [inside, setInside] = useState<Inside>("nothing");
  const work = useWork();
  const valid = /^[0-7]{3,4}$/.test(octal);
  const mode = valid ? parseInt(octal, 8) : 0;
  const folders = entries.some((entry) => entry.kind === "folder");
  const mixed = entries.some((entry) => entry.mode !== first);
  const set = (bit: number, on: boolean) => setOctal((on ? mode | bit : mode & ~bit).toString(8).padStart(3, "0"));
  const save = async (event: FormEvent) => {
    event.preventDefault();
    const change = (job: number, ...rest: Parameters<typeof api.measureFiles> extends [number, ...infer R] ? R : never) =>
      api.changeMode(job, rest[0], mode, inside, rest[1]);
    const result = await work.run((onProgress) => startJob(spot, entries, change, onProgress));
    changed(spot);
    if (isClean(result)) close();
  };
  const box = (label: string, bit: number, name?: string) => (
    <label className="flex items-center gap-2">
      <Checkbox disabled={!valid} checked={(mode & bit) !== 0} onCheckedChange={(on) => set(bit, on === true)} aria-label={name} />
      {label}
    </label>
  );
  return (
    <form onSubmit={(e) => void save(e)} className="grid gap-4">
      <DialogHeader>
        <DialogTitle>{t("files.mode_title")}</DialogTitle>
        <DialogDescription className="wrap-anywhere">
          {entries.length === 1 ? shownName(entries[0].name) : tf("files.chosen", { count: entries.length })}
          {mixed && ` ${t("files.mode_mixed")}`}
        </DialogDescription>
      </DialogHeader>
      <div className="grid grid-cols-[repeat(3,minmax(0,1fr))] gap-3 text-xs">
        {WHO.map((who, index) => (
          <fieldset key={who} className="grid gap-1.5">
            <legend className="mb-1.5 font-medium">{t(`files.mode_${who}`)}</legend>
            {WHAT.map(([what, bit]) => (
              <div key={what}>
                {box(t(`files.mode_${what}`), bit << (6 - 3 * index), `${t(`files.mode_${who}`)}: ${t(`files.mode_${what}`)}`)}
              </div>
            ))}
          </fieldset>
        ))}
      </div>
      <details className="text-xs" open={(first & 0o7000) !== 0}>
        <summary className="cursor-default text-muted-foreground">{t("files.mode_special")}</summary>
        <div className="mt-2 grid gap-1.5">
          {SPECIAL.map(([name, bit]) => (
            <div key={name}>{box(t(`files.mode_${name}`), bit)}</div>
          ))}
        </div>
      </details>
      <div className="flex items-center gap-2">
        <Label htmlFor={`${id}-octal`}>{t("files.mode_number")}</Label>
        <Input
          id={`${id}-octal`}
          data-first
          value={octal}
          onFocus={(e) => e.target.select()}
          onChange={(e) => setOctal(e.target.value.trim())}
          aria-invalid={!valid}
          inputMode="numeric"
          maxLength={4}
          className="h-8 w-20 font-mono"
        />
        <span className="font-mono text-xs text-muted-foreground">{valid && modeText(mode)}</span>
      </div>
      {folders && (
        <div className="grid gap-1.5">
          <Label htmlFor={`${id}-inside`}>{t("files.inside")}</Label>
          <Select value={inside} onValueChange={(value) => setInside(value as Inside)}>
            <SelectTrigger id={`${id}-inside`} className="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {(["nothing", "everything", "files", "folders"] as const).map((value) => (
                <SelectItem key={value} value={value}>
                  {t(`files.inside_${value}`)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <p className="text-xs text-muted-foreground">{t("files.inside_hint")}</p>
        </div>
      )}
      {work.running && (
        <p role="status" className="flex items-center gap-2 text-sm">
          <Loader2 className="size-4 animate-spin" />
          {tf("files.changing", { count: work.progress.files + work.progress.folders })}
        </p>
      )}
      {work.result && <Failures result={work.result} />}
      <Buttons>
        <Button type="button" variant="outline" onClick={work.running ? work.stop : close}>
          {t(work.running ? "files.stop" : work.result ? "common.close" : "common.cancel")}
        </Button>
        <Button type="submit" disabled={!valid || work.running}>
          {t("files.mode_do")}
        </Button>
      </Buttons>
    </form>
  );
}

/** Makes bash or zsh tell its folder before every prompt. */
const REPORT_LINE =
  "__sl_cwd() { printf '\\033]7;file://%s%s\\033\\\\' \"${HOSTNAME:-$HOST}\" \"${PWD//\\%/%25}\"; }; " +
  'if [ -n "$ZSH_VERSION" ]; then precmd_functions+=(__sl_cwd); else PROMPT_COMMAND="__sl_cwd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"; fi';

function ReportHelp({ dialog: { pane } }: { dialog: Of<"report"> }) {
  const { t } = useI18n();
  const view = useTerminals((s) => s.panes[pane]?.view);
  const [copied, setCopied] = useState(false);
  return (
    <>
      <DialogHeader>
        <DialogTitle>{t("files.report_title")}</DialogTitle>
        <DialogDescription>{t("files.report_text")}</DialogDescription>
      </DialogHeader>
      <pre className="selectable rounded-md border bg-muted p-2 font-mono text-xs break-all whitespace-pre-wrap">{REPORT_LINE}</pre>
      <p className="text-xs text-muted-foreground">{t("files.report_note")}</p>
      <Buttons>
        <Button variant="outline" onClick={() => void api.writeClipboard(REPORT_LINE).then(() => setCopied(true), () => {})}>
          {t(copied ? "log.copied" : "log.copy")}
        </Button>
        <Button
          variant="outline"
          disabled={!view}
          onClick={() => {
            close();
            // After the dialog gave the keyboard back.
            window.setTimeout(() => view?.insert(REPORT_LINE));
          }}
        >
          {t("files.report_type")}
        </Button>
        <Button data-first onClick={close}>
          {t("common.close")}
        </Button>
      </Buttons>
    </>
  );
}
