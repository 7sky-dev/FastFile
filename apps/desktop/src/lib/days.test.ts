import { describe, expect, it } from "vitest";

import type { HistoryEntry } from "./types";
import { dayKey, groupByDay, timestamp } from "./days";

const at = (id: string, date: Date): HistoryEntry => ({
  id,
  direction: "incoming",
  peer: { fingerprint: "ab".repeat(32), alias: "Phone", deviceType: "mobile", platform: "android" },
  items: [],
  fileCount: 0,
  text: "hi",
  totalBytes: 2,
  finishedAt: date.getTime(),
  outcome: "completed",
  errorKind: null,
  error: null,
  savedPath: null,
  durationSecs: 0.1,
});

describe("history", () => {
  const now = new Date(2026, 11, 20, 9, 30);

  it("names today and yesterday, dates otherwise", () => {
    expect(dayKey(new Date(2026, 11, 20, 0, 5), now)).toBe("today");
    expect(dayKey(new Date(2026, 11, 19, 23, 59), now)).toBe("yesterday");
    expect(dayKey(new Date(2026, 10, 3, 12, 0), now)).toBe("2026-11-03");
  });

  it("groups consecutive entries of the same day", () => {
    const groups = groupByDay(
      [at("a", new Date(2026, 11, 20, 9)), at("b", new Date(2026, 11, 20, 8)), at("c", new Date(2026, 11, 18, 8))],
      now,
    );
    expect(groups.map((g) => [g.day, g.entries.map((e) => e.id)])).toEqual([
      ["today", ["a", "b"]],
      ["2026-12-18", ["c"]],
    ]);
  });
});

describe("timestamp", () => {
  it("is local time, zero-padded, with no characters file systems refuse", () => {
    expect(timestamp(new Date(2026, 0, 5, 9, 3, 7))).toBe("2026-01-05 09.03.07");
  });
});
