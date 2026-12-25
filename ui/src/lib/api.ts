// Typed calls into the Rust side. The web view never touches the network
// or the disk itself: everything goes through these commands.
import { type Channel, invoke } from "@tauri-apps/api/core";

export type Language = "en" | "pl";
export type Theme = "dark" | "light" | "system";

export interface Settings {
  /** `null` follows the system language. */
  language: Language | null;
  theme: Theme;
  /** Keyboard shortcuts changed from their defaults, by command id; ""
   *  for none (see `lib/keymap.ts`). */
  shortcuts: Record<string, string>;
  terminal: TerminalSettings;
  transfers: TransferSettings;
}

export interface TransferSettings {
  /** Connections at once, for all servers together. */
  connections: number;
  /** In KB a second; 0 for none. */
  uploadLimit: number;
  downloadLimit: number;
}

export type Scheme = "auto" | "dark" | "light" | "contrast" | "warm";

export interface TerminalSettings {
  /** "" for the usual one. */
  font: string;
  /** In pixels. */
  fontSize: number;
  scheme: Scheme;
  /** Lines kept above the screen. */
  scrollback: number;
  /** Programs on the server may write to the clipboard. */
  serverClipboard: boolean;
}

export interface AppInfo {
  name: string;
  version: string;
  author: string;
  repositoryUrl: string;
}

export interface TextsReply {
  language: Language;
  texts: Record<string, string>;
}

/** A status bar message: a text key and its placeholders. */
export interface Notice {
  key: string;
  args: Record<string, string>;
}

export interface Startup {
  app: AppInfo;
  settings: Settings;
  texts: TextsReply;
  /** `null` when settings are not saved. */
  dataFolder: string | null;
  notice: Notice | null;
}

export interface LogReply {
  text: string;
  /** The file has more before this. */
  cut: boolean;
}

/** What opens outside of the window: a page in the browser, or the log
 *  file in the file manager. */
export type Outside = "repository" | "issues" | "log";

/** How a server is logged in to. */
export type Auth = "password" | "key" | "agent" | "interactive";

/** A saved server. Its password never comes here; `savePassword` tells
 *  that there is one. */
/** FTP with TLS from the login on, from the first byte on, or without. */
export type Protocol = "ssh" | "ftps" | "ftps-implicit" | "ftp";
export type Charset = "utf8" | "windows-1250" | "iso-8859-2";

export interface Session {
  /** "" until it is saved. */
  id: string;
  name: string;
  /** "" for none. */
  folder: string;
  protocol: Protocol;
  host: string;
  port: number;
  user: string;
  auth: Auth;
  keyFile: string;
  savePassword: boolean;
  /** Of file names on an FTP server. */
  charset: Charset;
  /** Folders of the server the user comes back to. */
  bookmarks: string[];
}

export interface SessionForm {
  session: Session;
  /** As typed. */
  port: string;
  /** "" leaves the saved one. */
  password: string;
}

export type FormError =
  /** Text keys of the wrong fields. */
  { kind: "invalid"; problems: string[] } | { kind: "failed"; message: string };

export interface SavedSessions {
  sessions: Session[];
  /** The password store did not follow: a translated message. */
  warning: string | null;
}

export interface Imported {
  added: number;
  sessions: Session[];
  settings: Settings;
}

export interface HostKey {
  algorithm: string;
  fingerprint: string;
}

/** What a connection asks the user. */
export type Question =
  | { kind: "hostKey"; host: string; port: number; key: HostKey }
  | {
      kind: "certificate";
      host: string;
      port: number;
      key: HostKey;
      /** A text key. */
      reason: string;
      detail: string;
      changed: boolean;
    }
  | {
      kind: "password";
      user: string;
      host: string;
      /** Nothing encrypts it on its way. */
      plain: boolean;
      again: boolean;
      canRemember: boolean;
      remember: boolean;
    }
  | { kind: "passphrase"; file: string; again: boolean; canRemember: boolean; remember: boolean }
  | {
      kind: "interactive";
      host: string;
      name: string;
      instructions: string;
      prompts: { text: string; echo: boolean }[];
    };

export interface Answer {
  /** One for each field; none trusts a host key or a certificate. */
  values: string[];
  remember: boolean;
}

export interface ServerInfo {
  software: string;
  /** Or its certificate; `null` without encryption. */
  hostKey: HostKey | null;
}

export interface ConnectError {
  /** The text key of what happened, and its placeholders. */
  key: string;
  args: Record<string, string>;
  /** The raw message. */
  detail: string;
  cancelled: boolean;
  changedKey: { known: HostKey; shown: HostKey } | null;
}

/** The events of the worker (see `worker.rs` of the core). */
export type WorkerEvent =
  | { event: "step"; request: number; step: "connecting" | "loggingIn" }
  | { event: "asked"; request: number; id: number; question: Question }
  | {
      event: "connected";
      request: number;
      session: string;
      result: { Ok: ServerInfo } | { Err: ConnectError };
      remembered: boolean;
    }
  /** An open terminal ended by itself, or files lost their connection. */
  | { event: "closed"; request: number; ended: Ended }
  | ({ event: "transfers" } & Summary);

