// Typed calls into the Rust side. The web view never touches the network
// or the disk itself: everything goes through these commands.
import { type Channel, invoke } from "@tauri-apps/api/core";

export type Language = "en" | "pl";
export type Theme = "dark" | "light" | "system";

export interface Settings {
  /** `null` follows the system language. */
  language: Language | null;
  theme: Theme;
  /** Ask GitHub whether there is a newer release. */
  checkUpdates: boolean;
  /** Show the tabs of last time at the start. */
  restoreTabs: boolean;
  /** Keyboard shortcuts changed from their defaults, by command id; ""
   *  for none (see `lib/keymap.ts`). */
  shortcuts: Record<string, string>;
  terminal: TerminalSettings;
  transfers: TransferSettings;
  /** The program for text files, "" for the one of the system. Only a
   *  dialog of the system changes it. */
  editor: string;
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
export type Outside = "repository" | "issues" | "release" | "log";

/** A newer release than this program. */
export interface Release {
  /** Such as "1.2.3". */
  version: string;
}

/** How a server is logged in to. */
export type Auth = "password" | "key" | "agent" | "interactive";

/** SSH that opens a terminal or only the files; FTP with TLS from the login
 *  on, from the first byte on, or without. */
export type Protocol = "ssh" | "sftp" | "ftps" | "ftps-implicit" | "ftp";
export type Charset = "utf8" | "windows-1250" | "iso-8859-2";

/** A saved command. */
export interface Snippet {
  name: string;
  /** One line or more. */
  text: string;
}

/** What a session is marked with, to tell servers apart. */
export type Color = "none" | "red" | "orange" | "yellow" | "green" | "blue" | "purple";

/** A saved server. Its password never comes here; `savePassword` tells
 *  that there is one. */
export interface Session {
  /** "" until it is saved. */
  id: string;
  name: string;
  /** "" for none. */
  folder: string;
  color: Color;
  protocol: Protocol;
  host: string;
  port: number;
  user: string;
  auth: Auth;
  keyFile: string;
  savePassword: boolean;
  /** The id of the session it goes through, "" for none. */
  jump: string;
  /** Of file names on an FTP server. */
  charset: Charset;
  /** Folders the file panels open first, as typed; "" for the usual ones. */
  remoteFolder: string;
  localFolder: string;
  /** Typed into every new terminal, with Enter; "" for nothing. */
  command: string;
  /** Folders of the server the user comes back to. */
  bookmarks: string[];
  tunnels: Tunnel[];
}

/** A program sessions are taken over from. */
export type ImportSource = "filezilla" | "putty" | "openssh" | "mobaxterm";

export interface SourceView {
  source: ImportSource;
  /** Where its sessions are on this computer, `null` if there are none. */
  place: string | null;
  /** They can be read from a file as well. */
  hasFiles: boolean;
}

/** A session of another program. If it has a password, that stays on the
 *  Rust side. */
export interface FoundSession {
  id: string;
  name: string;
  folder: string;
  protocol: Protocol;
  host: string;
  port: number;
  /** "" if the user has to say it. */
  user: string;
  auth: Auth;
  /** The id of its jump host, "" for none. */
  jump: string;
  tunnels: number;
  hasPassword: boolean;
  /** There is a session for this login already. */
  known: boolean;
  notes: ("needs-tls" | "tunnels-left-out" | "password-locked")[];
}

export interface Findings {
  number: number;
  place: string;
  sessions: FoundSession[];
  skipped: { name: string; reason: "protocol" | "proxy" | "jump" | "address" }[];
}

/** Why nothing could be read: a text key, and what the system says. */
export interface ImportError {
  key: string;
  details: string;
}

export interface Taken {
  sessions: Session[];
  added: number;
  known: number;
  passwords: number;
  warning: string | null;
}

export type TunnelKind = "local" | "remote" | "socks";

/** A saved tunnel: `listen` and `port` are those of this computer, or for
 *  "remote" of the server; the other side reaches `host` and `hostPort`,
 *  which "socks" does not have. */
export interface Tunnel {
  /** "" until it is saved. */
  id: string;
  name: string;
  kind: TunnelKind;
  listen: string;
  port: number;
  host: string;
  hostPort: number;
}

/** The ports as typed. */
export interface TunnelForm {
  tunnel: Tunnel;
  port: string;
  hostPort: string;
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
  /** Sessions whose command was left out. */
  commands: number;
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
  /** It happened there and not at the server itself. */
  jump: JumpHost | null;
}

/** A server on the way to another one. */
export interface JumpHost {
  name: string;
  host: string;
  port: number;
}

/** The events of the worker (see `worker.rs` of the core). */
export type WorkerEvent =
  | { event: "step"; request: number; step: "connecting" | "loggingIn" }
  | { event: "asked"; request: number; id: number; question: Question; jump: JumpHost | null }
  /** The session has a saved password now. */
  | { event: "passwordSaved"; session: string }
  | { event: "connected"; request: number; result: { Ok: ServerInfo } | { Err: ConnectError } }
  /** An open tunnel: the connections in it, and why the last one did not
   *  get through. */
  | { event: "tunnel"; request: number; open: number; trouble: ConnectError | null }
  /** An open terminal ended by itself, or files or a tunnel lost their
   *  connection. */
  | { event: "closed"; request: number; ended: Ended }
  | ({ event: "transfers" } & Summary)
  | { event: "edits"; list: Edited[] };

/** What to do about a file that is not the same on the server any more:
 *  "beside" gives the own one a new name. */
export type EditChoice = "overwrite" | "beside";

/** A file of a server that is open in another program. */
export type Edited = {
  id: number;
  name: string;
  /** Its folder on the server. */
  folder: string;
  /** The name of the session. */
  server: string;
  /** Goes up with every time it was saved. */
  change: number;
  /** Changes are sent without a question. */
  always: boolean;
  /** Bytes on their way, and all of them. */
  done: number;
  size: number | null;
  /** Why no program shows it. */
  notShown: string | null;
} & (
  | { state: "opening" | "open" | "changed" | "sending" }
  /** From an earlier run, with changes that were not sent. */
  | { state: "kept" }
  | { state: "clash"; clash: "changed" | "gone" | "unsure" }
  | { state: "notOpened" | "notSent"; error: FileError }
);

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
  newerRelease: () => invoke<Release | null>("newer_release"),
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
  snippets: () => invoke<Snippet[]>("snippets"),
  saveSnippets: (snippets: Snippet[]) => invoke<Snippet[]>("save_snippets", { snippets }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  importSources: () => invoke<SourceView[]>("import_sources"),
  /** `null` when the user cancelled; fails with an `ImportError`. */
  findSessions: (source: ImportSource, pick: boolean) => invoke<Findings | null>("find_sessions", { source, pick }),
  /** Saves the sessions `picked` with the jump hosts they need; `user` is
   *  for those without one. */
  takeSessions: (number: number, picked: string[], user: string, passwords: boolean) =>
    invoke<Taken>("take_sessions", { number, picked, user, passwords }),
  forgetFound: () => invoke<void>("forget_found"),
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
  editFile: (request: number, folder: string, name: string) => invoke<void>("edit_file", { request, folder, name }),
  edits: () => invoke<Edited[]>("edits"),
  showEdit: (id: number) => invoke<void>("show_edit", { id }),
  revealEdit: (id: number) => invoke<void>("reveal_edit", { id }),
  sendEdit: (id: number, choice: EditChoice | null, always: boolean) =>
    invoke<void>("send_edit", { id, choice, always }),
  askEdit: (id: number) => invoke<void>("ask_edit", { id }),
  /** False if there are unsent changes and `discard` is not set. */
  closeEdit: (id: number, discard: boolean) => invoke<boolean>("close_edit", { id, discard }),
  /** Both resolve to the editor that is set then. */
  pickEditor: () => invoke<string>("pick_editor"),
  forgetEditor: () => invoke<string>("forget_editor"),
  /** One without an id is new. */
  saveTunnel: (session: string, form: TunnelForm) => invoke<Session[]>("save_tunnel", { session, form }),
  deleteTunnel: (session: string, id: string) => invoke<Session[]>("delete_tunnel", { session, id }),
  /** `cancel` closes it. */
  openTunnel: (request: number, session: string, id: string) => invoke<void>("open_tunnel", { request, session, id }),
  /** The bookmarks of this computer. */
  bookmarks: () => invoke<string[]>("bookmarks"),
  /** Those of a session, or for `null` those of this computer. */
  saveBookmarks: (id: string | null, bookmarks: string[]) => invoke<void>("save_bookmarks", { id, bookmarks }),
  /** The window stays open after the question whether to close it. */
  keepOpen: () => invoke<void>("keep_open"),
};
