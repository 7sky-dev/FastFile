import { beforeEach, describe, expect, it, vi } from "vitest";

const scan = vi.hoisted(() => ({ reject: (_: unknown) => {}, resolve: (_: string | null) => {} }));
const backend = vi.hoisted(() => ({
  scanQr: vi.fn((onCamera: () => void) => {
    onCamera();
    return new Promise<string | null>((resolve, reject) => Object.assign(scan, { resolve, reject }));
  }),
  cancelScan: vi.fn(async () => scan.reject({ message: "cancelled" })),
  pair: vi.fn(async () => ({ alias: "PC" })),
  trustedDevices: vi.fn(async () => []),
}));
vi.mock("../lib/backend", () => ({ backend }));

import { useQrPairing } from "./qrPairing";

const step = () => useQrPairing.getState().state.step;

describe("scanning a pairing code", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useQrPairing.setState({ state: { step: "closed" } });
  });

  it("can be cancelled without an error and started again", async () => {
    const first = useQrPairing.getState().scan();
    expect(step()).toBe("scanning");
    useQrPairing.getState().cancelScan();
    expect(step()).toBe("closed");
    await first;
    expect(step()).toBe("closed");
    expect(backend.pair).not.toHaveBeenCalled();

    void useQrPairing.getState().scan();
    expect(step()).toBe("scanning");
  });

  it("shows what went wrong with the camera", async () => {
    const done = useQrPairing.getState().scan();
    scan.reject({ message: "camera in use" });
    await done;
    expect(useQrPairing.getState().state).toEqual({ step: "failed", error: "camera in use" });
  });

  it("pairs with what was scanned", async () => {
    const done = useQrPairing.getState().scan();
    scan.resolve("fastfile://pair");
    await done;
    expect(backend.pair).toHaveBeenCalledWith("fastfile://pair");
    expect(step()).toBe("paired");
  });
});
