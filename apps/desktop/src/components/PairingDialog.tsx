import { Info } from "lucide-react";

import { t } from "../lib/i18n";
import { confirmPairing } from "../store/actions";
import { useTransfers } from "../store/transfers";
import { Button } from "./Button";
import { DeviceAvatar } from "./DeviceIcon";
import { Dialog, SasCode } from "./Dialog";

/** Sender side of pairing: both screens show the same code, the user confirms they match. */
export function PairingDialog() {
  const prompt = useTransfers((s) => s.pairings[0] ?? null);
  const waiting = useTransfers((s) => s.pairings.length - 1);
  const name = prompt?.peer.alias ?? "";

  return (
    <Dialog open={prompt !== null} title={t("pairing.title", { name })} onDismiss={() => confirmPairing(false)}>
      {prompt && (
        <>
          <div className="flex flex-col items-center text-center">
            <DeviceAvatar type={prompt.peer.deviceType} fingerprint={prompt.peer.fingerprint} size="lg" />
            <p className="mt-3 text-lg font-semibold tracking-tight">{t("pairing.title", { name })}</p>
            <p className="text-muted mt-1 text-[13px] leading-relaxed">{t("pairing.body", { name })}</p>
          </div>
          <div className="mt-5">
            <SasCode code={prompt.sas} />
          </div>
          <p className="text-muted mt-4 flex gap-2 text-xs leading-relaxed">
            <Info className="mt-0.5 size-3.5 shrink-0" />
            {t("pairing.remember")}
          </p>
          {waiting > 0 && <p className="text-accent mt-2 text-center text-xs font-medium">{t("incoming.queued", { count: waiting })}</p>}
          <div className="mt-5 grid grid-cols-2 gap-2">
            <Button size="lg" variant="danger" onClick={() => confirmPairing(false)}>
              {t("pairing.mismatch")}
            </Button>
            <Button size="lg" variant="primary" autoFocus onClick={() => confirmPairing(true)}>
              {t("pairing.match")}
            </Button>
          </div>
        </>
      )}
    </Dialog>
  );
}
