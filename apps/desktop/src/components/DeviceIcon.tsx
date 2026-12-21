import { Laptop, Monitor, Server, Smartphone, Tablet, Wifi } from "lucide-react";

import type { DeviceType } from "../lib/types";

const icons = { desktop: Monitor, laptop: Laptop, mobile: Smartphone, tablet: Tablet, server: Server, other: Wifi };

export function DeviceIcon({ type, className }: { type: DeviceType; className?: string }) {
  const Icon = icons[type] ?? Wifi;
  return <Icon className={className} strokeWidth={1.75} aria-hidden />;
}

/** Device icon on a soft tile whose hue is derived from the fingerprint (stable per device). */
export function DeviceAvatar({ type, fingerprint, size = "md" }: { type: DeviceType; fingerprint: string; size?: "md" | "lg" }) {
  const hue = parseInt(fingerprint.slice(0, 4), 16) % 360;
  const box = size === "lg" ? "size-14 rounded-2xl" : "size-11 rounded-xl";
  return (
    <div
      className={`flex shrink-0 items-center justify-center ${box}`}
      style={{ background: `oklch(0.72 0.13 ${hue} / 0.16)`, color: `oklch(0.6 0.16 ${hue})` }}
    >
      <DeviceIcon type={type} className={size === "lg" ? "size-7" : "size-5"} />
    </div>
  );
}
