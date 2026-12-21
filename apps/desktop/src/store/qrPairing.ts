import { create } from "zustand";

import { backend } from "../lib/backend";
import { usePeers } from "./peers";
import type { PairingQr, PeerSummary, TransferError } from "../lib/types";

/** Matches `fastfile_core::pairing::INVITE_TTL`. */
export const QR_LIFETIME_MS = 10 * 60 * 1000;

export type QrPairing =
  | { step: "closed" }
  /** Computer: showing its code, waiting for a phone to scan it. */
  | { step: "showing"; qr: PairingQr | null; expiresAt: number }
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
  /** The other device scanned our code (backend event). */
  paired(peer: PeerSummary): void;
  close(): void;
}

export const useQrPairing = create<QrPairingState>()((set, get) => ({
  state: { step: "closed" },
  async show() {
    set({ state: { step: "showing", qr: null, expiresAt: Date.now() + QR_LIFETIME_MS } });
    try {
      const qr = await backend.startPairing();
      set({ state: { step: "showing", qr, expiresAt: Date.now() + QR_LIFETIME_MS } });
    } catch (error) {
      set({ state: { step: "failed", error: String(error) } });
    }
  },
  async scan() {
    let link: string | null;
    try {
      link = await backend.scanQr();
    } catch (error) {
      // Backing out of the camera is not a failure.
      if (/cancel/i.test(String(error))) return;
      set({ state: { step: "failed", error: String(error) } });
      return;
    }
    if (!link) return;
    set({ state: { step: "pairing" } });
    try {
      get().paired(await backend.pair(link));
      usePeers.getState().setTrusted(await backend.trustedDevices());
    } catch (error) {
      const message = typeof error === "object" && error !== null && "message" in error ? (error as TransferError).message : String(error);
      set({ state: { step: "failed", error: message } });
    }
  },
  paired(peer) {
    set({ state: { step: "paired", peer } });
  },
  close() {
    if (get().state.step === "showing") void backend.stopPairing();
    set({ state: { step: "closed" } });
  },
}));
