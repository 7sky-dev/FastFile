import { Copy, File, Folder, ImageOff, MessageSquareText, RotateCw, ShieldAlert, ShieldCheck } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useState } from "react";

import { formatBytes } from "../lib/format";
import { language, t } from "../lib/i18n";
import type { FileMeta, Preview } from "../lib/types";
import { copyText, respondIncoming } from "../store/actions";
import { useTransfers } from "../store/transfers";
import { Button, IconButton } from "./Button";
import { DeviceAvatar } from "./DeviceIcon";
import { Dialog, SasCode } from "./Dialog";

/** Matches DECISION_WINDOW in src-tauri/src/state.rs. */
const DECISION_SECONDS = 110;
const SHOWN_FILES = 4;
/** Fewer file names when the previews already show what is coming (the dialog must fit). */
const SHOWN_FILES_WITH_PREVIEWS = 2;
/** Thumbnails in one row; the last tile says how many more there are. */
const SHOWN_PREVIEWS = 6;

export function IncomingDialog() {
  const request = useTransfers((s) => s.incoming[0] ?? null);
  const waiting = useTransfers((s) => s.incoming.length - 1);
  const details = useTransfers((s) => (request ? s.details[request.id] : undefined));
  const secondsLeft = useCountdown(request?.receivedAt);
  const text = details?.text ?? null;
  const shownFiles = details?.previews.length ? SHOWN_FILES_WITH_PREVIEWS : SHOWN_FILES;

  return (
    <Dialog open={request !== null} title={t("incoming.title")}>
      {request && (
        <>
          <div className="flex items-center gap-4">
            <DeviceAvatar type={request.peer.deviceType} fingerprint={request.peer.fingerprint} size="lg" />
            <div className="min-w-0">
              <p className="text-muted text-[13px]">{t("incoming.wants", { name: request.peer.alias })}</p>
              <p className="text-lg font-semibold tracking-tight">{headline(request.files, text, request.totalBytes)}</p>
            </div>
          </div>

          {text !== null && (
            <div className="bg-surface-2 mt-5 rounded-xl p-3">
              <div className="flex items-start gap-2.5">
                <MessageSquareText className="text-accent mt-0.5 size-4 shrink-0" />
                <p className="max-h-36 min-w-0 flex-1 overflow-y-auto text-[13px] leading-relaxed break-words whitespace-pre-wrap select-text">
                  {text}
                </p>
                <IconButton label={t("text.copy")} className="-my-1.5 -mr-1.5 size-8" onClick={() => void copyText(text)}>
                  <Copy className="size-3.5" />
                </IconButton>
              </div>
            </div>
          )}

          {details && details.previews.length > 0 && (
            <Previews previews={details.previews} files={request.files} spaced={text === null} />
          )}

          {request.hasDetails && !details && !request.trusted && (
            <p className="text-muted mt-5 flex gap-2 text-[13px] leading-relaxed">
              <ImageOff className="mt-0.5 size-4 shrink-0" />
              {t("incoming.detailsLater")}
            </p>
          )}

          {request.files.length > 0 && (
          <ul className={`bg-surface-2 space-y-1 rounded-xl p-2 ${text !== null || details?.previews.length ? "mt-2" : "mt-5"}`}>
            {groupFiles(request.files)
              .slice(0, shownFiles)
              .map((entry) => (
                <li key={entry.name} className="flex items-center gap-2.5 rounded-lg px-2 py-1.5 text-[13px]">
                  {entry.folder ? <Folder className="text-warning size-4 shrink-0" /> : <File className="text-accent size-4 shrink-0" />}
                  <span className="truncate">{entry.name}</span>
                  <span className="text-muted ml-auto shrink-0 text-xs tabular">{formatBytes(entry.size, language)}</span>
                </li>
              ))}
            {groupFiles(request.files).length > shownFiles && (
              <li className="text-muted px-2 py-1 text-xs">
                {t("incoming.more", { count: groupFiles(request.files).length - shownFiles })}
              </li>
            )}
          </ul>
          )}

          {request.resumableBytes > 0 && (
            <p className="text-accent mt-4 flex items-center gap-2 text-[13px] font-medium">
              <RotateCw className="size-4" />
              {t("incoming.resumable", { size: formatBytes(request.resumableBytes, language) })}
            </p>
          )}

          {request.trusted ? (
            <p className="text-success mt-4 flex items-center gap-2 text-[13px] font-medium">
              <ShieldCheck className="size-4" /> {t("incoming.trustedDevice")}
            </p>
          ) : (
            <div className="mt-5 space-y-3">
              <SasCode code={request.sas} />
              <p className="text-muted flex gap-2 text-[13px] leading-relaxed">
                <ShieldAlert className="text-warning mt-0.5 size-4 shrink-0" />
                {t("incoming.newDevice")}
              </p>
            </div>
          )}

          <div className="mt-6 grid grid-cols-2 gap-2">
            {/* Focus starts on Decline: a stray Enter must never accept files. */}
            <Button size="lg" autoFocus onClick={() => respondIncoming(false)}>
              {t("incoming.decline")}
            </Button>
            <Button size="lg" variant="primary" onClick={() => respondIncoming(true)}>
              {t("incoming.accept")}
            </Button>
          </div>
          <p className="text-muted mt-3 text-center text-xs tabular">
            {t("incoming.expires", { seconds: secondsLeft })}
            {waiting > 0 && <span className="text-accent font-medium"> · {t("incoming.queued", { count: waiting })}</span>}
          </p>
        </>
      )}
    </Dialog>
  );
}

