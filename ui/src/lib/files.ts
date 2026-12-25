// How files are shown: names, sizes, dates, permissions and their order.
import type { Entry, Language } from "./api";

/** A name or path as it can be shown. What is no text, and characters that
 *  could disguise a name, become a sign. */
export function shownName(name: string): string {
  // eslint-disable-next-line no-control-regex
  return name.replace(
    /[\u{10FF00}-\u{10FFFF}\x00-\x1f\x7f-\x9f\u200b-\u200f\u2028-\u202e\u2066-\u2069\ufeff]/gu,
    "\u{FFFD}",
  );
}

export const isFolder = (entry: Entry) => entry.kind === "folder" || entry.toFolder;

const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"];

/** "1.5 MB"; a KB has 1024 bytes, as in the file managers. */
export function sizeText(bytes: number, language: Language): string {
  let unit = 0;
  let value = bytes;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit++;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString(language, { maximumFractionDigits: digits })} ${UNITS[unit]}`;
}

/** "1:05" or "2:03:10". */
export function timeText(seconds: number): string {
  const all = Math.max(0, Math.round(seconds));
  const two = (n: number) => String(n).padStart(2, "0");
  const [hours, minutes] = [Math.floor(all / 3600), Math.floor(all / 60) % 60];
  return hours > 0 ? `${hours}:${two(minutes)}:${two(all % 60)}` : `${minutes}:${two(all % 60)}`;
}

const dates = new Map<Language, Intl.DateTimeFormat>();

export function dateText(seconds: number, language: Language): string {
  let format = dates.get(language);
  if (!format) {
    // The Swedish way is year-month-day, which sorts and is never unclear.
    format = new Intl.DateTimeFormat(language === "en" ? "sv" : "pl", {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    });
    dates.set(language, format);
  }
  const date = new Date(seconds * 1000);
  return Number.isNaN(date.getTime()) ? "" : format.format(date);
}

/** "rwxr-xr-x" for 0o755, with s and t for the special bits. */
export function modeText(mode: number): string {
  const three = (shift: number, special: number, sign: string) => {
    const bits = mode >> shift;
    const run = bits & 1;
    const last = mode & special ? (run ? sign : sign.toUpperCase()) : run ? "x" : "-";
    return (bits & 4 ? "r" : "-") + (bits & 2 ? "w" : "-") + last;
  };
  return three(6, 0o4000, "s") + three(3, 0o2000, "s") + three(0, 0o1000, "t");
}

/** How a file differs from the one with the same name on the other side:
 *  "size" if the dates do not tell which is newer, "kind" if one of them is
 *  a folder. */
export type Difference = "only" | "newer" | "older" | "size" | "kind";

/** Seconds two dates may differ and still be the same: some disks keep
 *  even seconds only, and some FTP lists only minutes or days. */
function tolerance(...dates: number[]): number {
  if (dates.some((date) => date % 86_400 === 0)) return 86_400;
  return dates.some((date) => date % 60 === 0) ? 60 : 2;
}

/** What is different in `mine` from `other`, by name. Folders with the
 *  same name count as the same; nothing looks into them. */
export function compareFolders(mine: Entry[], other: Entry[]): Map<string, Difference> {
  const there = new Map(other.map((entry) => [entry.name, entry]));
  const differences = new Map<string, Difference>();
  for (const entry of mine) {
    const match = there.get(entry.name);
    const difference = match ? differenceOf(entry, match) : "only";
    if (difference) differences.set(entry.name, difference);
  }
  return differences;
}

function differenceOf(mine: Entry, other: Entry): Difference | null {
  if (isFolder(mine) !== isFolder(other)) return "kind";
  // The size and date of a link are its own, not those of the file.
  if (mine.kind !== "file" || other.kind !== "file") return null;
  const [a, b] = [mine.modified, other.modified];
  if (a !== null && b !== null && Math.abs(a - b) > tolerance(a, b)) return a > b ? "newer" : "older";
  return mine.size !== null && other.size !== null && mine.size !== other.size ? "size" : null;
}

export type SortKey = "name" | "size" | "modified" | "mode";

export interface Sort {
  key: SortKey;
  descending: boolean;
}

/** The entries to show, in order: folders first. */
export function arrange(entries: Entry[], sort: Sort, hidden: boolean, filter: string, language: Language): Entry[] {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = entries.filter((entry) => {
    if (entry.hidden && !hidden) return false;
    if (words.length === 0) return true;
    const name = entry.name.toLowerCase();
    return words.every((word) => name.includes(word));
  });
  const { compare } = new Intl.Collator(language, { numeric: true, sensitivity: "base" });
  const byName = (a: Entry, b: Entry) => compare(a.name, b.name) || (a.name < b.name ? -1 : 1);
  const direction = sort.descending ? -1 : 1;
  const { key } = sort;
  return shown.sort((a, b) => {
    const folders = Number(isFolder(b)) - Number(isFolder(a));
    if (folders) return folders;
    if (key === "name") return direction * byName(a, b);
    return direction * ((a[key] ?? -1) - (b[key] ?? -1)) || byName(a, b);
  });
}
