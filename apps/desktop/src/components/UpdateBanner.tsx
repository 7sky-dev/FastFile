import { Sparkles, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";

import { formatBytes, fraction } from "../lib/format";
import { language, t } from "../lib/i18n";
import { useUpdates } from "../store/updates";
import { Button, IconButton } from "./Button";

/** Shown under the header when a newer version is out; installing restarts the app. */
export function UpdateBanner() {
  const { status, dismissed, install, dismiss } = useUpdates();
  const visible = (status.step === "available" && !dismissed) || status.step === "installing";

  return (
    <AnimatePresence initial={false}>
      {visible && (
        <motion.div
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          className="shrink-0 overflow-hidden px-4 md:px-6"
        >
          <div className="card border-accent/30 bg-accent-soft mb-4 flex items-center gap-3 px-4 py-3">
            <span className="gradient-accent flex size-8 shrink-0 items-center justify-center rounded-lg text-white">
              <Sparkles className="size-4" />
            </span>
            <div className="min-w-0 flex-1">
              {status.step === "installing" ? (
                <>
                  <p className="text-[13px] font-semibold">{t("updates.installing", { version: status.update.version })}</p>
                  <UpdateProgress downloaded={status.downloaded} total={status.total} />
                </>
              ) : (
                status.step === "available" && (
                  <>
                    <p className="text-[13px] font-semibold">{t("updates.available", { version: status.update.version })}</p>
                    {status.update.notes && <p className="text-muted truncate text-xs">{status.update.notes}</p>}
                  </>
                )
              )}
            </div>
            {status.step === "available" && (
              <>
                <Button size="sm" variant="primary" onClick={() => void install()}>
                  {t("updates.install")}
                </Button>
                <IconButton label={t("updates.later")} onClick={dismiss}>
                  <X className="size-4" />
                </IconButton>
              </>
            )}
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

export function UpdateProgress({ downloaded, total }: { downloaded: number; total: number | null }) {
  return (
    <div className="mt-2">
      <div className="bg-surface-2 h-1.5 overflow-hidden rounded-full">
        <motion.div
          className="gradient-accent h-full rounded-full"
          initial={false}
          animate={{ width: `${total ? fraction(downloaded, total) * 100 : 8}%` }}
        />
      </div>
      <p className="text-muted mt-1 text-[11px] tabular">
        {formatBytes(downloaded, language)}
        {total ? ` / ${formatBytes(total, language)}` : ""}
      </p>
    </div>
  );
}
