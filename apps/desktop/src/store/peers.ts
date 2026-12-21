import { create } from "zustand";

import type { DiscoveredPeer, TrustedDevice } from "../lib/types";

interface PeersState {
  /** Discovered devices, in the order they appeared. */
  peers: DiscoveredPeer[];
  trusted: TrustedDevice[];
  upsert(peer: DiscoveredPeer): void;
  remove(fingerprint: string): void;
  setAll(peers: DiscoveredPeer[]): void;
  setTrusted(devices: TrustedDevice[]): void;
}

export const usePeers = create<PeersState>()((set) => ({
  peers: [],
  trusted: [],
  upsert: (peer) =>
    set(({ peers }) => {
      const index = peers.findIndex((p) => p.fingerprint === peer.fingerprint);
      if (index === -1) return { peers: [...peers, peer] };
      const next = peers.slice();
      next[index] = peer;
      return { peers: next };
    }),
  remove: (fingerprint) => set(({ peers }) => ({ peers: peers.filter((p) => p.fingerprint !== fingerprint) })),
  setAll: (peers) => set({ peers }),
  setTrusted: (trusted) => set({ trusted }),
}));

export const isTrusted = (trusted: TrustedDevice[], fingerprint: string) =>
  trusted.some((device) => device.fingerprint === fingerprint);
