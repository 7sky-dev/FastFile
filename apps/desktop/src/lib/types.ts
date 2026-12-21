// Types shared with Rust are generated into ./bindings by ts-rs
// (`cargo test -p fastfile-desktop export_bindings`). Only UI-side types live here.

import type { DiscoveredPeer } from "./bindings/DiscoveredPeer";
import type { HistoryEntry } from "./bindings/HistoryEntry";
import type { IncomingDetailsEvent } from "./bindings/IncomingDetailsEvent";
import type { IncomingRequestEvent } from "./bindings/IncomingRequestEvent";
import type { PairingRequestEvent } from "./bindings/PairingRequestEvent";
import type { PeerSummary } from "./bindings/PeerSummary";
import type { ReceiveCompletedEvent } from "./bindings/ReceiveCompletedEvent";
import type { ReceiveFailedEvent } from "./bindings/ReceiveFailedEvent";
import type { ReceiveProgressEvent } from "./bindings/ReceiveProgressEvent";
import type { SendProgressEvent } from "./bindings/SendProgressEvent";
import type { SendStateEvent } from "./bindings/SendStateEvent";
import type { UpdateProgressEvent } from "./bindings/UpdateProgressEvent";

export type { DeviceInfo } from "./bindings/DeviceInfo";
export type { DeviceType } from "./bindings/DeviceType";
export type { Direction } from "./bindings/Direction";
export type { DiscoveredPeer } from "./bindings/DiscoveredPeer";
export type { ErrorKind } from "./bindings/ErrorKind";
export type { FileMeta } from "./bindings/FileMeta";
export type { HistoryEntry } from "./bindings/HistoryEntry";
export type { Identity } from "./bindings/Identity";
export type { KeyLocation } from "./bindings/KeyLocation";
export type { Outcome } from "./bindings/Outcome";
export type { PairingQr } from "./bindings/PairingQr";
export type { PeerSummary } from "./bindings/PeerSummary";
export type { Preview } from "./bindings/Preview";
export type { Progress } from "./bindings/Progress";
export type { ReceiveResult } from "./bindings/ReceiveResult";
export type { SendState } from "./bindings/SendState";
export type { SendSummary } from "./bindings/SendSummary";
export type { Settings } from "./bindings/Settings";
export type { TransferError } from "./bindings/TransferError";
export type { TransferredFile } from "./bindings/TransferredFile";
export type { TrustedDevice } from "./bindings/TrustedDevice";
export type { UpdateError } from "./bindings/UpdateError";
export type { UpdateInfo } from "./bindings/UpdateInfo";
export type { UpdateProgressEvent } from "./bindings/UpdateProgressEvent";

/** Events pushed by the backend, by name (see `src-tauri/src/state.rs` and `commands.rs`). */
export interface BackendEvents {
  "peer-found": DiscoveredPeer;
  "peer-updated": DiscoveredPeer;
  "peer-lost": string;
  /** Needs an answer through `respondIncoming`. */
  "incoming-request": IncomingRequestEvent;
  /** From a trusted device with auto-accept on: already running. */
  "incoming-accepted": IncomingRequestEvent;
  /** The text and photo previews of a request (from a new device: once its user confirmed the code). */
  "incoming-details": IncomingDetailsEvent;
  "receive-progress": ReceiveProgressEvent;
  "receive-completed": ReceiveCompletedEvent;
  "receive-failed": ReceiveFailedEvent;
  "pairing-request": PairingRequestEvent;
  "send-state": SendStateEvent;
  "send-progress": SendProgressEvent;
  /** Someone scanned this device's QR code: both devices now trust each other. */
  paired: PeerSummary;
  /** A transfer finished and was written to the history. */
  "history-added": HistoryEntry;
  /** Downloading an update (desktop only). */
  "update-progress": UpdateProgressEvent;
}

export type IncomingRequest = IncomingRequestEvent;
/** What follows a request: its text and photo previews. */
export type OfferDetails = Omit<IncomingDetailsEvent, "id">;

/** A file from the picker, with the name to show (Android's URIs do not contain one). */
export interface PickedFile {
  path: string;
  name: string;
}

export interface Selection {
  path: string;
  name: string;
  kind: "file" | "folder" | "unknown";
}
