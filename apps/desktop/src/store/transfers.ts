import { create } from "zustand";

import type {
  DeviceType,
  ErrorKind,
  IncomingRequest,
  OfferDetails,
  PeerSummary,
  Progress,
  SendState,
  TransferredFile,
} from "../lib/types";

export type TransferStatus =
  | SendState
  | "pairing"
  | "declined"
  | "cancelled"
  | "failed";

export interface TransferPeer {
  fingerprint: string;
  alias: string;
  deviceType: DeviceType;
}

export interface Transfer {
  id: string;
  direction: "outgoing" | "incoming";
  peer: TransferPeer;
  /** File or folder names as the user sees them. */
  items: string[];
  /** The text message, if one was sent along or alone. */
  text?: string | null;
  /** Known up front for incoming transfers, from the first progress event for outgoing ones. */
  totalBytes: number | null;
  status: TransferStatus;
  progress: Progress | null;
  errorKind?: ErrorKind;
  error?: string;
  files?: TransferredFile[];
  durationSecs?: number;
  /** Bytes that were already at the receiver from an interrupted transfer. */
  resumedBytes?: number;
  startedAt: number;
}

export const isFinished = (status: TransferStatus) =>
  status === "completed" || status === "declined" || status === "cancelled" || status === "failed";

export interface PairingPrompt {
  transferId: string;
  peer: PeerSummary;
  sas: string;
}

interface TransfersState {
  /** Newest first. */
  transfers: Transfer[];
  /** Incoming offers waiting for accept / decline, oldest first. The dialog shows the first. */
  incoming: (IncomingRequest & { receivedAt: number })[];
  /** Outgoing transfers waiting for "do the codes match?", oldest first. The dialog shows the first. */
  pairings: PairingPrompt[];
  /** Text and previews of incoming offers, by transfer id. They may arrive before the request. */
  details: Record<string, OfferDetails>;

  add(transfer: Transfer): void;
  update(id: string, patch: Partial<Transfer>): void;
  dismiss(id: string): void;
  clearFinished(): void;
  enqueueIncoming(request: IncomingRequest): void;
  dropIncoming(id: string): void;
  setDetails(id: string, details: OfferDetails): void;
  /** The transfer ended: its previews are no longer needed. */
  forgetDetails(id: string): void;
  enqueuePairing(prompt: PairingPrompt): void;
  dropPairing(transferId: string): void;
}

export const useTransfers = create<TransfersState>()((set) => ({
  transfers: [],
  incoming: [],
  pairings: [],
  details: {},

  add: (transfer) => set(({ transfers }) => ({ transfers: [transfer, ...transfers] })),
  update: (id, patch) =>
    set(({ transfers }) => ({
      transfers: transfers.map((transfer) => (transfer.id === id ? { ...transfer, ...patch } : transfer)),
    })),
  dismiss: (id) => set(({ transfers }) => ({ transfers: transfers.filter((transfer) => transfer.id !== id) })),
  clearFinished: () => set(({ transfers }) => ({ transfers: transfers.filter((t) => !isFinished(t.status)) })),
  enqueueIncoming: (request) =>
    set(({ incoming }) => ({ incoming: [...incoming, { ...request, receivedAt: Date.now() }] })),
  dropIncoming: (id) => set(({ incoming }) => ({ incoming: incoming.filter((request) => request.id !== id) })),
  setDetails: (id, offer) =>
    set(({ details, transfers }) =>
      transfers.some((transfer) => transfer.id === id)
        ? // Already accepted (a new device's details come after the answer): only the text is shown.
          { transfers: transfers.map((transfer) => (transfer.id === id ? { ...transfer, text: offer.text } : transfer)) }
        : { details: { ...details, [id]: offer } },
    ),
  forgetDetails: (id) =>
    set(({ details }) => {
      if (!(id in details)) return {};
      const { [id]: _, ...rest } = details;
      return { details: rest };
    }),
  enqueuePairing: (prompt) => set(({ pairings }) => ({ pairings: [...pairings, prompt] })),
  dropPairing: (transferId) =>
    set(({ pairings }) => ({ pairings: pairings.filter((prompt) => prompt.transferId !== transferId) })),
}));
