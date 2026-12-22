import { useEffect } from "react";
import { createPortal } from "react-dom";

import { t } from "../lib/i18n";
import { useQrPairing } from "../store/qrPairing";
import { Button } from "./Button";

declare global {
  interface Window {
    /** Called by MainActivity.kt on Back; returns whether the page used it. */
    fastfileBack?: () => boolean;
  }
}

/** Phones: what is shown over the camera while scanning a pairing QR code. */
export function ScanOverlay() {
  const scanning = useQrPairing(({ state }) => state.step === "scanning");
  return scanning ? createPortal(<Overlay />, document.body) : null;
}

function Overlay() {
  const cancel = useQrPairing((state) => state.cancelScan);

  useEffect(() => {
    const page = document.documentElement;
    page.classList.add("scanning");
    window.fastfileBack = () => {
      cancel();
      return true;
    };
    return () => {
      page.classList.remove("scanning");
      delete window.fastfileBack;
    };
  }, [cancel]);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("qr.scan")}
      className="visible fixed inset-0 z-50 flex flex-col items-center justify-center overflow-hidden px-6"
    >
      {/* The huge shadow dims the camera everywhere but inside the frame. */}
      <div className="size-64 rounded-3xl border-2 border-white shadow-[0_0_0_200vmax_rgb(0_0_0/0.55)]" />
      <p className="relative mt-6 text-center text-[15px] font-medium text-white">{t("qr.scanHint")}</p>
      <Button
        size="lg"
        className="absolute! bottom-[calc(1.5rem+env(safe-area-inset-bottom))] w-[calc(100%-3rem)] max-w-sm bg-white! text-[#13141b]!"
        onClick={cancel}
      >
        {t("qr.cancel")}
      </Button>
    </div>
  );
}
