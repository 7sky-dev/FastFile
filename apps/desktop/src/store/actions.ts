// User intents and backend events → store updates. Components call these; they never talk to
// the backend directly, which keeps them easy to render with the mock.

import { backend } from "../lib/backend";
import { timestamp } from "../lib/days";
import { t } from "../lib/i18n";
import type { DiscoveredPeer, IncomingRequest, TransferError } from "../lib/types";
import { useHistory } from "./history";
import { usePeers } from "./peers";
import { useQrPairing } from "./qrPairing";
import { useSelection } from "./selection";
import { useSettings } from "./settings";
import { type Transfer, useTransfers } from "./transfers";
import { useUi } from "./ui";
import { useUpdates } from "./updates";

export async function refreshTrusted() {
  usePeers.getState().setTrusted(await backend.trustedDevices());
}

/** What one send carries: files and folders, a text, or both. */
export interface Content {
  paths: string[];
  text: string | null;
}

/** Everything the user has lined up. */
export function selectedContent(): Content {
  const { items, text } = useSelection.getState();
  return { paths: items.map((item) => item.path), text };
}

/** Sends `content` (by default everything selected) to a discovered device. */
export function sendTo(peer: DiscoveredPeer, { paths, text }: Content = selectedContent()) {
  if (paths.length === 0 && text === null) return;
  const id = crypto.randomUUID();
  const { add, update } = useTransfers.getState();
  const items = useSelection.getState().items;
  add({
    id,
    direction: "outgoing",
    peer: { fingerprint: peer.fingerprint, alias: peer.device.alias, deviceType: peer.device.deviceType },
    items: paths.map((path) => items.find((item) => item.path === path)?.name ?? path.split(/[\\/]/).pop() ?? path),
    text,
    totalBytes: null,
    status: "connecting",
    progress: null,
    startedAt: Date.now(),
  });

  backend.send(id, peer.fingerprint, paths, text).then(
    (summary) => {
      update(id, {
        status: "completed",
        files: summary.files,
        totalBytes: summary.totalBytes,
        durationSecs: summary.durationSecs,
        resumedBytes: summary.resumedBytes,
      });
      void refreshTrusted();
    },
    (error: TransferError | string) => {
      const { kind, message } = typeof error === "string" ? { kind: undefined, message: error } : error;
      const status = kind === "rejected" ? "declined" : kind === "cancelled" ? "cancelled" : "failed";
      update(id, { status, errorKind: kind, error: message });
      // A declined pairing leaves no dialog behind.
      useTransfers.getState().dropPairing(id);
    },
  );
}

/** Sends the selection to every device ticked in multi-select mode, each as its own transfer. */
export function sendToChosen() {
  const { chosen, setMultiSelect } = useUi.getState();
  const content = selectedContent();
  usePeers
    .getState()
    .peers.filter((peer) => chosen.includes(peer.fingerprint))
    .forEach((peer) => sendTo(peer, content));
  setMultiSelect(false);
}

/** Copies a text and says so for a moment. */
export async function copyText(text: string) {
  await backend.writeClipboard(text);
  useUi.getState().flash("copied");
}

/** The clipboard's image (a screenshot) becomes a PNG file to send. False if there is none. */
export async function pasteImage(): Promise<boolean> {
  const path = await backend.pasteImage(`${t("paste.imageName")} ${timestamp(new Date())}`);
  if (!path) return false;
  useSelection.getState().add([path], "file");
  useUi.getState().flash("imagePasted");
  return true;
}

/** The text from the clipboard becomes the text to send. */
export async function pasteClipboard(): Promise<boolean> {
  const text = await backend.readClipboard();
  if (!text?.trim()) return false;
  useSelection.getState().setText(text);
  return true;
}

export function cancel(transfer: Transfer) {
  if (transfer.direction === "outgoing") void backend.cancelSend(transfer.id);
  else void backend.cancelReceive(transfer.id);
}

/** Answers the oldest pairing question; the next one (if any) takes its place. */
export function confirmPairing(confirmed: boolean) {
  const { pairings, dropPairing } = useTransfers.getState();
  const prompt = pairings[0];
  if (!prompt) return;
  dropPairing(prompt.transferId);
  void backend.confirmPairing(prompt.transferId, confirmed);
}

/** Answers the oldest waiting request; the next one (if any) takes its place. */
export function respondIncoming(accept: boolean) {
  const request = useTransfers.getState().incoming[0];
  if (!request) return;
  useTransfers.getState().dropIncoming(request.id);
  void backend.respondIncoming(request.id, accept);
  if (accept) startIncoming(request);
}

function startIncoming(request: IncomingRequest) {
  useTransfers.getState().add({
    id: request.id,
    direction: "incoming",
    peer: request.peer,
    items: topLevel(request.files.map((file) => file.name)),
    text: useTransfers.getState().details[request.id]?.text ?? null,
    totalBytes: request.totalBytes,
    status: "transferring",
    progress: null,
    startedAt: Date.now(),
  });
}

/** "Photos/a.jpg", "Photos/b.jpg", "c.pdf" → "Photos", "c.pdf". */
export function topLevel(names: string[]): string[] {
  return [...new Set(names.map((name) => name.split("/")[0] ?? name))];
}

