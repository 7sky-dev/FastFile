import { File, FilePlus2, Folder, FolderPlus, MessageSquarePlus, MessageSquareText, UploadCloud, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";

import { backend } from "../lib/backend";
import { t } from "../lib/i18n";
import { useIsMobile } from "../lib/platform";
import { preview } from "../lib/text";
import type { Selection } from "../lib/types";
import { hasContent, useSelection } from "../store/selection";
import { useUi } from "../store/ui";
import { Button } from "./Button";

async function addFiles() {
  useSelection.getState().add(await backend.pickFiles(), "file");
}

async function addFolder() {
  const folder = await backend.pickFolder();
  if (folder) useSelection.getState().add([folder], "folder");
}

const openText = () => useUi.getState().setTextOpen(true);

export function SendPanel() {
  const items = useSelection((s) => s.items);
  const text = useSelection((s) => s.text);
  const empty = !useSelection(hasContent);
  const dragging = useUi((s) => s.dragging && s.dropTarget === null);
  // Phones have no drag & drop, and Android's folder picker gives no walkable path.
  const mobile = useIsMobile();

  if (empty) {
    return (
      <section
        className={`card flex flex-col items-center justify-center gap-4 border-2 max-md:order-first border-dashed px-8 py-9 text-center transition ${
          dragging ? "border-accent bg-accent-soft" : "border-line"
        }`}
      >
        <motion.div
          animate={dragging ? { y: -4, scale: 1.08 } : { y: 0, scale: 1 }}
          className="gradient-accent flex size-14 items-center justify-center rounded-2xl text-white shadow-lg shadow-[var(--accent)]/25"
        >
          <UploadCloud className="size-7" strokeWidth={1.75} />
        </motion.div>
        <div>
          <p className="text-[15px] font-semibold">{mobile ? t("send.pickTitle") : t("send.dropTitle")}</p>
          <p className="text-muted mx-auto mt-1 max-w-sm text-[13px] leading-relaxed">
            {mobile ? t("send.pickHint") : t("send.dropHint")}
          </p>
        </div>
        <div className="flex flex-wrap justify-center gap-2">
          <Button variant="primary" onClick={() => void addFiles()}>
            <FilePlus2 className="size-4" /> {t("send.addFiles")}
          </Button>
          {!mobile && (
            <Button onClick={() => void addFolder()}>
              <FolderPlus className="size-4" /> {t("send.addFolder")}
            </Button>
          )}
          <Button onClick={openText}>
            <MessageSquarePlus className="size-4" /> {t("send.addText")}
          </Button>
        </div>
        {!mobile && <p className="text-muted -mt-1 text-xs">{t("send.pasteHint")}</p>}
      </section>
    );
  }

  return (
    <section className={`card p-4 transition max-md:order-first ${dragging ? "border-accent bg-accent-soft" : ""}`}>
      <div className="mb-3 flex flex-wrap items-center gap-2 max-md:gap-y-1">
        <h2 className="mr-auto text-sm font-semibold whitespace-nowrap max-md:basis-full">
          {summary(items.length, text !== null)}
        </h2>
        <Button size="sm" variant="ghost" onClick={() => void addFiles()}>
          <FilePlus2 className="size-3.5" /> {t("send.addFiles")}
        </Button>
        {!mobile && (
          <Button size="sm" variant="ghost" onClick={() => void addFolder()}>
            <FolderPlus className="size-3.5" /> {t("send.addFolder")}
          </Button>
        )}
        {text === null && (
          <Button size="sm" variant="ghost" onClick={openText}>
            <MessageSquarePlus className="size-3.5" /> {t("send.addText")}
          </Button>
        )}
        <Button size="sm" variant="ghost" onClick={useSelection.getState().clear}>
          {t("send.clear")}
        </Button>
      </div>
      <ul className="flex max-h-[104px] flex-wrap gap-2 overflow-y-auto">
        <AnimatePresence initial={false}>
          {text !== null && <TextChip key="text" text={text} />}
          {items.map((item) => (
            <SelectionChip key={item.path} item={item} />
          ))}
        </AnimatePresence>
      </ul>
    </section>
  );
}

function summary(files: number, withText: boolean) {
  if (files === 0) return t("send.textOnly");
  const count = files === 1 ? t("send.countOne") : t("send.count", { count: files });
  return withText ? `${count} ${t("send.plusText")}` : count;
}

/** The text to send: click to edit, × to drop it. */
function TextChip({ text }: { text: string }) {
  return (
    <motion.li
      layout
      initial={{ opacity: 0, scale: 0.9 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.9 }}
      className="bg-accent-soft flex h-9 max-w-full items-center rounded-xl pr-1.5 md:max-w-[320px]"
    >
      <button type="button" title={t("text.edit")} onClick={openText} className="flex h-full min-w-0 cursor-pointer items-center gap-2 pl-3">
        <MessageSquareText className="text-accent size-4 shrink-0" />
        <span className="truncate text-[13px]">{preview(text, 60)}</span>
      </button>
      <button
        type="button"
        aria-label={t("send.remove")}
        onClick={() => useSelection.getState().setText(null)}
        className="text-muted hover:text-fg hover:bg-line/80 ml-1 flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-lg"
      >
        <X className="size-3.5" />
      </button>
    </motion.li>
  );
}

function SelectionChip({ item }: { item: Selection }) {
  const Icon = item.kind === "folder" ? Folder : File;
  return (
    <motion.li
      layout
      initial={{ opacity: 0, scale: 0.9 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.9 }}
      title={item.path}
      className="bg-surface-2 flex h-9 max-w-full md:max-w-[240px] items-center gap-2 rounded-xl pr-1.5 pl-3"
    >
      <Icon className={`size-4 shrink-0 ${item.kind === "folder" ? "text-warning" : "text-accent"}`} />
      <span className="truncate text-[13px]">{item.name}</span>
      <button
        type="button"
        aria-label={t("send.remove")}
        onClick={() => useSelection.getState().remove(item.path)}
        className="text-muted hover:text-fg hover:bg-line/80 flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-lg"
      >
        <X className="size-3.5" />
      </button>
    </motion.li>
  );
}
