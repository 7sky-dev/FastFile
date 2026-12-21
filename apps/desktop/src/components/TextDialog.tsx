import { ClipboardPaste, MessageSquareText } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { backend } from "../lib/backend";
import { formatBytes } from "../lib/format";
import { language, t } from "../lib/i18n";
import { MAX_TEXT_BYTES, textBytes, useSelection } from "../store/selection";
import { useUi } from "../store/ui";
import { Button } from "./Button";
import { Dialog } from "./Dialog";

/** Writes or pastes the text that goes along with the files (or alone). */
export function TextDialog() {
  const { textOpen: open, setTextOpen } = useUi();
  const current = useSelection((s) => s.text);
  const [draft, setDraft] = useState("");
  const area = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    if (!open) return;
    setDraft(current ?? "");
    // After the dialog's entrance, so the caret lands at the end.
    const timer = setTimeout(() => area.current?.focus(), 30);
    return () => clearTimeout(timer);
  }, [open, current]);

  const bytes = textBytes(draft);
  const tooLong = bytes > MAX_TEXT_BYTES;
  const close = () => setTextOpen(false);
  const save = () => {
    if (tooLong) return;
    useSelection.getState().setText(draft);
    close();
  };
  async function paste() {
    const text = await backend.readClipboard();
    if (text) setDraft(text);
    area.current?.focus();
  }

  return (
    <Dialog open={open} title={t("text.title")} onDismiss={close}>
      <div className="flex items-center gap-3">
        <span className="bg-accent-soft text-accent flex size-9 items-center justify-center rounded-xl">
          <MessageSquareText className="size-[18px]" />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-[15px] font-semibold">{t("text.title")}</p>
          <p className="text-muted text-xs">{t("text.hint")}</p>
        </div>
      </div>
      <textarea
        ref={area}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => (e.ctrlKey || e.metaKey) && e.key === "Enter" && save()}
        placeholder={t("text.placeholder")}
        rows={7}
        className="bg-surface-2 border-line focus:border-accent mt-4 w-full resize-none rounded-xl border p-3 text-sm leading-relaxed outline-none select-text"
      />
      <div className="mt-2 flex items-center gap-2">
        <Button size="sm" variant="ghost" onClick={() => void paste()}>
          <ClipboardPaste className="size-3.5" /> {t("text.paste")}
        </Button>
        <span className={`ml-auto text-xs tabular ${tooLong ? "text-danger font-medium" : "text-muted"}`}>
          {tooLong ? t("text.tooLong", { max: formatBytes(MAX_TEXT_BYTES, language) }) : formatBytes(bytes, language)}
        </span>
      </div>
      <div className="mt-5 grid grid-cols-2 gap-2">
        <Button size="lg" onClick={close}>
          {t("text.cancel")}
        </Button>
        <Button size="lg" variant="primary" disabled={tooLong} onClick={save}>
          {draft.trim() ? t("text.save") : current ? t("text.remove") : t("text.save")}
        </Button>
      </div>
    </Dialog>
  );
}
