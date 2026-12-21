import { beforeEach, describe, expect, it } from "vitest";

import type { IncomingRequest } from "../lib/types";
import { isFinished, useTransfers } from "./transfers";

const request = (id: string): IncomingRequest => ({
  id,
  hasDetails: true,
  peer: { fingerprint: "ab".repeat(32), alias: "Phone", deviceType: "mobile", platform: "android" },
  files: [{ index: 0, name: "a.jpg", size: 10 }],
  totalBytes: 10,
  resumableBytes: 0,
  sas: "123 456",
  trusted: false,
});

describe("transfers store", () => {
  beforeEach(() => useTransfers.setState({ transfers: [], incoming: [], pairings: [], details: {} }));

  it("keeps details that come before their request, and only the text once accepted", () => {
    const { setDetails, forgetDetails, add } = useTransfers.getState();
    const preview = { fileIndex: 0, jpeg: "/9j/" };
    setDetails("early", { text: "hi", previews: [preview] });
    expect(useTransfers.getState().details.early?.previews).toEqual([preview]);
    forgetDetails("early");
    expect(useTransfers.getState().details).toEqual({});

    const base = { direction: "incoming" as const, peer: request("x").peer, items: ["a"], totalBytes: 1, progress: null, startedAt: 0 };
    add({ ...base, id: "late", status: "transferring" });
    setDetails("late", { text: "after the code", previews: [preview] });
    expect(useTransfers.getState().transfers[0]?.text).toBe("after the code");
    expect(useTransfers.getState().details).toEqual({});
  });

  it("queues incoming requests in arrival order", () => {
    const { enqueueIncoming, dropIncoming } = useTransfers.getState();
    enqueueIncoming(request("first"));
    enqueueIncoming(request("second"));
    expect(useTransfers.getState().incoming.map((r) => r.id)).toEqual(["first", "second"]);

    dropIncoming("first");
    expect(useTransfers.getState().incoming.map((r) => r.id)).toEqual(["second"]);
    dropIncoming("unknown");
    expect(useTransfers.getState().incoming).toHaveLength(1);
  });

  it("updates only the matching transfer and clears finished ones", () => {
    const { add, update, clearFinished } = useTransfers.getState();
    const base = { direction: "incoming" as const, peer: request("x").peer, items: ["a"], totalBytes: 1, progress: null, startedAt: 0 };
    add({ ...base, id: "a", status: "transferring" });
    add({ ...base, id: "b", status: "transferring" });
    update("a", { status: "completed" });

    const byId = Object.fromEntries(useTransfers.getState().transfers.map((t) => [t.id, t.status]));
    expect(byId).toEqual({ a: "completed", b: "transferring" });
    clearFinished();
    expect(useTransfers.getState().transfers.map((t) => t.id)).toEqual(["b"]);
  });

  it("asks pairing questions one at a time, in order", () => {
    const { enqueuePairing, dropPairing } = useTransfers.getState();
    const prompt = (transferId: string) => ({ transferId, peer: request("x").peer, sas: "111 222" });
    enqueuePairing(prompt("one"));
    enqueuePairing(prompt("two"));
    dropPairing("one");
    expect(useTransfers.getState().pairings.map((p) => p.transferId)).toEqual(["two"]);
  });

  it("knows which states are final", () => {
    expect(["completed", "declined", "cancelled", "failed"].every((s) => isFinished(s as never))).toBe(true);
    expect(isFinished("transferring")).toBe(false);
  });
});
