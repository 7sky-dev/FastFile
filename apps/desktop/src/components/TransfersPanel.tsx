import { ArrowDownLeft, ArrowUpRight, Check, Copy, ExternalLink, FolderOpen, Inbox, MessageSquareText, ShieldCheck, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";

import { backend } from "../lib/backend";
import { formatBytes, formatDuration, formatSpeed, fraction } from "../lib/format";
import { language, t } from "../lib/i18n";
import { useIsMobile } from "../lib/platform";
import { asLink, preview } from "../lib/text";
import { cancel, copyText } from "../store/actions";
import { isFinished, type Transfer, useTransfers } from "../store/transfers";
import { IconButton } from "./Button";
import { DeviceAvatar } from "./DeviceIcon";

export function TransfersPanel() {
  const transfers = useTransfers((s) => s.transfers);
  const anyFinished = transfers.some((transfer) => isFinished(transfer.status));

  return (
    <section className="card flex min-h-56 shrink-0 flex-col overflow-hidden md:min-h-0 md:flex-1 md:shrink">
      <div className="flex h-12 shrink-0 items-center justify-between px-5">
        <h2 className="text-sm font-semibold">{t("transfers.title")}</h2>
        {anyFinished && (
          <button type="button" onClick={useTransfers.getState().clearFinished} className="text-muted hover:text-fg cursor-pointer text-xs">
            {t("transfers.clearFinished")}
          </button>
        )}
      </div>
      {transfers.length === 0 ? (
        <div className="text-muted flex flex-1 flex-col items-center justify-center gap-3 pb-6 text-center text-[13px]">
          <Inbox className="size-8 opacity-50" strokeWidth={1.5} />
          {t("transfers.empty")}
        </div>
      ) : (
        <ul className="flex-1 space-y-2 overflow-y-auto px-3 pb-3">
          <AnimatePresence initial={false}>
            {transfers.map((transfer) => (
              <motion.li key={transfer.id} layout initial={{ opacity: 0, y: -8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, x: 24 }}>
                <TransferRow transfer={transfer} />
              </motion.li>
            ))}
          </AnimatePresence>
        </ul>
      )}
    </section>
  );
}

function TransferRow({ transfer }: { transfer: Transfer }) {
  const { peer, status, progress, direction } = transfer;
  const finished = isFinished(status);
  const mobile = useIsMobile();
  const total = progress?.totalBytes ?? transfer.totalBytes ?? 0;
  const done = status === "completed" ? total : (progress?.transferredBytes ?? 0);
  const ratio = status === "completed" ? 1 : fraction(done, total);
  const Arrow = direction === "outgoing" ? ArrowUpRight : ArrowDownLeft;
  const firstSaved = transfer.files?.find((file) => file.path)?.path;

  return (
    <div className="border-line/70 rounded-xl border p-3">
      <div className="flex items-center gap-3">
        <div className="relative">
          <DeviceAvatar type={peer.deviceType} fingerprint={peer.fingerprint} />
          <span className="bg-surface border-line absolute -right-1 -bottom-1 flex size-5 items-center justify-center rounded-full border">
            <Arrow className={`size-3 ${direction === "outgoing" ? "text-accent" : "text-success"}`} strokeWidth={2.5} />
          </span>
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-baseline gap-2">
            <span className="truncate text-sm font-medium">{label(transfer)}</span>
            <span className="text-muted shrink-0 text-xs">
              {t(direction === "outgoing" ? "transfers.to" : "transfers.from", { name: peer.alias })}
            </span>
          </div>
          <StatusLine transfer={transfer} />
        </div>
        {!finished && (
          <IconButton label={t("transfers.cancel")} onClick={() => cancel(transfer)}>
            <X className="size-4" />
          </IconButton>
        )}
        {finished && firstSaved && !mobile && (
          <IconButton label={t("transfers.show")} onClick={() => void backend.reveal(firstSaved)}>
            <FolderOpen className="size-4" />
          </IconButton>
        )}
        {finished && (
          <IconButton label={t("transfers.dismiss")} onClick={() => useTransfers.getState().dismiss(transfer.id)}>
            <X className="size-4" />
          </IconButton>
        )}
      </div>
      {transfer.text && <TextLine text={transfer.text} />}
      {(status === "transferring" || status === "completed") && transfer.items.length > 0 && (
        <div className="bg-surface-2 mt-3 h-1.5 overflow-hidden rounded-full">
          <motion.div
            className={`h-full rounded-full ${status === "completed" ? "bg-success" : "gradient-accent"}`}
            initial={false}
            animate={{ width: `${ratio * 100}%` }}
            transition={{ ease: "linear", duration: 0.15 }}
          />
        </div>
      )}
    </div>
  );
}

/** A sent or received text, with Copy (and Open for a link). */
function TextLine({ text }: { text: string }) {
  const link = asLink(text);
  return (
    <div className="bg-surface-2 mt-2.5 flex items-center gap-2 rounded-lg py-1 pr-1 pl-2.5">
      <MessageSquareText className="text-accent size-3.5 shrink-0" />
      <p className="min-w-0 flex-1 truncate text-[13px] select-text" title={text}>
        {preview(text, 120)}
      </p>
      {link && (
        <IconButton label={t("text.open")} className="size-7" onClick={() => void backend.openLink(link)}>
          <ExternalLink className="size-3.5" />
        </IconButton>
      )}
      <IconButton label={t("text.copy")} className="size-7" onClick={() => void copyText(text)}>
        <Copy className="size-3.5" />
      </IconButton>
    </div>
  );
}

function label({ items, text }: Transfer) {
  if (items.length === 0) return text ? t("text.message") : "";
  if (items.length === 1) return items[0];
  return `${items[0]} ${t("incoming.more", { count: items.length - 1 })}`;
}

function StatusLine({ transfer }: { transfer: Transfer }) {
  const { status, progress } = transfer;
  const base = "mt-0.5 flex items-center gap-1.5 text-xs tabular";

  switch (status) {
    case "transferring": {
      if (!progress) return <p className={`${base} text-muted`}>{t("status.transferring")}…</p>;
      return (
        <p className={`${base} text-muted`}>
          <span className="text-fg font-medium">{Math.floor(fraction(progress.transferredBytes, progress.totalBytes) * 100)}%</span>
          <span>·</span>
          <span>
            {formatBytes(progress.transferredBytes, language)} / {formatBytes(progress.totalBytes, language)}
          </span>
          <span>·</span>
          <span>{formatSpeed(progress.bytesPerSecond, language)}</span>
          <span>·</span>
          <span>{t("transfers.eta", { time: formatDuration(progress.etaSeconds) })}</span>
        </p>
      );
    }
    case "completed":
      if (transfer.items.length === 0) {
        return (
          <p className={`${base} text-success`}>
            <Check className="size-3.5" strokeWidth={2.5} />
            {t(transfer.direction === "outgoing" ? "text.delivered" : "text.received")}
          </p>
        );
      }
      return (
        <p className={`${base} text-success`}>
          <Check className="size-3.5" strokeWidth={2.5} />
          {t("status.completed")}
          <span className="text-muted">
            · {t("transfers.took", { size: formatBytes(transfer.totalBytes ?? 0, language), time: formatDuration(transfer.durationSecs) })} ·
          </span>
          {(transfer.resumedBytes ?? 0) > 0 && (
            <span className="text-muted" title={t("transfers.resumedHint", { size: formatBytes(transfer.resumedBytes ?? 0, language) })}>
              {t("transfers.resumed")} ·
            </span>
          )}
          <ShieldCheck className="text-muted size-3.5" />
          <span className="text-muted">{t("status.verified")}</span>
        </p>
      );
    case "declined":
      return <p className={`${base} text-warning`}>{t("error.rejected", { name: transfer.peer.alias })}</p>;
    case "cancelled":
      return <p className={`${base} text-muted`}>{t("status.cancelled")}</p>;
    case "failed":
      return (
        <p className={`${base} text-danger`} title={transfer.error}>
          {transfer.errorKind ? t(`error.${transfer.errorKind}`, { name: transfer.peer.alias }) : transfer.error}
        </p>
      );
    default:
      return (
        <p className={`${base} text-muted`}>
          <span className="border-accent size-3 animate-spin rounded-full border-2 border-t-transparent" />
          {t(`status.${status}`)}
        </p>
      );
  }
}