/** Thumbnails of the offered photos, so you know what you are accepting. */
function Previews({ previews, files, spaced }: { previews: Preview[]; files: FileMeta[]; spaced: boolean }) {
  const shown = previews.length > SHOWN_PREVIEWS ? previews.slice(0, SHOWN_PREVIEWS - 1) : previews;
  const hidden = previews.length - shown.length;
  return (
    <ul className={`grid grid-cols-6 gap-1.5 ${spaced ? "mt-5" : "mt-2"}`}>
      {shown.map((preview, position) => {
        const name = files[preview.fileIndex]?.name ?? "";
        return (
          <motion.li
            key={preview.fileIndex}
            initial={{ opacity: 0, scale: 0.94 }}
            animate={{ opacity: 1, scale: 1 }}
            transition={{ delay: position * 0.03 }}
            className="bg-surface-2 aspect-square overflow-hidden rounded-lg"
            title={name}
          >
            <img
              src={`data:image/jpeg;base64,${preview.jpeg}`}
              alt={t("incoming.preview", { name })}
              draggable={false}
              className="size-full object-cover"
            />
          </motion.li>
        );
      })}
      {hidden > 0 && (
        <li className="bg-surface-2 text-muted flex aspect-square items-center justify-center rounded-lg text-xs font-semibold tabular">
          +{hidden}
        </li>
      )}
    </ul>
  );
}

function headline(files: FileMeta[], text: string | null, totalBytes: number) {
  if (files.length === 0) return t("text.message");
  const count = files.length === 1 ? t("transfers.filesOne") : t("transfers.files", { count: files.length });
  const withText = text !== null ? ` ${t("send.plusText")}` : "";
  return `${count}${withText} · ${formatBytes(totalBytes, language)}`;
}

/** Files inside folders are shown as their top-level folder with the summed size. */
function groupFiles(files: FileMeta[]) {
  const entries = new Map<string, { name: string; size: number; folder: boolean }>();
  for (const file of files) {
    const [top, ...rest] = file.name.split("/");
    const name = top ?? file.name;
    const entry = entries.get(name) ?? { name, size: 0, folder: rest.length > 0 };
    entry.size += file.size;
    entries.set(name, entry);
  }
  return [...entries.values()];
}

function useCountdown(since: number | undefined) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (since === undefined) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [since]);
  if (since === undefined) return DECISION_SECONDS;
  return Math.max(0, DECISION_SECONDS - Math.floor((now - since) / 1000));
}
