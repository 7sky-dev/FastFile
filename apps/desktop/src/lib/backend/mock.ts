// A simulated engine so the UI runs in a plain browser (`pnpm dev`): devices appear, transfers
// progress, a phone sends you files now and then. `?scene=` freezes a moment for screenshots,
// `?platform=android` shows the phone layout.

import type {
  BackendEvents,
  DiscoveredPeer,
  FileMeta,
  HistoryEntry,
  PeerSummary,
  Progress,
  SendSummary,
  Settings,
  TransferError,
  TrustedDevice,
} from "../types";

import { baseName } from "../format";
import { demoPhoto } from "../../dev/demoPhotos";
import { DEMO_PAIRING_LINK, DEMO_PAIRING_SVG } from "../../dev/demoQr";
import type { Backend, DropEvent } from "./backend";

type Handler<E extends keyof BackendEvents> = (payload: BackendEvents[E]) => void;

const MiB = 1024 * 1024;
const SPEED = 412 * MiB;

const PEERS: DiscoveredPeer[] = [
  peer("a91f3c0de2b47788c1f0e95d3a6b2c4417e8d0f9b1a2c3d4e5f60718293a4b5c", "Pixel 9", "mobile", "android", "192.168.1.24"),
  peer("5c2e8b7f10d94e3aa6c1b2d3e4f5061728394a5b6c7d8e9f0a1b2c3d4e5f6071", "ThinkPad X1", "laptop", "linux", "192.168.1.31"),
  peer("e07d4a19b3c85f62d1e0f9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b9c8", "Galaxy Tab S9", "tablet", "android", "192.168.1.40"),
];

function peer(
  fingerprint: string,
  alias: string,
  deviceType: DiscoveredPeer["device"]["deviceType"],
  platform: string,
  address: string,
): DiscoveredPeer {
  return { fingerprint, device: { alias, deviceType, platform, appVersion: "0.1.0" }, address, port: 53318, protocolVersion: 1 };
}

const summary = ({ fingerprint, device }: DiscoveredPeer): PeerSummary => ({
  fingerprint,
  alias: device.alias,
  deviceType: device.deviceType,
  platform: device.platform,
});

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const fakeSize = (name: string) => ((name.length * 7919) % 900) * MiB + 12 * MiB;
const cancelled = (message = "cancelled"): TransferError => ({ kind: "cancelled", message });

const PHOTOS: FileMeta[] = [
  { index: 0, name: "IMG_2041.jpg", size: 3.4 * MiB },
  { index: 1, name: "IMG_2042.jpg", size: 2.9 * MiB },
  { index: 2, name: "IMG_2043.jpg", size: 3.1 * MiB },
  { index: 3, name: "IMG_2044.jpg", size: 2.7 * MiB },
  { index: 4, name: "IMG_2045.jpg", size: 3.6 * MiB },
  { index: 5, name: "VID_2046.mp4", size: 1.42 * 1024 * MiB },
  { index: 6, name: "Notes/exam.pdf", size: 880 * 1024 },
];
const isPhoto = (name: string) => /\.(jpe?g|png|webp|gif)$/i.test(name);
const SLIDES: FileMeta[] = [{ index: 0, name: "Presentation/slajdy.pdf", size: 18 * MiB }];
const VIDEO: FileMeta[] = [{ index: 0, name: "Vacation 2026.mp4", size: 4.2 * 1024 * MiB }];
const LINK = "https://github.com/7sky-dev/FastFile/blob/main/docs/PROTOCOL.md";
const HOUR = 3600_000;

