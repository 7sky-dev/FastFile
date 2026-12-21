import { useSettings } from "../store/settings";

const MOBILE = new Set(["android", "ios"]);

/** True on phones and tablets: no drag & drop, folders, tray or file manager; QR scanning instead. */
export function useIsMobile(): boolean {
  return useSettings((s) => (s.identity ? MOBILE.has(s.identity.platform) : false));
}
