import { FolderOpen, KeyRound, RefreshCw, Settings2, ShieldCheck, Trash2 } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useState } from "react";

import { backend } from "../lib/backend";
import { shortFingerprint } from "../lib/format";
import { language, t } from "../lib/i18n";
import type { LanguageChoice } from "../lib/types";
import { useIsMobile } from "../lib/platform";
import { refreshTrusted } from "../store/actions";
import { usePeers } from "../store/peers";
import { useSettings } from "../store/settings";
import { useUi } from "../store/ui";
import { useUpdates } from "../store/updates";
import { Button, IconButton } from "./Button";
import { DeviceAvatar } from "./DeviceIcon";
import { Sheet } from "./Sheet";
import { Switch } from "./Switch";
import { UpdateProgress } from "./UpdateBanner";

/** Side sheet: device name, where files go, behaviour, updates and the paired devices. */
export function SettingsSheet() {
  const { settingsOpen: open, setSettingsOpen } = useUi();
  const close = useCallback(() => setSettingsOpen(false), [setSettingsOpen]);
  const mobile = useIsMobile();

  useEffect(() => {
    if (open) void refreshTrusted();
  }, [open]);

  return (
    <Sheet open={open} onClose={close} title={t("settings.title")} icon={Settings2}>
      <div className="space-y-6">
        <DeviceSection />
        <ReceivingSection />
        <AppSection />
        {!mobile && <UpdatesSection />}
        <TrustedSection />
      </div>
    </Sheet>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section>
      <h3 className="text-muted mb-2 text-[11px] font-semibold tracking-wider uppercase">{title}</h3>
      {children}
    </section>
  );
}

