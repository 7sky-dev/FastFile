import { useEffect } from "react";

import { DevicePanel } from "./components/DevicePanel";
import { Header } from "./components/Header";
import { HistorySheet } from "./components/HistorySheet";
import { IncomingDialog } from "./components/IncomingDialog";
import { PairingDialog } from "./components/PairingDialog";
import { QrPairingDialog } from "./components/QrPairingDialog";
import { ScanOverlay } from "./components/ScanOverlay";
import { SendPanel } from "./components/SendPanel";
import { SettingsSheet } from "./components/SettingsSheet";
import { TextDialog } from "./components/TextDialog";
import { Toast } from "./components/Toast";
import { TransfersPanel } from "./components/TransfersPanel";
import { UpdateBanner } from "./components/UpdateBanner";
import { backend } from "./lib/backend";
import { language } from "./lib/i18n";
import { connectBackend } from "./store/actions";
import { useSettings } from "./store/settings";

export function App() {
  useEffect(() => {
    const connected = connectBackend();
    if (import.meta.env.DEV && backend.kind === "mock") void connected.then(() => import("./dev/scenes").then(({ playScene }) => playScene()));
    return () => void connected.then((disconnect) => disconnect());
  }, []);

  // Texts are plain function calls, so a new language needs everything rendered again.
  useSettings((state) => state.settings?.language);
  const current = language;
  useEffect(() => {
    document.documentElement.lang = current;
  }, [current]);
  return <MainWindow key={current} />;
}

function MainWindow() {
  return (
    <div className="flex h-full flex-col pt-[env(safe-area-inset-top)]">
      <Header />
      <UpdateBanner />
      <main className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4 pb-[max(1rem,env(safe-area-inset-bottom))] md:grid md:grid-cols-[minmax(280px,340px)_1fr] md:overflow-visible md:px-6 md:pb-6">
        <DevicePanel />
        {/* On phones the panels stack, files first: pick, then tap a device. */}
        <div className="contents md:flex md:min-h-0 md:flex-col md:gap-4">
          <SendPanel />
          <TransfersPanel />
        </div>
      </main>
      <IncomingDialog />
      <PairingDialog />
      <QrPairingDialog />
      <TextDialog />
      <SettingsSheet />
      <HistorySheet />
      <Toast />
      <ScanOverlay />
    </div>
  );
}
