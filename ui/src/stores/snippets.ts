// Saved commands. They are put into a terminal and never run by themselves.
import { create } from "zustand";

import { api, type Snippet } from "@/lib/api";

import { useApp } from "./app";
import { activePane, isOpen, type Pane } from "./terminals";

/** A command in its form; `index` is `null` for a new one. */
export interface EditedSnippet {
  index: number | null;
  snippet: Snippet;
}

interface SnippetsStore {
  shown: boolean;
  snippets: Snippet[];
  editing: EditedSnippet | null;
  /** The terminal they go to: the one that was in front. */
  pane: Pane | null;
}

export const useSnippets = create<SnippetsStore>(() => ({ shown: false, snippets: [], editing: null, pane: null }));

export function showSnippets() {
  const pane = activePane();
  useSnippets.setState({ shown: true, editing: null, pane: pane && isOpen(pane) ? pane : null });
  // An import may have added some.
  api.snippets().then(
    (snippets) => useSnippets.setState({ snippets }),
    (error) => useApp.setState({ notice: { text: String(error) } }),
  );
}

export const hideSnippets = () => useSnippets.setState({ shown: false, editing: null });

/** Saves the list; resolves to what went wrong, or `null`. */
async function save(snippets: Snippet[]): Promise<string | null> {
  try {
    useSnippets.setState({ snippets: await api.saveSnippets(snippets), editing: null });
    return null;
  } catch (error) {
    return String(error);
  }
}

export function saveSnippet({ index, snippet }: EditedSnippet) {
  const { snippets } = useSnippets.getState();
  return save(index === null ? [...snippets, snippet] : snippets.map((other, at) => (at === index ? snippet : other)));
}

export const deleteSnippet = (index: number) =>
  save(useSnippets.getState().snippets.filter((_, at) => at !== index));

/** Puts a command into the terminal. More than one line is asked about
 *  where the shell would run each at once, as with everything pasted. */
export function insertSnippet({ text }: Snippet) {
  const { pane } = useSnippets.getState();
  if (!pane || !isOpen(pane)) return;
  hideSnippets();
  pane.view.paste(text);
}
