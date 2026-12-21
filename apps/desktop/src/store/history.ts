import { create } from "zustand";

import { backend } from "../lib/backend";
import type { HistoryEntry } from "../lib/types";

interface HistoryState {
  /** Newest first. */
  entries: HistoryEntry[];
  loaded: boolean;
  load(): Promise<void>;
  /** A transfer just finished (the `history-added` event). */
  add(entry: HistoryEntry): void;
  clear(): Promise<void>;
}

/** Finished transfers, kept by the backend in `history.json`. */
export const useHistory = create<HistoryState>()((set) => ({
  entries: [],
  loaded: false,
  async load() {
    set({ entries: await backend.history(), loaded: true });
  },
  add: (entry) => set(({ entries }) => ({ entries: [entry, ...entries.filter((e) => e.id !== entry.id)] })),
  async clear() {
    await backend.clearHistory();
    set({ entries: [] });
  },
}));
