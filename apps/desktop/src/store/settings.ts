import { create } from "zustand";

import { backend } from "../lib/backend";
import { setLanguage } from "../lib/i18n";
import type { Identity, Settings } from "../lib/types";

interface SettingsState {
  identity: Identity | null;
  settings: Settings | null;
  /** Last save error, shown under the form. */
  error: string | null;
  load(): Promise<void>;
  /** Saves a change and refreshes the identity (name and folder may have changed). */
  save(patch: Partial<Settings>): Promise<void>;
}

export const useSettings = create<SettingsState>()((set, get) => ({
  identity: null,
  settings: null,
  error: null,
  async load() {
    const [identity, settings] = await Promise.all([backend.identity(), backend.getSettings()]);
    setLanguage(settings.language);
    set({ identity, settings });
  },
  async save(patch) {
    const current = get().settings;
    if (!current) return;
    setLanguage(patch.language ?? current.language);
    set({ settings: { ...current, ...patch }, error: null });
    try {
      const saved = await backend.saveSettings({ ...current, ...patch });
      set({ settings: saved, identity: await backend.identity() });
    } catch (error) {
      setLanguage(current.language);
      set({ settings: current, error: String(error) });
    }
  },
}));