function DeviceSection() {
  const { identity, settings, save, error } = useSettings();
  const [alias, setAlias] = useState(settings?.alias ?? "");
  useEffect(() => setAlias(settings?.alias ?? ""), [settings?.alias]);
  if (!identity || !settings) return null;

  const commit = () => {
    if ((settings.alias ?? "") !== alias.trim()) void save({ alias: alias.trim() || null });
  };
  return (
    <Section title={t("settings.device")}>
      <label className="text-[13px] font-medium" htmlFor="alias">
        {t("settings.alias")}
      </label>
      <input
        id="alias"
        value={alias}
        maxLength={64}
        placeholder={identity.alias}
        onChange={(e) => setAlias(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
        className="bg-surface-2 border-line focus:border-accent mt-1.5 h-10 w-full rounded-xl border px-3 text-sm outline-none select-text"
      />
      <p className="text-muted mt-1 text-xs">{t("settings.aliasHint")}</p>
      {error && <p className="text-danger mt-2 text-xs">{error}</p>}

      <div className="bg-surface-2 mt-4 space-y-2 rounded-xl p-3 text-xs">
        <div className="flex items-center gap-2">
          <ShieldCheck className="text-muted size-3.5" />
          <span className="text-muted shrink-0">{t("me.fingerprint")}</span>
          <span className="ml-auto font-mono select-text">{shortFingerprint(identity.fingerprint)}</span>
        </div>
        <div className="flex items-center gap-2">
          <KeyRound className="text-muted size-3.5" />
          <span className="text-muted shrink-0">{t("settings.key")}</span>
          <span className={`ml-auto text-right ${identity.keyLocation === "vault" ? "text-success" : "text-warning"}`}>
            {identity.keyLocation === "vault" ? t("settings.keyVault") : t("settings.keyFile")}
          </span>
        </div>
      </div>
    </Section>
  );
}

function ReceivingSection() {
  const { identity, settings, save } = useSettings();
  // Android hands out folder URIs, not paths; received files go to Download/FastFile there.
  const mobile = useIsMobile();
  if (!identity || !settings) return null;

  async function chooseFolder() {
    const folder = await backend.pickFolder();
    if (folder) await save({ downloadDirectory: folder });
  }
  return (
    <Section title={t("settings.receiving")}>
      <p className="text-[13px] font-medium">{t("settings.folder")}</p>
      <div className="mt-1.5 flex items-center gap-2">
        <div
          className="bg-surface-2 text-muted flex h-10 min-w-0 flex-1 items-center gap-2 rounded-xl px-3 text-[13px]"
          title={identity.downloadDirectory}
        >
          <FolderOpen className="text-warning size-4 shrink-0" />
          {/* Ellipsis on the left keeps the meaningful end of the path visible. */}
          <span className="truncate select-text" style={{ direction: "rtl", textAlign: "left" }}>
            <bdi>{identity.downloadDirectory}</bdi>
          </span>
        </div>
        {!mobile && (
          <Button size="md" onClick={() => void chooseFolder()}>
            {t("settings.change")}
          </Button>
        )}
        {!mobile && settings.downloadDirectory && (
          <Button size="md" variant="ghost" onClick={() => void save({ downloadDirectory: null })}>
            {t("settings.reset")}
          </Button>
        )}
      </div>
      <div className="mt-2">
        <Switch
          label={t("settings.autoAccept")}
          hint={t("settings.autoAcceptHint")}
          checked={settings.autoAcceptTrusted}
          onChange={(autoAcceptTrusted) => void save({ autoAcceptTrusted })}
        />
      </div>
    </Section>
  );
}

function AppSection() {
  const { settings, save } = useSettings();
  const mobile = useIsMobile();
  if (!settings) return null;
  return (
    <Section title={t("settings.app")}>
      <LanguagePicker value={settings.language} onChange={(language) => void save({ language })} />
      <Switch
        label={t("settings.notifications")}
        hint={t("settings.notificationsHint")}
        checked={settings.notifications}
        onChange={(notifications) => void save({ notifications })}
      />
      {!mobile && (
        <Switch
          label={t("settings.tray")}
          hint={t("settings.trayHint")}
          checked={settings.closeToTray}
          onChange={(closeToTray) => void save({ closeToTray })}
        />
      )}
      <Switch
        label={t("settings.history")}
        hint={t("settings.historyHint")}
        checked={settings.keepHistory}
        onChange={(keepHistory) => void save({ keepHistory })}
      />
    </Section>
  );
}

function LanguagePicker({ value, onChange }: { value: LanguageChoice; onChange(value: LanguageChoice): void }) {
  // Languages are named in themselves, so they can be found from any other one.
  const choices: [LanguageChoice, string][] = [
    ["system", t("settings.languageSystem")],
    ["en", "English"],
    ["pl", "Polski"],
  ];
  return (
    <div className="flex items-center justify-between gap-3 py-2.5">
      <span className="text-[13px] font-medium">{t("settings.language")}</span>
      <div role="radiogroup" aria-label={t("settings.language")} className="bg-surface-2 flex rounded-xl p-1">
        {choices.map(([choice, label]) => (
          <button
            key={choice}
            type="button"
            role="radio"
            aria-checked={value === choice}
            onClick={() => onChange(choice)}
            className={`h-7 cursor-pointer rounded-lg px-2.5 text-xs font-medium transition ${
              value === choice ? "bg-surface text-fg shadow-sm" : "text-muted hover:text-fg"
            }`}
          >
            {label}
          </button>
        ))}
      </div>
    </div>
  );
}

function UpdatesSection() {
  const { settings, save } = useSettings();
  const { version, status, check, install } = useUpdates();
  useEffect(() => {
    if (useUpdates.getState().version === null) void backend.appVersion().then((v) => useUpdates.setState({ version: v }));
  }, []);
  if (!settings) return null;

  return (
    <Section title={t("updates.title")}>
      <div className="bg-surface-2 flex items-center gap-3 rounded-xl p-3">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium">{t("updates.version", { version: version ?? "…" })}</p>
          <p className={`mt-0.5 text-xs ${status.step === "failed" ? "text-danger" : status.step === "available" ? "text-accent font-medium" : "text-muted"}`} title={status.step === "failed" ? status.message : undefined}>
            {updateLine(status)}
          </p>
        </div>
        {status.step === "available" ? (
          <Button size="md" variant="primary" onClick={() => void install()}>
            {t("updates.install")}
          </Button>
        ) : (
          status.step !== "unavailable" &&
          status.step !== "installing" && (
            <Button size="md" disabled={status.step === "checking"} onClick={() => void check()}>
              <RefreshCw className={`size-4 ${status.step === "checking" ? "animate-spin" : ""}`} /> {t("updates.check")}
            </Button>
          )
        )}
      </div>
      {status.step === "installing" && <UpdateProgress downloaded={status.downloaded} total={status.total} />}
      {status.step !== "unavailable" && (
        <Switch
          label={t("updates.auto")}
          hint={t("updates.autoHint")}
          checked={settings.checkUpdates}
          onChange={(checkUpdates) => void save({ checkUpdates })}
        />
      )}
    </Section>
  );
}

function updateLine(status: ReturnType<typeof useUpdates.getState>["status"]) {
  switch (status.step) {
    case "idle":
      return t("updates.idle");
    case "checking":
      return t("updates.checking");
    case "up-to-date":
      return t("updates.upToDate");
    case "available":
      return t("updates.available", { version: status.update.version });
    case "installing":
      return t("updates.installing", { version: status.update.version });
    case "failed":
      return t("updates.failed");
    case "unavailable":
      return t("updates.unavailable");
  }
}

/** "Forget" means the code is asked again next time. */
function TrustedSection() {
  const trusted = usePeers((s) => s.trusted);

  async function forget(fingerprint: string) {
    await backend.untrust(fingerprint);
    await refreshTrusted();
  }
  return (
    <Section title={t("trusted.title")}>
      <p className="text-muted mb-3 text-xs leading-relaxed">{t("trusted.body")}</p>
      <ul className="space-y-2">
        {trusted.length === 0 && <li className="text-muted py-4 text-center text-[13px]">{t("trusted.empty")}</li>}
        {trusted.map((device) => (
          <li key={device.fingerprint} className="border-line/70 flex items-center gap-3 rounded-xl border p-3">
            <DeviceAvatar type={device.deviceType} fingerprint={device.fingerprint} />
            <div className="min-w-0 flex-1">
              <div className="truncate text-sm font-medium">{device.alias}</div>
              <div className="text-muted font-mono text-[11px]">{shortFingerprint(device.fingerprint)}</div>
              <div className="text-muted text-[11px]">
                {t("trusted.added", { date: new Date(device.addedAt).toLocaleDateString(language) })}
              </div>
            </div>
            <IconButton label={t("trusted.remove")} className="hover:text-danger" onClick={() => void forget(device.fingerprint)}>
              <Trash2 className="size-4" />
            </IconButton>
          </li>
        ))}
      </ul>
    </Section>
  );
}
