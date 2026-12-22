// Mock-only: puts the UI into a given state from the URL (`?scene=transfers`), so screenshots
// and design reviews do not need clicking. Never loaded inside the app.

import { MotionGlobalConfig } from "motion/react";

import { backend } from "../lib/backend";
import { confirmPairing, sendTo } from "../store/actions";
import { useUpdates } from "../store/updates";
import { usePeers } from "../store/peers";
import { useQrPairing } from "../store/qrPairing";
import { useSelection } from "../store/selection";
import { useTransfers } from "../store/transfers";
import { useUi } from "../store/ui";

let played = false;
const MiB = 1024 * 1024;

export async function playScene() {
  const scene = new URLSearchParams(location.search).get("scene");
  if (!scene || played) return;
  played = true;
  // Headless screenshots do not wait for springs; jump straight to the end state.
  if (scene !== "empty") MotionGlobalConfig.skipAnimations = true;

  await new Promise((resolve) => setTimeout(resolve, 20));
  const peers = await backend.peers();
  const [phone, laptop, tablet] = peers;
  const select = () => {
    useSelection.getState().add(["C:\\Users\\demo\\Videos\\vacation-2026.mp4", "C:\\Users\\demo\\Documents\\CV.pdf"], "file");
    useSelection.getState().add(["C:\\Users\\demo\\Pictures\\Mountains"], "folder");
  };

  switch (scene) {
    case "devices":
      select();
      break;
    case "compose":
      select();
      useSelection.getState().setText("https://github.com/7sky-dev/FastFile");
      useUi.getState().setTextOpen(true);
      break;
    case "multi":
      select();
      useSelection.getState().setText("Photos from the trip, enjoy!");
      useUi.getState().setMultiSelect(true);
      if (phone) useUi.getState().toggleChosen(phone.fingerprint);
      if (laptop) useUi.getState().toggleChosen(laptop.fingerprint);
      break;
    case "history":
      useUi.getState().setHistoryOpen(true);
      break;
    case "update":
      await useUpdates.getState().check();
      break;
    case "drag":
      useUi.getState().setDrag(true, laptop?.fingerprint ?? null);
      break;
    case "pairing":
      select();
      if (phone) sendTo(phone);
      break;
    case "transfers": {
      const { add } = useTransfers.getState();
      if (tablet) {
        add({
          id: "declined",
          direction: "outgoing",
          peer: { fingerprint: tablet.fingerprint, alias: tablet.device.alias, deviceType: tablet.device.deviceType },
          items: ["presentation.key"],
          totalBytes: null,
          status: "declined",
          progress: null,
          startedAt: Date.now() - 60_000,
        });
      }
      if (phone) {
        add({
          id: "link",
          direction: "incoming",
          peer: { fingerprint: phone.fingerprint, alias: phone.device.alias, deviceType: phone.device.deviceType },
          items: [],
          text: "https://github.com/7sky-dev/FastFile/blob/main/docs/PROTOCOL.md",
          totalBytes: 63,
          status: "completed",
          progress: null,
          durationSecs: 0.05,
          startedAt: Date.now() - 90_000,
        });
        add({
          id: "received",
          direction: "incoming",
          peer: { fingerprint: phone.fingerprint, alias: phone.device.alias, deviceType: phone.device.deviceType },
          items: ["IMG_2041.jpg", "IMG_2042.jpg", "VID_2046.mp4"],
          totalBytes: 1.43 * 1024 * MiB,
          status: "completed",
          progress: null,
          durationSecs: 3.6,
          resumedBytes: 0.9 * 1024 * MiB,
          files: [{ name: "IMG_2041.jpg", size: 1, sha256: "", path: "C:\\Users\\demo\\Downloads\\FastFile\\IMG_2041.jpg" }],
          startedAt: Date.now() - 30_000,
        });
      }
      select();
      if (laptop) sendTo(laptop);
      if (phone) {
        // Answer the pairing question as soon as it is asked.
        const stop = useTransfers.subscribe(({ pairings }) => {
          if (pairings.length === 0) return;
          stop();
          confirmPairing(true);
        });
        sendTo(phone, { paths: ["C:\\Users\\demo\\Pictures\\Mountains"], text: null });
      }
      break;
    }
    case "qr":
      await useQrPairing.getState().show();
      break;
    case "scan":
      void useQrPairing.getState().scan();
      break;
    case "qr-paired":
      await useQrPairing.getState().scan();
      break;
    case "settings":
      await new Promise((resolve) => setTimeout(resolve, 20));
      usePeers.getState().setTrusted(await backend.trustedDevices());
      useUi.getState().setSettingsOpen(true);
      break;
  }
}