/** How a terminal ended. */
export type Ended = { kind: "exited"; status: number | null } | { kind: "lost"; error: ConnectError };

/** What a terminal or a file panel connects to. */
export type Place =
  | { kind: "saved"; id: string }
  /** Not saved; the password is "" if none was typed. */
  | { kind: "unsaved"; session: Session; password: string }
  /** The connection of another terminal or file panel. */
  | { kind: "beside"; request: number };

export interface TerminalSize {
  cols: number;
  rows: number;
}

/** Whose files: those of this computer, or those a request opened. */
export type Disk = { kind: "local" } | { kind: "remote"; request: number };

/** Something in a folder. Names are opaque: characters at the very end of
 *  Unicode stand for bytes that are no text. Show them with `shownName`. */
export interface Entry {
  name: string;
  kind: "file" | "folder" | "link" | "other";
  size: number | null;
  /** Seconds since 1970. */
  modified: number | null;
  /** Permissions as chmod takes them. */
  mode: number | null;
  hidden: boolean;
  /** A link that leads to a folder. */
  toFolder: boolean;
}

export interface Listing {
  path: string;
  /** The folders on the way, the listed one last. The first one on Windows
   *  has no name: it lists the drives. */
  crumbs: { name: string; path: string }[];
  entries: Entry[];
  capabilities: { chmod: boolean; symlink: boolean; trash: boolean };
}

/** A folder to open, seen from another. */
export type Goal =
  | { kind: "same" }
  | { kind: "child"; name: string }
  /** As typed; "" is the home folder. */
  | { kind: "typed"; text: string };

export interface FileError {
  /** The text key of what happened. */
  key: string;
  /** The raw message. */
  detail: string;
  /** The connection is gone. */
  closed: boolean;
}

export type NewFile = { kind: "folder" } | { kind: "file" } | { kind: "link"; target: string };

/** Files of one folder. */
export interface Chosen {
  disk: Disk;
  folder: string;
  names: string[];
}

export interface Progress {
  files: number;
  folders: number;
  bytes: number;
  failed: number;
}

export interface Report {
  done: Progress;
  /** The first ones. */
  failures: { path: string; error: FileError }[];
  stopped: boolean;
}

export type Direction = "upload" | "download";
export type QueueTab = "queued" | "failed" | "done";

export interface Moving {
  id: number;
  done: number;
  /** Bytes a second. */
  speed: number;
}

export interface Meta {
  kind: Entry["kind"];
  size: number | null;
  modified: number | null;
}

/** A file whose name is taken in the target folder. */
export interface Taken {
  id: number;
  direction: Direction;
  name: string;
  /** The folder. */
  to: string;
  source: Meta;
  target: Meta;
  /** Others of the same batch that wait for an answer. */
  more: number;
}

export type Decision = "overwrite" | "ifNewer" | "ifSizeDiffers" | "resume" | "keepBoth" | "skip";

/** Everything about the queue but its lines. */
export interface Summary {
  /** The lines changed if this did. */
  version: number;
  paused: boolean;
  /** Another SondaLink keeps the queue; this one is forgotten at the end. */
  unsaved: boolean;
  queued: number;
  asking: number;
  failed: number;
  done: number;
  connections: number;
  connecting: boolean;
  totals: { files: number; filesDone: number; bytes: number; bytesDone: number };
  speed: number;
  moving: Moving[];
  question: Taken | null;
  /** `againIn` is in seconds, `null` if the user has to start it. */
  problems: { server: string; error: ConnectError; againIn: number | null }[];
  /** Folders with new files. */
  touched: { direction: Direction; folder: string }[];
}

/** A line of the queue. */
export interface QueueRow {
  id: number;
  direction: Direction;
  name: string;
  from: string;
  to: string;
  server: string;
  folder: boolean;
  size: number | null;
  state: "waiting" | "held" | "running" | "asking" | "failed" | "done" | "skipped";
  error: FileError | null;
  /** How far it got before. */
  done: number;
}

export type Change =
  { kind: "remove" | "hold" | "release" | "retry" } | { kind: "move"; to: "first" | "up" | "down" | "last" };

/** What else gets new permissions. */
export type Inside = "nothing" | "everything" | "files" | "folders";