/** A few past transfers, so the history is not empty in the demo. */
function seedHistory(): HistoryEntry[] {
  const now = Date.now();
  const entry = (patch: Partial<HistoryEntry> & Pick<HistoryEntry, "id" | "direction" | "peer">): HistoryEntry => ({
    items: [],
    fileCount: 0,
    text: null,
    totalBytes: 0,
    finishedAt: now,
    outcome: "completed",
    errorKind: null,
    error: null,
    savedPath: null,
    durationSecs: 1.2,
    ...patch,
  });
  return [
    entry({ id: "h1", direction: "incoming", peer: summary(PEERS[0]!), text: LINK, finishedAt: now - 0.2 * HOUR, durationSecs: 0.1 }),
    entry({
      id: "h2",
      direction: "outgoing",
      peer: summary(PEERS[1]!),
      items: ["Mountains"],
      fileCount: 214,
      totalBytes: 3.1 * 1024 * MiB,
      finishedAt: now - 1.5 * HOUR,
      durationSecs: 7.9,
    }),
    entry({
      id: "h3",
      direction: "incoming",
      peer: summary(PEERS[0]!),
      items: ["IMG_2041.jpg", "IMG_2042.jpg", "VID_2046.mp4"],
      fileCount: 3,
      totalBytes: 1.43 * 1024 * MiB,
      finishedAt: now - 3 * HOUR,
      savedPath: "C:\\Users\\demo\\Downloads\\FastFile\\IMG_2041.jpg",
      durationSecs: 3.6,
    }),
    entry({
      id: "h4",
      direction: "outgoing",
      peer: summary(PEERS[2]!),
      items: ["presentation.key"],
      fileCount: 1,
      outcome: "declined",
      errorKind: "rejected",
      error: "the receiver declined",
      finishedAt: now - 26 * HOUR,
      durationSecs: null,
    }),
    entry({
      id: "h5",
      direction: "outgoing",
      peer: summary(PEERS[0]!),
      items: ["CV.pdf"],
      fileCount: 1,
      text: "Here is my CV, let me know what you think 🙂",
      totalBytes: 240 * 1024,
      finishedAt: now - 27 * HOUR,
      durationSecs: 0.3,
    }),
  ];
}

