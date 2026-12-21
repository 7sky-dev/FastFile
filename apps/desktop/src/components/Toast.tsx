import { Check } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";

import { t } from "../lib/i18n";
import { useUi } from "../store/ui";

/** A short confirmation at the bottom of the window. */
export function Toast() {
  const toast = useUi((s) => s.toast);
  return (
    <div aria-live="polite" className="pointer-events-none fixed inset-x-0 bottom-[max(1.5rem,env(safe-area-inset-bottom))] z-[60] flex justify-center">
      <AnimatePresence>
        {toast && (
          <motion.div
            key={toast.key}
            initial={{ opacity: 0, y: 12, scale: 0.96 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 6 }}
            className="bg-fg text-bg flex items-center gap-2 rounded-full px-4 py-2 text-[13px] font-medium shadow-xl"
          >
            <Check className="size-4" strokeWidth={2.5} />
            {t(`toast.${toast.message}`)}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
