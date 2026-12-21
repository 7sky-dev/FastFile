import { create } from "zustand";

import { baseName } from "../lib/format";
import type { PickedFile, Selection } from "../lib/types";

/** Matches MAX_TEXT_BYTES in fastfile-core. */
export const MAX_TEXT_BYTES = 100_000;

interface SelectionState {
  items: Selection[];
  /** A text message (a note, a link, the clipboard) sent along with the files, or alone. */
  text: string | null;
  /** Empty or whitespace-only text removes it. */
  setText(text: string | null): void;
  /** Plain paths are named after their last component. */
  add(entries: (string | PickedFile)[], kind?: Selection["kind"]): void;
  remove(path: string): void;
  /** Removes the files and the text. */
  clear(): void;
}

/** What the user has lined up to send. Duplicate paths are ignored. */
export const useSelection = create<SelectionState>()((set) => ({
  items: [],
  text: null,
  setText: (text) => set({ text: text?.trim() ? text : null }),
  add: (entries, kind = "unknown") =>
    set(({ items }) => {
      const known = new Set(items.map((item) => item.path));
      const added = entries
        .map((entry) => (typeof entry === "string" ? { path: entry, name: baseName(entry) } : entry))
        .filter(({ path }) => !known.has(path) && known.add(path))
        .map((file) => ({ ...file, kind }));
      return { items: [...items, ...added] };
    }),
  remove: (path) => set(({ items }) => ({ items: items.filter((item) => item.path !== path) })),
  clear: () => set({ items: [], text: null }),
}));

/** True when there is something to send. */
export const hasContent = (state: Pick<SelectionState, "items" | "text">) => state.items.length > 0 || state.text !== null;

export const textBytes = (text: string) => new TextEncoder().encode(text).length;
