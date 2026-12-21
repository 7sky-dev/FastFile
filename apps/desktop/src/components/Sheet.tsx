import type { LucideIcon } from "lucide-react";
import { X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { type ReactNode, useEffect } from "react";

import { t } from "../lib/i18n";
import { IconButton } from "./Button";

/** A panel sliding in from the right, full width on phones. Escape and the backdrop close it. */
export function Sheet({
  open,
  onClose,
  title,
  icon: Icon,
  actions,
  children,
}: {
  open: boolean;
  onClose(): void;
  title: string;
  icon: LucideIcon;
  /** Extra buttons next to the close button. */
  actions?: ReactNode;
  children: ReactNode;
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          className="fixed inset-0 z-40 bg-black/25"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          onClick={onClose}
        >
          <motion.aside
            role="dialog"
            aria-label={title}
            className="bg-surface border-line absolute inset-y-0 right-0 flex w-full max-w-[420px] flex-col border-l pt-[env(safe-area-inset-top)] shadow-2xl"
            initial={{ x: "100%" }}
            animate={{ x: 0 }}
            exit={{ x: "100%" }}
            transition={{ type: "spring", duration: 0.4, bounce: 0.1 }}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center gap-3 px-6 pt-5 pb-3">
              <Icon className="text-accent size-5" />
              <h2 className="mr-auto text-[15px] font-semibold">{title}</h2>
              {actions}
              <IconButton label={t("common.close")} onClick={onClose}>
                <X className="size-4" />
              </IconButton>
            </div>
            <div className="flex-1 overflow-y-auto px-6 pb-[max(1.5rem,env(safe-area-inset-bottom))]">{children}</div>
          </motion.aside>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
