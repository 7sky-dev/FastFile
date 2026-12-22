import type {
  BackendEvents,
  DiscoveredPeer,
  HistoryEntry,
  Identity,
  PairingQr,
  PeerSummary,
  PickedFile,
  SendSummary,
  Settings,
  TrustedDevice,
  UpdateInfo,
} from "../types";

export type Unlisten = () => void;

/** Where files were dropped, in CSS pixels relative to the window. */
export type DropEvent =
  | { type: "over"; x: number; y: number }
  | { type: "drop"; x: number; y: number; paths: string[] }
  | { type: "leave" };

/**
 * Everything the UI needs from the outside world. The Tauri implementation talks to the Rust
 * engine; the mock one lets the UI run in a plain browser (design work, screenshots, tests).
 */
export interface Backend {
  readonly kind: "tauri" | "mock";
  identity(): Promise<Identity>;
  peers(): Promise<DiscoveredPeer[]>;
  /** Sends files and/or a text. Resolves with the summary; rejects with a `TransferError`. */
  send(transferId: string, fingerprint: string, paths: string[], text: string | null): Promise<SendSummary>;
  cancelSend(transferId: string): Promise<void>;
  confirmPairing(transferId: string, confirmed: boolean): Promise<void>;
  respondIncoming(id: string, accept: boolean): Promise<void>;
  cancelReceive(transferId: string): Promise<boolean>;
  trustedDevices(): Promise<TrustedDevice[]>;
  untrust(fingerprint: string): Promise<boolean>;
  getSettings(): Promise<Settings>;
  /** Resolves with the settings as stored (e.g. trimmed); rejects with a message. */
  saveSettings(settings: Settings): Promise<Settings>;
  /** A one-time QR code for another device to scan; replaces any previous one. */
  startPairing(): Promise<PairingQr>;
  /** The QR code was closed: it stops working. */
  stopPairing(): Promise<void>;
  /** Pairs with the device whose QR code was scanned. Rejects with a `TransferError`. */
  pair(link: string): Promise<PeerSummary>;
  /**
   * Opens the camera behind the page (phones only) and calls `onCamera` once it may be used.
   * Resolves with the scanned text; rejects with "cancelled" after `cancelScan`.
   */
  scanQr(onCamera: () => void): Promise<string | null>;
  cancelScan(): Promise<void>;
  /** Finished transfers, newest first. */
  history(): Promise<HistoryEntry[]>;
  clearHistory(): Promise<void>;
  reveal(path: string): Promise<void>;
  /** Opens an http(s) link in the browser. */
  openLink(url: string): Promise<void>;
  /** Plain text in the clipboard, or null. */
  readClipboard(): Promise<string | null>;
  writeClipboard(text: string): Promise<void>;
  /** Desktop only: saves the clipboard's image as `<name>.png` and returns its path, or null. */
  pasteImage(name: string): Promise<string | null>;
  appVersion(): Promise<string>;
  /** Desktop only. Resolves with the newer version or null; rejects with an `UpdateError`. */
  checkUpdate(): Promise<UpdateInfo | null>;
  /** Downloads (reporting `update-progress`), installs and restarts. */
  installUpdate(): Promise<void>;
  openDownloads(): Promise<void>;
  pickFiles(): Promise<PickedFile[]>;
  /** Files other apps shared with FastFile since the last call (Android "Share"). */
  sharedFiles(): Promise<PickedFile[]>;
  pickFolder(): Promise<string | null>;
  on<E extends keyof BackendEvents>(event: E, handler: (payload: BackendEvents[E]) => void): Promise<Unlisten>;
  onDragDrop(handler: (event: DropEvent) => void): Promise<Unlisten>;
}