export const api = {
  startup: () => invoke<Startup>("startup"),
  texts: (language: Language | null) => invoke<TextsReply>("texts", { language }),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  openOutside: (target: Outside) => invoke<void>("open_outside", { target }),
  readLog: () => invoke<LogReply>("read_log"),
  logError: (message: string) => invoke<void>("log_error", { message }),
  sessions: () => invoke<Session[]>("sessions"),
  saveSession: (form: SessionForm) => invoke<SavedSessions>("save_session", { form }),
  deleteSession: (id: string) => invoke<SavedSessions>("delete_session", { id }),
  testForm: (request: number, form: SessionForm) => invoke<void>("test_form", { request, form }),
  /** False if there is no such session any more. */
  testSession: (request: number, id: string) => invoke<boolean>("test_session", { request, id }),
  answer: (id: number, answer: Answer | null) => invoke<void>("answer", { id, answer }),
  cancel: (request: number) => invoke<void>("cancel", { request }),
  forgetHostKey: (host: string, port: number) => invoke<void>("forget_host_key", { host, port }),
  /** `null` when the user cancelled, also below. */
  pickKeyFile: () => invoke<string | null>("pick_key_file"),
  exportConfig: () => invoke<string | null>("export_config"),
  importConfig: () => invoke<Imported | null>("import_config"),
  readAddress: (address: string) =>
    invoke<{ session: Session; password: string; files: boolean; folder: string }>("read_address", { address }),
  openTerminal: (request: number, place: Place, size: TerminalSize, output: Channel<ArrayBuffer>) =>
    invoke<void>("open_terminal", { request, place, size, output }),
  /** `binary` data has one byte in each character. */
  terminalInput: (request: number, data: string, binary: boolean) =>
    invoke<void>("terminal_input", { request, data, binary }),
  terminalResize: (request: number, size: TerminalSize) => invoke<void>("terminal_resize", { request, size }),
  terminalShown: (request: number, bytes: number) => invoke<void>("terminal_shown", { request, bytes }),
  readClipboard: () => invoke<string>("read_clipboard"),
  writeClipboard: (text: string) => invoke<void>("write_clipboard", { text }),
  openLink: (url: string) => invoke<void>("open_link", { url }),
  openFiles: (request: number, place: Place) => invoke<void>("open_files", { request, place }),
  listFiles: (disk: Disk, folder: string, goal: Goal) => invoke<Listing>("list_files", { disk, folder, goal }),
  createFile: (disk: Disk, folder: string, name: string, newFile: NewFile) =>
    invoke<void>("create_file", { disk, folder, name, new: newFile }),
  renameFile: (disk: Disk, folder: string, from: string, to: string) =>
    invoke<void>("rename_file", { disk, folder, from, to }),
  readLink: (disk: Disk, folder: string, name: string) => invoke<string>("read_link", { disk, folder, name }),
  /** Long work: `job` is a number to stop it with. */
  measureFiles: (job: number, chosen: Chosen, progress: Channel<Progress>) =>
    invoke<Report>("measure_files", { job, chosen, progress }),
  deleteFiles: (job: number, chosen: Chosen, progress: Channel<Progress>) =>
    invoke<Report>("delete_files", { job, chosen, progress }),
  changeMode: (job: number, chosen: Chosen, mode: number, inside: Inside, progress: Channel<Progress>) =>
    invoke<Report>("change_mode", { job, chosen, mode, inside, progress }),
  stopJob: (job: number) => invoke<void>("stop_job", { job }),
  moveFiles: (chosen: Chosen, to: string) => invoke<void>("move_files", { chosen, to }),
  /** The path of the folder `name` in `folder`. */
  folderIn: (disk: Disk, folder: string, name: string) => invoke<string>("folder_in", { disk, folder, name }),
  /** `sizes` go with the names. */
  transferFiles: (chosen: Chosen, sizes: (number | null)[], to: Disk, folder: string) =>
    invoke<void>("transfer_files", { chosen, sizes, to, folder }),
  /** Uploads what was dropped on the window; only the Rust side knows it. */
  transferDropped: (request: number, folder: string) => invoke<void>("transfer_dropped", { request, folder }),
  /** False when the user cancelled, also below. */
  downloadTo: (request: number, folder: string, names: string[], sizes: (number | null)[]) =>
    invoke<boolean>("download_to", { request, folder, names, sizes }),
  uploadFrom: (request: number, folder: string, folders: boolean) =>
    invoke<boolean>("upload_from", { request, folder, folders }),
  transfers: () => invoke<Summary>("transfers"),
  transferRows: (tab: QueueTab, from: number, count: number) =>
    invoke<QueueRow[]>("transfer_rows", { tab, from, count }),
  transferIds: (tab: QueueTab) => invoke<number[]>("transfer_ids", { tab }),
  pauseTransfers: (paused: boolean) => invoke<void>("pause_transfers", { paused }),
  changeTransfers: (ids: number[], change: Change) => invoke<void>("change_transfers", { ids, change }),
  answerTransfer: (id: number, decision: Decision, forAll: boolean) =>
    invoke<void>("answer_transfer", { id, decision, forAll }),
  /** The bookmarks of this computer. */
  bookmarks: () => invoke<string[]>("bookmarks"),
  /** Those of a session, or for `null` those of this computer. */
  saveBookmarks: (id: string | null, bookmarks: string[]) => invoke<void>("save_bookmarks", { id, bookmarks }),
  /** The window stays open after the question whether to close it. */
  keepOpen: () => invoke<void>("keep_open"),
};
