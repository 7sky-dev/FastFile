import { create } from "zustand";

import { backend } from "../lib/backend";
import type { UpdateError, UpdateInfo } from "../lib/types";

export type UpdateStatus =
  | { step: "idle" }
  | { step: "checking" }
  | { step: "up-to-date"; checkedAt: number }
  | { step: "available"; update: UpdateInfo }
  | { step: "installing"; update: UpdateInfo; downloaded: number; total: number | null }
  | { step: "failed"; message: string }
  /** This build has no update key: release builds only. */
  | { step: "unavailable" };

interface UpdatesState {
  version: string | null;
  status: UpdateStatus;
  /** The banner was closed with "Later"; the settings still show the update. */
  dismissed: boolean;
  check(): Promise<void>;
  install(): Promise<void>;
  progress(downloaded: number, total: number | null): void;
  dismiss(): void;
}

export const useUpdates = create<UpdatesState>()((set, get) => ({
  version: null,
  status: { step: "idle" },
  dismissed: false,
  async check() {
    const { step } = get().status;
    if (step === "checking" || step === "installing") return;
    if (get().version === null) set({ version: await backend.appVersion() });
    set({ status: { step: "checking" } });
    try {
      const update = await backend.checkUpdate();
      set({ status: update ? { step: "available", update } : { step: "up-to-date", checkedAt: Date.now() }, dismissed: false });
    } catch (error) {
      set({ status: failure(error) });
    }
  },
  async install() {
    const { status } = get();
    if (status.step !== "available") return;
    set({ status: { step: "installing", update: status.update, downloaded: 0, total: null } });
    try {
      // Restarts the app when done; nothing after this runs on success.
      await backend.installUpdate();
    } catch (error) {
      set({ status: failure(error) });
    }
  },
  progress: (downloaded, total) =>
    set(({ status }) => (status.step === "installing" ? { status: { ...status, downloaded, total } } : {})),
  dismiss: () => set({ dismissed: true }),
}));

function failure(error: unknown): UpdateStatus {
  const known = error as UpdateError | null;
  if (known?.kind === "not-configured") return { step: "unavailable" };
  if (known?.kind === "failed") return { step: "failed", message: known.message };
  return { step: "failed", message: String(error) };
}
