import { ArrowDownLeft, ArrowUpRight, Copy, ExternalLink, FolderOpen, History, MessageSquareText, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";

import { backend } from "../lib/backend";
import { groupByDay } from "../lib/days";
import { formatBytes } from "../lib/format";
import { language, t } from "../lib/i18n";
import { useIsMobile } from "../lib/platform";
import { asLink } from "../lib/text";
import type { HistoryEntry } from "../lib/types";
import { copyText } from "../store/actions";
import { useHistory } from "../store/history";
import { useSettings } from "../store/settings";
import { useUi } from "../store/ui";
import { Button, IconButton } from "./Button";
import { DeviceAvatar } from "./DeviceIcon";
import { Sheet } from "./Sheet";

/** Every finished transfer, newest first, grouped by day. */
export function HistorySheet() {
  const { historyOpen: open, setHistoryOpen } = useUi();
  const { entries, load } = useHistory();
  const keepHistory = useSettings((s) => s.settings?.keepHistory ?? true);
  const close = useCallback(() => setHistoryOpen(false), [setHistoryOpen]);

  useEffect(() => {
    if (open) void load();
  }, [open, load]);

  return (
    <Sheet open={open} onClose={close} title={t("history.title")} icon={History} actions={entries.length > 0 && <ClearButton />}>
      {!keepHistory && <p className="bg-surface-2 text-muted mb-4 rounded-xl p-3 text-xs leading-relaxed">{t("history.off")}</p>}
      {entries.length === 0 ? (
        <div className="text-muted flex flex-col items-center gap-3 py-16 text-center text-[13px]">
          <History className="size-8 opacity-50" strokeWidth={1.5} />
          {t("history.empty")}
        </div>
      ) : (
        <div className="space-y-5">
          {groupByDay(entries).map(({ day, entries }) => (
            <section key={day}>
              <h3 className="text-muted mb-2 text-[11px] font-semibold tracking-wider uppercase">{dayLabel(day)}</h3>
              <ul className="space-y-2">
                {entries.map((entry) => (
                  <HistoryRow key={entry.id} entry={entry} />
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </Sheet>
  );
}

/** Two clicks: the first one asks. */
function ClearButton() {
  const [sure, setSure] = useState(false);
  useEffect(() => {
    if (!sure) return;
    const timer = setTimeout(() => setSure(false), 3000);
    return () => clearTimeout(timer);
  }, [sure]);

  if (sure) {
    return (
      <Button size="sm" variant="danger" onClick={() => void useHistory.getState().clear().then(() => setSure(false))}>
        {t("history.clearSure")}
      </Button>
    );
  }
  return (
    <IconButton label={t("history.clear")} className="hover:text-danger" onClick={() => setSure(true)}>
      <Trash2 className="size-4" />
    </IconButton>
  );
}

function HistoryRow({ entry }: { entry: HistoryEntry }) {
  const mobile = useIsMobile();
  const Arrow = entry.direction === "outgoing" ? ArrowUpRight : ArrowDownLeft;
  const link = entry.text ? asLink(entry.text) : null;
  const time = new Date(entry.finishedAt).toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" });

  return (
    <li className="border-line/70 rounded-xl border p-3">
      <div className="flex items-start gap-3">
        <div className="relative shrink-0">
          <DeviceAvatar type={entry.peer.deviceType} fingerprint={entry.peer.fingerprint} />
          <span className="bg-surface border-line absolute -right-1 -bottom-1 flex size-5 items-center justify-center rounded-full border">
            <Arrow className={`size-3 ${entry.direction === "outgoing" ? "text-accent" : "text-success"}`} strokeWidth={2.5} />
          </span>
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-baseline gap-2">
            <span className="truncate text-[13px] font-medium">{entryLabel(entry)}</span>
            <span className="text-muted ml-auto shrink-0 text-[11px] tabular">{time}</span>
          </div>
          <p className="text-muted truncate text-xs">
            {t(entry.direction === "outgoing" ? "transfers.to" : "transfers.from", { name: entry.peer.alias })}
            {entry.totalBytes > 0 && ` · ${formatBytes(entry.totalBytes, language)}`}
            {entry.outcome !== "completed" && <span className={outcomeColor[entry.outcome]}> · {t(`history.${entry.outcome}`)}</span>}
          </p>
        </div>
      </div>

      {entry.text && (
        <div className="bg-surface-2 mt-2.5 flex items-start gap-2 rounded-lg p-2.5">
          <MessageSquareText className="text-accent mt-0.5 size-3.5 shrink-0" />
          <p className="line-clamp-3 min-w-0 flex-1 text-[13px] break-words whitespace-pre-wrap select-text">{entry.text}</p>
          <div className="-my-1 -mr-1 flex shrink-0">
            {link && (
              <IconButton label={t("text.open")} className="size-7" onClick={() => void backend.openLink(link)}>
                <ExternalLink className="size-3.5" />
              </IconButton>
            )}
            <IconButton label={t("text.copy")} className="size-7" onClick={() => void copyText(entry.text ?? "")}>
              <Copy className="size-3.5" />
            </IconButton>
          </div>
        </div>
      )}

      {entry.savedPath && !mobile && entry.outcome === "completed" && (
        <button
          type="button"
          onClick={() => void backend.reveal(entry.savedPath ?? "")}
          className="text-accent mt-2 flex cursor-pointer items-center gap-1.5 text-xs font-medium hover:underline"
        >
          <FolderOpen className="size-3.5" /> {t("transfers.show")}
        </button>
      )}
    </li>
  );
}

const outcomeColor: Record<Exclude<HistoryEntry["outcome"], "completed">, string> = {
  declined: "text-warning",
  cancelled: "text-muted",
  failed: "text-danger",
};

/** "IMG_1.jpg +2 more", "214 files in Mountains" style labels, or the text preview alone. */
export function entryLabel({ items, fileCount, text }: Pick<HistoryEntry, "items" | "fileCount" | "text">): string {
  if (items.length === 0) return text ? t("text.message") : t("history.nothing");
  const first = items[0] ?? "";
  if (items.length === 1) return fileCount > 1 ? `${first} · ${t("transfers.files", { count: fileCount })}` : first;
  return `${first} ${t("incoming.more", { count: items.length - 1 })}`;
}

function dayLabel(day: string) {
  if (day === "today") return t("history.today");
  if (day === "yesterday") return t("history.yesterday");
  const [year, month, date] = day.split("-").map(Number);
  return new Date(year ?? 0, (month ?? 1) - 1, date ?? 1).toLocaleDateString(language, { day: "numeric", month: "long", year: "numeric" });
}