/** Subscribes the stores to backend events. Returns the unsubscribe function. */
export async function connectBackend(): Promise<() => void> {
  const peers = usePeers.getState();
  const transfers = () => useTransfers.getState();

  const unlisten = await Promise.all([
    backend.on("peer-found", peers.upsert),
    backend.on("peer-updated", peers.upsert),
    backend.on("peer-lost", peers.remove),

    backend.on("incoming-request", (request) => transfers().enqueueIncoming(request)),
    backend.on("incoming-accepted", startIncoming),
    backend.on("incoming-details", ({ id, ...details }) => transfers().setDetails(id, details)),
    backend.on("receive-progress", ({ transferId, ...progress }) =>
      transfers().update(transferId, { progress, totalBytes: progress.totalBytes }),
    ),
    backend.on("receive-completed", ({ result }) => {
      // Declined or timed out before the user answered: the question disappears.
      transfers().dropIncoming(result.transferId);
      transfers().forgetDetails(result.transferId);
      if (result.outcome !== "completed") return;
      transfers().update(result.transferId, {
        status: "completed",
        text: result.text,
        files: result.files,
        totalBytes: result.totalBytes,
        durationSecs: result.durationSecs,
        resumedBytes: result.resumedBytes,
      });
      void refreshTrusted();
    }),
    backend.on("receive-failed", ({ transferId, error, kind }) => {
      // Null when the connection broke before the offer: nothing on screen to update.
      if (transferId === null) return;
      // E.g. the sender cancelled while we were still deciding.
      transfers().dropIncoming(transferId);
      transfers().forgetDetails(transferId);
      transfers().update(transferId, { status: kind === "cancelled" ? "cancelled" : "failed", errorKind: kind, error });
    }),

    backend.on("pairing-request", (prompt) => transfers().enqueuePairing(prompt)),
    backend.on("history-added", (entry) => useHistory.getState().add(entry)),
    backend.on("update-progress", ({ downloaded, total }) => useUpdates.getState().progress(downloaded, total)),
    backend.on("paired", (peer) => {
      // A phone scanned the code this computer is showing.
      if (useQrPairing.getState().state.step === "showing") useQrPairing.getState().paired(peer);
      void refreshTrusted();
    }),
    backend.on("send-state", ({ transferId, state }) => {
      const current = transfers().transfers.find((transfer) => transfer.id === transferId);
      // The promise result is authoritative for the final state.
      if (current && state !== "completed") transfers().update(transferId, { status: state });
    }),
    backend.on("send-progress", ({ transferId, ...progress }) =>
      transfers().update(transferId, { status: "transferring", progress, totalBytes: progress.totalBytes }),
    ),

    backend.onDragDrop((event) => {
      const ui = useUi.getState();
      if (event.type === "leave") return ui.setDrag(false, null);
      const target = deviceAt(event.x, event.y);
      if (event.type === "over") return ui.setDrag(true, target);

      ui.setDrag(false, null);
      const peer = target && usePeers.getState().peers.find((p) => p.fingerprint === target);
      useSelection.getState().add(event.paths);
      if (peer) sendTo(peer, { paths: event.paths, text: null });
    }),
  ]);

  // "Share → FastFile" on Android: shared files land in the selection, ready to send. The app
  // may already be running, so look again whenever it comes back to the screen.
  const takeShared = async () => {
    const shared = await backend.sharedFiles();
    if (shared.length > 0) useSelection.getState().add(shared, "file");
  };
  const onVisible = () => document.visibilityState === "visible" && void takeShared();
  document.addEventListener("visibilitychange", onVisible);
  unlisten.push(() => document.removeEventListener("visibilitychange", onVisible));
  void takeShared();

  // Ctrl+V anywhere outside a text field: the clipboard's image becomes a file to send, or
  // its text the text to send. (A copied picture often comes with text too, e.g. its address.)
  const onPaste = (event: ClipboardEvent) => {
    if (isEditable(event.target)) return;
    event.preventDefault();
    const data = event.clipboardData;
    const image = [...(data?.items ?? [])].some((item) => item.kind === "file" && item.type.startsWith("image/"));
    const text = data?.getData("text/plain");
    if (!image && text?.trim()) return useSelection.getState().setText(text);
    void pasteImage().then((added) => added || useUi.getState().flash("noImage"));
  };
  document.addEventListener("paste", onPaste);
  unlisten.push(() => document.removeEventListener("paste", onPaste));

  peers.setAll(await backend.peers());
  void refreshTrusted();
  void useHistory.getState().load();
  await useSettings.getState().load();
  const { settings, identity } = useSettings.getState();
  // Phones update through their store; desktops look once at start, quietly.
  if (identity && !["android", "ios"].includes(identity.platform) && settings?.checkUpdates) {
    const timer = setTimeout(() => void useUpdates.getState().check(), 3000);
    unlisten.push(() => clearTimeout(timer));
  }
  return () => unlisten.forEach((stop) => stop());
}

function isEditable(target: EventTarget | null) {
  return target instanceof HTMLElement && (target.isContentEditable || ["INPUT", "TEXTAREA"].includes(target.tagName));
}

/** The device card under a point, found through its `data-peer` attribute. */
function deviceAt(x: number, y: number): string | null {
  const element = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-peer]");
  return element?.dataset.peer ?? null;
}
