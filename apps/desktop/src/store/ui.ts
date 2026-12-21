import { create } from "zustand";

export type Theme = "system" | "light" | "dark";

const THEME_KEY = "fastfile.theme";
const dark = window.matchMedia("(prefers-color-scheme: dark)");

function applyTheme(theme: Theme) {
  const isDark = theme === "dark" || (theme === "system" && dark.matches);
  document.documentElement.classList.toggle("dark", isDark);
}

/** Same rule as public/theme.js: `?theme=` (screenshots) wins over the saved choice. */
function initialTheme(): Theme {
  const value = new URLSearchParams(location.search).get("theme") ?? localStorage.getItem(THEME_KEY);
  return value === "light" || value === "dark" ? value : "system";
}

export type ToastMessage = "copied" | "imagePasted" | "noImage";

interface UiState {
  theme: Theme;
  setTheme(theme: Theme): void;
  settingsOpen: boolean;
  setSettingsOpen(open: boolean): void;
  historyOpen: boolean;
  setHistoryOpen(open: boolean): void;
  textOpen: boolean;
  setTextOpen(open: boolean): void;
  /** "Send to several devices": cards become checkboxes. */
  multiSelect: boolean;
  /** Fingerprints ticked in multi-select mode. */
  chosen: string[];
  setMultiSelect(on: boolean): void;
  toggleChosen(fingerprint: string): void;
  /** A short confirmation at the bottom of the window ("Copied"). */
  toast: { message: ToastMessage; key: number } | null;
  flash(message: ToastMessage): void;
  /** True while files are dragged over the window. */
  dragging: boolean;
  /** Fingerprint of the device card under the dragged files. */
  dropTarget: string | null;
  setDrag(dragging: boolean, dropTarget: string | null): void;
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;

export const useUi = create<UiState>()((set) => ({
  theme: initialTheme(),
  setTheme: (theme) => {
    localStorage.setItem(THEME_KEY, theme);
    applyTheme(theme);
    set({ theme });
  },
  settingsOpen: false,
  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),
  historyOpen: false,
  setHistoryOpen: (historyOpen) => set({ historyOpen }),
  textOpen: false,
  setTextOpen: (textOpen) => set({ textOpen }),
  multiSelect: false,
  chosen: [],
  setMultiSelect: (multiSelect) => set({ multiSelect, chosen: [] }),
  toggleChosen: (fingerprint) =>
    set(({ chosen }) => ({
      chosen: chosen.includes(fingerprint) ? chosen.filter((f) => f !== fingerprint) : [...chosen, fingerprint],
    })),
  toast: null,
  flash: (message) => {
    clearTimeout(toastTimer);
    set({ toast: { message, key: Date.now() } });
    toastTimer = setTimeout(() => set({ toast: null }), 1600);
  },
  dragging: false,
  dropTarget: null,
  setDrag: (dragging, dropTarget) => set({ dragging, dropTarget }),
}));

dark.addEventListener("change", () => applyTheme(useUi.getState().theme));
