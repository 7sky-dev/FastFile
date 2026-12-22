import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { open } from "@tauri-apps/plugin-dialog";

import type { PickedFile } from "../types";
import type { Backend } from "./backend";

export function createTauriBackend(): Backend {
  /** Counts camera sessions, so a late cancel never hits a newer one. */
  let scans = 0;
  return {
    kind: "tauri",
    identity: () => invoke("identity"),
    peers: () => invoke("peers"),
    send: (transferId, fingerprint, paths, text) => invoke("send", { transferId, fingerprint, paths, text }),
    cancelSend: (transferId) => invoke("cancel_send", { transferId }),
    confirmPairing: (transferId, confirmed) => invoke("confirm_pairing", { transferId, confirmed }),
    respondIncoming: (id, accept) => invoke("respond_incoming", { id, accept }),
    cancelReceive: (transferId) => invoke("cancel_receive", { transferId }),
    trustedDevices: () => invoke("trusted_devices"),
    untrust: (fingerprint) => invoke("untrust", { fingerprint }),
    getSettings: () => invoke("get_settings"),
    saveSettings: (settings) => invoke("save_settings", { settings }),
    startPairing: () => invoke("start_pairing"),
    stopPairing: () => invoke("stop_pairing"),
    pair: (link) => invoke("pair", { link }),
    async scanQr(onCamera) {
      // Only bundled on phones; loaded on demand so desktops never touch it.
      const scanner = await import("@tauri-apps/plugin-barcode-scanner");
      if ((await scanner.checkPermissions()) !== "granted" && (await scanner.requestPermissions()) !== "granted") {
        throw new Error("camera permission denied");
      }
      scans += 1;
      onCamera();
      // Windowed: the camera is drawn behind the (then transparent) page, so our Cancel is on top.
      const result = await scanner.scan({ formats: [scanner.Format.QRCode], windowed: true });
      return result.content || null;
    },
    async cancelScan() {
      const scanner = await import("@tauri-apps/plugin-barcode-scanner");
      const cancelled = scans;
      await scanner.cancel();
      // The plugin cannot stop a camera that is still starting: ask again once it surely runs,
      // or it would stay on behind the page.
      setTimeout(() => {
        if (scans === cancelled) void scanner.cancel().catch(() => {});
      }, 1500);
    },
    history: () => invoke("history"),
    clearHistory: () => invoke("clear_history"),
    reveal: (path) => invoke("reveal", { path }),
    openLink: (url) => invoke("open_link", { url }),
    async readClipboard() {
      // Rejects when the clipboard holds no text (an image, files).
      return (await readText().catch(() => "")) || null;
    },
    writeClipboard: (text) => writeText(text),
    // Phones have no such command: there it rejects, which means "no image".
    pasteImage: (name) => invoke<string | null>("paste_image", { name }).catch(() => null),
    appVersion: () => getVersion(),
    checkUpdate: () => invoke("check_update"),
    installUpdate: () => invoke("install_update"),
    openDownloads: () => invoke("open_downloads"),

    async pickFiles() {
      return named((await open({ multiple: true, directory: false })) ?? []);
    },
    async sharedFiles() {
      return named(await invoke<string[]>("shared_files"));
    },
    async pickFolder() {
      return open({ multiple: false, directory: true });
    },

    on: (event, handler) => listen(event, (message) => handler(message.payload as never)),

    onDragDrop(handler) {
      // Tauri reports physical pixels; the DOM works in CSS pixels.
      const scale = () => window.devicePixelRatio || 1;
      return getCurrentWebview().onDragDropEvent(({ payload }) => {
        switch (payload.type) {
          case "enter":
          case "over":
            handler({ type: "over", x: payload.position.x / scale(), y: payload.position.y / scale() });
            break;
          case "drop":
            handler({
              type: "drop",
              x: payload.position.x / scale(),
              y: payload.position.y / scale(),
              paths: payload.paths,
            });
            break;
          case "leave":
            handler({ type: "leave" });
            break;
        }
      });
    },
  };
}

/** Android's content URIs carry no readable name; the backend asks the system for it. */
async function named(paths: string[]): Promise<PickedFile[]> {
  if (paths.length === 0) return [];
  const names = await invoke<string[]>("display_names", { paths });
  return paths.map((path, i) => ({ path, name: names[i] ?? path }));
}