export function createMockBackend(): Backend {
  const params = new URLSearchParams(location.search);
  const scene = params.get("scene");
  /** Progress fraction at which simulated transfers stop (screenshots). */
  let cancelScan = () => {};
  const freezeAt = scene === "transfers" ? 0.62 : null;

  const handlers = new Map<string, Set<(payload: never) => void>>();
  const pairing = new Map<string, (ok: boolean) => void>();
  const sendsCancelled = new Set<string>();
  const answers = new Map<string, (accept: boolean) => void>();
  const receiving = new Set<string>();
  let visible: DiscoveredPeer[] = [];
  let trusted: TrustedDevice[] = [
    { fingerprint: PEERS[1]!.fingerprint, alias: "ThinkPad X1", deviceType: "laptop", addedAt: "2026-11-02T18:20:00Z" },
  ];
  let settings: Settings = {
    alias: null,
    downloadDirectory: null,
    autoAcceptTrusted: false,
    notifications: true,
    closeToTray: true,
    keepHistory: true,
    checkUpdates: true,
    language: "system",
  };
  let history = seedHistory();
  let clipboard = LINK;

  function record(entry: Omit<HistoryEntry, "finishedAt">) {
    if (!settings.keepHistory) return;
    const added = { ...entry, finishedAt: Date.now() };
    history = [added, ...history];
    emit("history-added", added);
  }

  function emit<E extends keyof BackendEvents>(event: E, payload: BackendEvents[E]) {
    handlers.get(event)?.forEach((handler) => (handler as Handler<E>)(payload));
  }

  async function progress(total: number, names: string[], onTick: (p: Progress) => void, isCancelled: () => boolean) {
    const started = performance.now();
    for (;;) {
      await sleep(100);
      if (isCancelled()) throw cancelled();
      const elapsed = (performance.now() - started) / 1000;
      let done = Math.min(total, elapsed * SPEED);
      if (freezeAt !== null) done = Math.min(done, total * freezeAt);
      const fileIndex = Math.min(names.length - 1, Math.floor((done / total) * names.length));
      onTick({
        transferredBytes: done,
        totalBytes: total,
        fileIndex,
        fileName: names[fileIndex] ?? "",
        bytesPerSecond: SPEED * (0.94 + Math.random() * 0.1),
        etaSeconds: (total - done) / SPEED,
      });
      if (done >= total) return (performance.now() - started) / 1000;
    }
  }

  // Devices show up one by one, like on a real network.
  PEERS.forEach((p, i) => {
    if (scene === "empty") return;
    setTimeout(
      () => {
        visible = [...visible, p];
        emit("peer-found", p);
      },
      scene ? 0 : 700 + i * 900,
    );
  });

  async function simulateIncoming(from: DiscoveredPeer, files: FileMeta[], sas: string, resumableBytes = 0, text: string | null = null) {
    const id = crypto.randomUUID();
    const totalBytes = files.reduce((sum, f) => sum + f.size, 0);
    const isTrusted = trusted.some((t) => t.fingerprint === from.fingerprint);
    const previews = files.filter((f) => isPhoto(f.name)).map((f) => ({ fileIndex: f.index, jpeg: demoPhoto(f.index) }));
    const hasDetails = text !== null || previews.length > 0;
    const request = { id, peer: summary(from), hasDetails, files, totalBytes, resumableBytes, sas, trusted: isTrusted };
    // Like the engine: a new device's details follow once its user has confirmed the code.
    if (hasDetails) setTimeout(() => emit("incoming-details", { id, text, previews }), isTrusted ? 80 : 900);
    const base = { id, direction: "incoming" as const, peer: summary(from), items: files.map((f) => f.name.split("/")[0]!), fileCount: files.length, text, totalBytes };
    const none = { errorKind: null, error: null, savedPath: null, durationSecs: null };
    let accept = isTrusted && settings.autoAcceptTrusted;
    if (accept) emit("incoming-accepted", request);
    else
      accept = await new Promise<boolean>((resolve) => {
        answers.set(id, resolve);
        emit("incoming-request", request);
      });
    answers.delete(id);
    if (!accept) {
      record({ ...base, ...none, outcome: "declined" });
      return emit("receive-completed", { peer: summary(from), result: { outcome: "rejected", transferId: id } });
    }

    receiving.add(id);
    try {
      const names = files.map((f) => f.name);
      const duration =
        files.length === 0 ? 0.05 : await progress(totalBytes, names, (p) => emit("receive-progress", { transferId: id, ...p }), () => !receiving.has(id));
      const saved = files.map((f) => ({ name: f.name, size: f.size, sha256: "", path: `/home/demo/Downloads/FastFile/${f.name}` }));
      record({ ...base, ...none, outcome: "completed", savedPath: saved[0]?.path ?? null, durationSecs: duration });
      emit("receive-completed", {
        peer: summary(from),
        result: { outcome: "completed", transferId: id, text, totalBytes, resumedBytes: resumableBytes, durationSecs: duration, files: saved },
      });
    } catch {
      record({ ...base, ...none, outcome: "cancelled", errorKind: "cancelled", error: "cancelled: by the user" });
      emit("receive-failed", { peer: summary(from), transferId: id, error: "cancelled: by the user", kind: "cancelled" });
    } finally {
      receiving.delete(id);
    }
  }

  if (scene === "incoming") setTimeout(() => void simulateIncoming(PEERS[0]!, PHOTOS, "482 913"), 50);
  if (scene === "resume") setTimeout(() => void simulateIncoming(PEERS[0]!, VIDEO, "482 913", 2.7 * 1024 * MiB), 50);
  if (scene === "queue") {
    setTimeout(() => void simulateIncoming(PEERS[0]!, PHOTOS, "482 913"), 50);
    setTimeout(() => void simulateIncoming(PEERS[2]!, SLIDES, "190 664"), 80);
  }
  if (scene === "text") setTimeout(() => void simulateIncoming(PEERS[0]!, [], "482 913", 0, LINK), 50);
  if (!scene) setTimeout(() => void simulateIncoming(PEERS[0]!, PHOTOS, "482 913"), 9000);
  if (!scene) setTimeout(() => void simulateIncoming(PEERS[0]!, [], "482 913", 0, LINK), 24000);

  async function simulateSend(transferId: string, target: DiscoveredPeer, names: string[], text: string | null): Promise<SendSummary> {
    const { fingerprint } = target;
    const state = (s: BackendEvents["send-state"]["state"]) => emit("send-state", { transferId, state: s });
    const check = () => {
      if (sendsCancelled.has(transferId)) throw cancelled();
    };

    state("connecting");
    await sleep(250);
    state("handshake");
    await sleep(300);
    check();
    if (!trusted.some((t) => t.fingerprint === fingerprint)) {
      const ok = await new Promise<boolean>((resolve) => {
        pairing.set(transferId, resolve);
        emit("pairing-request", { transferId, peer: summary(target), sas: "731 052" });
      });
      if (!ok) throw cancelled("cancelled: pairing codes did not match");
    }
    state("awaiting-decision");
    await sleep(scene ? 0 : 1600);
    check();
    if (target.device.deviceType === "tablet") {
      throw { kind: "rejected", message: "the receiver declined: declined by the user" } satisfies TransferError;
    }

    state("transferring");
    const total = names.reduce((sum, name) => sum + fakeSize(name), 0) + new TextEncoder().encode(text ?? "").length;
    const duration =
      names.length === 0 ? 0.05 : await progress(total, names, (p) => emit("send-progress", { transferId, ...p }), () => sendsCancelled.has(transferId));
    if (!trusted.some((t) => t.fingerprint === fingerprint)) {
      const added = { fingerprint, alias: target.device.alias, deviceType: target.device.deviceType, addedAt: new Date().toISOString() };
      trusted = [...trusted, added];
    }
    const files = names.map((name) => ({ name, size: fakeSize(name), sha256: "", path: null }));
    return { transferId, totalBytes: total, resumedBytes: 0, durationSecs: duration, files };
  }

  return {
    kind: "mock",
    identity: async () => ({
      alias: settings.alias ?? "Studio PC",
      fingerprint: "3f2a91c07be4d01a8e6b5c4d3e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f",
      platform: params.get("platform") ?? "windows",
      downloadDirectory: settings.downloadDirectory ?? "C:\\Users\\demo\\Downloads\\FastFile",
      keyLocation: "vault",
    }),
    peers: async () => visible,

    async send(transferId, fingerprint, paths, text): Promise<SendSummary> {
      const target = PEERS.find((p) => p.fingerprint === fingerprint);
      if (!target) throw { kind: "connection", message: "the device is no longer on the network" } satisfies TransferError;
      const names = paths.map((p) => p.split(/[\\/]/).pop() ?? p);
      const base = { id: transferId, direction: "outgoing" as const, peer: summary(target), items: names, fileCount: names.length, text };
      try {
        const result = await simulateSend(transferId, target, names, text);
        record({ ...base, totalBytes: result.totalBytes, outcome: "completed", errorKind: null, error: null, savedPath: null, durationSecs: result.durationSecs });
        return result;
      } catch (error) {
        const { kind, message } = error as TransferError;
        const outcome = kind === "rejected" ? "declined" : kind === "cancelled" ? "cancelled" : "failed";
        record({ ...base, totalBytes: 0, outcome, errorKind: kind, error: message, savedPath: null, durationSecs: null });
        throw error;
      }
    },

    async cancelSend(transferId) {
      sendsCancelled.add(transferId);
      pairing.get(transferId)?.(false);
      pairing.delete(transferId);
    },
    async confirmPairing(transferId, confirmed) {
      pairing.get(transferId)?.(confirmed);
      pairing.delete(transferId);
    },
    async respondIncoming(id, accept) {
      answers.get(id)?.(accept);
    },
    async cancelReceive(transferId) {
      return receiving.delete(transferId);
    },
    trustedDevices: async () => trusted,
    async untrust(fingerprint) {
      const before = trusted.length;
      trusted = trusted.filter((t) => t.fingerprint !== fingerprint);
      return trusted.length !== before;
    },
    getSettings: async () => settings,
    async saveSettings(next) {
      const alias = next.alias?.trim().slice(0, 64) || null;
      settings = { ...next, alias };
      return settings;
    },
    startPairing: async () => ({ link: DEMO_PAIRING_LINK, svg: DEMO_PAIRING_SVG }),
    stopPairing: async () => console.info("[mock] stop pairing"),
    async pair(link) {
      await sleep(900);
      if (!link.startsWith("fastfile://pair?")) throw { kind: "protocol", message: "this is not a FastFile QR code" } satisfies TransferError;
      const desktop = PEERS[1]!;
      if (!trusted.some((t) => t.fingerprint === desktop.fingerprint)) {
        trusted = [...trusted, { fingerprint: desktop.fingerprint, alias: desktop.device.alias, deviceType: desktop.device.deviceType, addedAt: new Date().toISOString() }];
      }
      return summary(desktop);
    },
    scanQr: (onCamera) =>
      new Promise((resolve, reject) => {
        onCamera();
        cancelScan = () => reject(new Error("cancelled"));
        if (scene !== "scan") setTimeout(() => resolve(DEMO_PAIRING_LINK), 600);
      }),
    cancelScan: async () => cancelScan(),
    history: async () => history,
    clearHistory: async () => {
      history = [];
    },
    reveal: async (path) => console.info("[mock] reveal", path),
    openLink: async (url) => void window.open(url, "_blank", "noopener"),
    readClipboard: async () => clipboard || null,
    pasteImage: async (name) => `C:\\Users\\demo\\AppData\\Local\\dev.fastfile.app\\clipboard\\${name}.png`,
    writeClipboard: async (text) => {
      clipboard = text;
      await navigator.clipboard?.writeText(text).catch(() => undefined);
    },
    appVersion: async () => "0.1.0",
    async checkUpdate() {
      // Only the demo and the "update" screenshot show the banner.
      if (scene && scene !== "update") return null;
      await sleep(scene ? 0 : 700);
      return { version: "0.2.0", notes: "Sending texts and the clipboard, transfer history, sending to several devices at once." };
    },
    async installUpdate() {
      const total = 9.4 * MiB;
      for (let downloaded = 0; downloaded < total; downloaded += 0.6 * MiB) {
        emit("update-progress", { downloaded, total });
        await sleep(120);
      }
      emit("update-progress", { downloaded: total, total });
      await sleep(400);
      location.reload();
    },
    openDownloads: async () => console.info("[mock] open downloads"),
    pickFiles: async () =>
      ["C:\\Users\\demo\\Videos\\vacation-2026.mp4", "C:\\Users\\demo\\Documents\\CV.pdf"].map((path) => ({ path, name: baseName(path) })),
    sharedFiles: async () => [],
    pickFolder: async () => "C:\\Users\\demo\\Pictures\\Mountains",

    async on(event, handler) {
      const set = handlers.get(event) ?? new Set();
      set.add(handler as (payload: never) => void);
      handlers.set(event, set);
      return () => set.delete(handler as (payload: never) => void);
    },

    async onDragDrop(handler: (event: DropEvent) => void) {
      // The browser hides real paths; file names stand in for them.
      const over = (e: DragEvent) => {
        e.preventDefault();
        handler({ type: "over", x: e.clientX, y: e.clientY });
      };
      const leave = (e: DragEvent) => {
        if (!e.relatedTarget) handler({ type: "leave" });
      };
      const drop = (e: DragEvent) => {
        e.preventDefault();
        const paths = Array.from(e.dataTransfer?.files ?? [], (file) => file.name);
        handler({ type: "drop", x: e.clientX, y: e.clientY, paths });
      };
      window.addEventListener("dragover", over);
      window.addEventListener("dragleave", leave);
      window.addEventListener("drop", drop);
      return () => {
        window.removeEventListener("dragover", over);
        window.removeEventListener("dragleave", leave);
        window.removeEventListener("drop", drop);
      };
    },
  };
}
