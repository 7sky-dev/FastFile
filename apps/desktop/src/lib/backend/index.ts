import type { Backend } from "./backend";
import { createMockBackend } from "./mock";
import { createTauriBackend } from "./tauri";

export type { Backend, DropEvent, Unlisten } from "./backend";

const insideTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** The real engine inside the app, a simulated one in a plain browser (`pnpm dev` only, so releases carry no demo data). */
export const backend: Backend = import.meta.env.DEV && !insideTauri ? createMockBackend() : createTauriBackend();
