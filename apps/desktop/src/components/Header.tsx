import { FolderDown, History, Monitor, Moon, QrCode, ScanLine, Settings2, Sun } from "lucide-react";

import logo from "../assets/logo.svg";
import { backend } from "../lib/backend";
import { shortFingerprint } from "../lib/format";
import { t } from "../lib/i18n";
import { useIsMobile } from "../lib/platform";
import { useQrPairing } from "../store/qrPairing";
import { useSettings } from "../store/settings";
import { type Theme, useUi } from "../store/ui";
import { IconButton } from "./Button";

const themes: { value: Theme; icon: typeof Sun; label: () => string }[] = [
  { value: "light", icon: Sun, label: () => t("theme.light") },
  { value: "system", icon: Monitor, label: () => t("theme.system") },
  { value: "dark", icon: Moon, label: () => t("theme.dark") },
];

export function Header() {
  const identity = useSettings((s) => s.identity);
  const setSettingsOpen = useUi((s) => s.setSettingsOpen);
  const setHistoryOpen = useUi((s) => s.setHistoryOpen);
  const mobile = useIsMobile();
  return (
    <header className="flex h-16 shrink-0 items-center gap-3 px-4 md:px-6">
      <img src={logo} alt="" className="size-8" draggable={false} />
      <div className="mr-auto leading-tight">
        <h1 className="text-[15px] font-semibold tracking-tight">FastFile</h1>
        <p className="text-muted hidden text-xs sm:block">{t("app.tagline")}</p>
      </div>

      {identity && (
        <div className="bg-surface border-line mr-1 hidden items-center gap-2.5 rounded-xl border py-1.5 pr-3.5 pl-2.5 sm:flex" title={identity.fingerprint}>
          <span className="relative flex size-2">
            <span className="bg-success absolute inline-flex size-full animate-ping rounded-full opacity-60" />
            <span className="bg-success relative inline-flex size-2 rounded-full" />
          </span>
          <div className="leading-tight">
            <div className="text-[13px] font-medium">{identity.alias}</div>
            <div className="text-muted font-mono text-[10.5px]">{shortFingerprint(identity.fingerprint)}</div>
          </div>
        </div>
      )}

      {mobile ? (
        // Phones scan the code a computer shows; they have no file manager to open.
        <IconButton label={t("qr.scan")} onClick={() => void useQrPairing.getState().scan()}>
          <ScanLine className="size-[18px]" />
        </IconButton>
      ) : (
        <>
          <IconButton label={t("qr.open")} onClick={() => void useQrPairing.getState().show()}>
            <QrCode className="size-[18px]" />
          </IconButton>
          <IconButton label={t("me.downloads")} onClick={() => void backend.openDownloads()}>
            <FolderDown className="size-[18px]" />
          </IconButton>
        </>
      )}
      <IconButton label={t("history.title")} onClick={() => setHistoryOpen(true)}>
        <History className="size-[18px]" />
      </IconButton>
      <IconButton label={t("settings.title")} onClick={() => setSettingsOpen(true)}>
        <Settings2 className="size-[18px]" />
      </IconButton>
      {!mobile && <ThemeSwitch />}
    </header>
  );
}

function ThemeSwitch() {
  const { theme, setTheme } = useUi();
  return (
    <div role="radiogroup" className="bg-surface-2 flex rounded-xl p-1">
      {themes.map(({ value, icon: Icon, label }) => (
        <button
          key={value}
          type="button"
          role="radio"
          aria-checked={theme === value}
          aria-label={label()}
          title={label()}
          onClick={() => setTheme(value)}
          className={`flex size-7 cursor-pointer items-center justify-center rounded-lg transition ${
            theme === value ? "bg-surface text-fg shadow-sm" : "text-muted hover:text-fg"
          }`}
        >
          <Icon className="size-4" />
        </button>
      ))}
    </div>
  );
}
