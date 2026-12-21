import { Check, ChevronRight, ListChecks, Send, ShieldCheck } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";

import { t } from "../lib/i18n";
import type { DiscoveredPeer } from "../lib/types";
import { sendTo, sendToChosen } from "../store/actions";
import { isTrusted, usePeers } from "../store/peers";
import { hasContent, useSelection } from "../store/selection";
import { useUi } from "../store/ui";
import { Button } from "./Button";
import { DeviceAvatar } from "./DeviceIcon";
import { Radar } from "./Radar";

export function DevicePanel() {
  const peers = usePeers((s) => s.peers);
  const { multiSelect, setMultiSelect } = useUi();
  // Several devices only make sense when there are several to pick from.
  const canPickSeveral = peers.length > 1;

  return (
    <section className="card flex min-h-72 shrink-0 flex-col overflow-hidden md:min-h-0 md:shrink">
      <div className="flex h-12 items-center gap-2 px-5 pt-2">
        <h2 className="mr-auto text-sm font-semibold">{multiSelect ? t("peers.pickSeveral") : t("peers.title")}</h2>
        {peers.length > 0 && !multiSelect && (
          <span className="text-muted flex items-center gap-1.5 text-xs">
            <span className="bg-accent size-1.5 animate-pulse rounded-full" />
            {peers.length}
          </span>
        )}
        {(canPickSeveral || multiSelect) && (
          <button
            type="button"
            aria-pressed={multiSelect}
            onClick={() => setMultiSelect(!multiSelect)}
            className={`-mr-2 flex h-8 cursor-pointer items-center gap-1.5 rounded-lg px-2.5 text-xs font-medium transition ${
              multiSelect ? "text-accent bg-accent-soft" : "text-muted hover:text-fg hover:bg-surface-2"
            }`}
          >
            <ListChecks className="size-4" />
            {multiSelect ? t("peers.done") : t("peers.several")}
          </button>
        )}
      </div>

      {peers.length === 0 ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-5 px-8 pb-8 text-center">
          <Radar />
          <div>
            <p className="font-medium">{t("peers.searching")}</p>
            <p className="text-muted mt-1 text-[13px] leading-relaxed">{t("peers.searchingHint")}</p>
          </div>
        </div>
      ) : (
        <ul className="flex-1 space-y-1.5 overflow-y-auto px-3 pb-3">
          <AnimatePresence initial={false}>
            {peers.map((peer) => (
              <motion.li
                key={peer.fingerprint}
                layout
                initial={{ opacity: 0, y: 8, scale: 0.98 }}
                animate={{ opacity: 1, y: 0, scale: 1 }}
                exit={{ opacity: 0, scale: 0.96 }}
              >
                <DeviceCard peer={peer} />
              </motion.li>
            ))}
          </AnimatePresence>
          <li className="text-muted flex items-center justify-center gap-2 py-3 text-xs">
            <span className="border-accent/50 size-3 animate-spin rounded-full border-2 border-t-transparent" />
            {t("peers.searching")}
          </li>
        </ul>
      )}
      <AnimatePresence initial={false}>{multiSelect && <SendToSeveral />}</AnimatePresence>
    </section>
  );
}

/** The bar under the list in multi-select mode. */
function SendToSeveral() {
  const count = useUi((s) => s.chosen.length);
  const ready = useSelection(hasContent);
  return (
    <motion.div
      initial={{ height: 0, opacity: 0 }}
      animate={{ height: "auto", opacity: 1 }}
      exit={{ height: 0, opacity: 0 }}
      className="border-line shrink-0 overflow-hidden border-t"
    >
      <div className="p-3">
        <Button variant="primary" size="lg" className="w-full" disabled={count === 0 || !ready} onClick={sendToChosen}>
          <Send className="size-4" />
          {!ready ? t("peers.pickFirst") : count === 0 ? t("peers.pickDevices") : t("peers.sendToMany", { count })}
        </Button>
      </div>
    </motion.div>
  );
}

function DeviceCard({ peer }: { peer: DiscoveredPeer }) {
  const trusted = usePeers((s) => isTrusted(s.trusted, peer.fingerprint));
  const hasSelection = useSelection(hasContent);
  const { dragging, dropTarget, multiSelect, toggleChosen } = useUi();
  const chosen = useUi((s) => s.chosen.includes(peer.fingerprint));
  const targeted = dropTarget === peer.fingerprint;
  const { alias, deviceType, platform } = peer.device;

  return (
    <button
      type="button"
      data-peer={peer.fingerprint}
      disabled={!multiSelect && !hasSelection && !dragging}
      role={multiSelect ? "checkbox" : undefined}
      aria-checked={multiSelect ? chosen : undefined}
      onClick={() => (multiSelect ? toggleChosen(peer.fingerprint) : sendTo(peer))}
      title={multiSelect ? undefined : hasSelection ? t("peers.sendHere") : t("peers.pickFirst")}
      className={`group flex w-full items-center gap-3 rounded-xl border p-2.5 text-left transition ${
        targeted
          ? "border-accent bg-accent-soft scale-[1.02]"
          : dragging
            ? "border-accent/40 border-dashed"
            : multiSelect && chosen
              ? "border-accent/50 bg-accent-soft cursor-pointer"
              : "hover:bg-surface-2 border-transparent enabled:cursor-pointer"
      }`}
    >
      <DeviceAvatar type={deviceType} fingerprint={peer.fingerprint} />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="truncate text-sm font-medium">{alias}</span>
          {trusted && <ShieldCheck className="text-success size-3.5 shrink-0" aria-label={t("peers.trusted")} />}
        </div>
        <div className="text-muted truncate text-xs">
          {targeted ? t("peers.dropHere") : `${t(`device.${deviceType}`)} · ${platformName(platform)} · ${peer.address}`}
        </div>
      </div>
      {multiSelect && (
        <span
          className={`flex size-5 shrink-0 items-center justify-center rounded-md border-2 transition ${
            chosen ? "gradient-accent border-transparent text-white" : "border-line"
          }`}
        >
          {chosen && <Check className="size-3.5" strokeWidth={3} />}
        </span>
      )}
      {hasSelection && !dragging && !multiSelect && (
        <span className="gradient-accent flex size-7 items-center justify-center rounded-lg text-white opacity-0 transition group-hover:opacity-100">
          <ChevronRight className="size-4" />
        </span>
      )}
    </button>
  );
}

const platforms: Record<string, string> = { windows: "Windows", macos: "macOS", linux: "Linux", android: "Android", ios: "iOS" };
const platformName = (platform: string) => platforms[platform] ?? platform;
