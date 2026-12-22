import { create } from "zustand";

import { backend } from "../lib/backend";
import { usePeers } from "./peers";
import type { PairingQr, PeerSummary, TransferError } from "../lib/types";

/** Matches `fastfile_core::pairing::INVITE_TTL`. */
const QR_LIFETIME_MS = 10 * 60 * 1000;

export type QrPairing =
  | { step: "closed" }
  /** Computer: showing its code, waiting for a phone to scan it. */
  | { step: "showing"; qr: PairingQr | null; expiresAt: number }
  /** Phone: the camera is open. */
  | { step: "scanning" }
  /** Phone: code scanned, connecting to the computer. */
  | { step: "pairing" }
  | { step: "paired"; peer: PeerSummary }
  | { step: "failed"; error: string };

interface QrPairingState {
  state: QrPairing;
  /** Computer side: show a fresh QR code. */
  show(): Promise<void>;
  /** Phone side: open the camera, then pair with what was scanned. */
  scan(): Promise<void>;
  /** Leaves the camera without pairing. */
  cancelScan(): void;
  /** The other device scanned our code (backend event). */
  paired(peer: PeerSummary): void;
  close(): void;
}

/** Our commands and the plugins reject with `{ message }` objects, others with strings. */
function messageOf(error: unknown): string {
  return typeof error === "object" && error !== null && "message" in error ? String((error as TransferError).message) : String(error);
}

export const useQrPairing = create<QrPairingState>()((set, get) => ({
  state: { step: "closed" },
  async show() {
    set({ state: { step: "showing", qr: null, expiresAt: Date.now() + QR_LIFETIME_MS } });
    try {
      const qr = await backend.startPairing();
      set({ state: { step: "showing", qr, expiresAt: Date.now() + QR_LIFETIME_MS } });
    } catch (error) {
      set({ state: { step: "failed", error: messageOf(error) } });
    }
  },
  async scan() {
    let link: string | null;
    try {
      link = await backend.scanQr(() => set({ state: { step: "scanning" } }));
    } catch (error) {
      // Backing out of the camera is not a failure.
      if (/cancel/i.test(messageOf(error))) return;
      set({ state: { step: "failed", error: messageOf(error) } });
      return;
    }
    if (!link) {
      set({ state: { step: "closed" } });
      return;
    }
    set({ state: { step: "pairing" } });
    try {
      get().paired(await backend.pair(link));
      usePeers.getState().setTrusted(await backend.trustedDevices());
    } catch (error) {
      set({ state: { step: "failed", error: messageOf(error) } });
    }
  },
  cancelScan() {
    // The page comes back at once, even if the camera is slow to close.
    set({ state: { step: "closed" } });
    void backend.cancelScan().catch(() => {});
  },
  paired(peer) {
    set({ state: { step: "paired", peer } });
  },
  close() {
    if (get().state.step === "showing") void backend.stopPairing();
    set({ state: { step: "closed" } });
  },
}));
