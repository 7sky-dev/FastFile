import { describe, expect, it } from "vitest";

import { baseName, formatBytes, formatDuration, formatSpeed, fraction, shortFingerprint } from "./format";

describe("formatBytes", () => {
  it("uses the largest sensible unit", () => {
    expect(formatBytes(0, "en")).toBe("0 B");
    expect(formatBytes(1023, "en")).toBe("1,023 B");
    expect(formatBytes(1536, "en")).toBe("1.5 KB");
    expect(formatBytes(5 * 1024 ** 3, "en")).toBe("5.0 GB");
    expect(formatBytes(250 * 1024 ** 2, "en")).toBe("250 MB");
  });

  it("follows the locale", () => {
    expect(formatBytes(1536, "pl")).toBe("1,5 KB");
  });

  it("rejects nonsense", () => {
    expect(formatBytes(-1)).toBe("–");
    expect(formatBytes(Number.NaN)).toBe("–");
  });
});

describe("formatSpeed", () => {
  it("appends per second", () => {
    expect(formatSpeed(460 * 1024 ** 2, "en")).toBe("460 MB/s");
  });
});

describe("formatDuration", () => {
  it("formats minutes and hours", () => {
    expect(formatDuration(5)).toBe("0:05");
    expect(formatDuration(75)).toBe("1:15");
    expect(formatDuration(3725)).toBe("1:02:05");
    expect(formatDuration(null)).toBe("–");
  });
});

describe("fraction", () => {
  it("clamps and survives empty transfers", () => {
    expect(fraction(5, 10)).toBe(0.5);
    expect(fraction(20, 10)).toBe(1);
    expect(fraction(0, 0)).toBe(0);
  });
});

describe("shortFingerprint", () => {
  it("shows four groups", () => {
    expect(shortFingerprint("3f2a91c07be4d01a55aa")).toBe("3f2a 91c0 7be4 d01a");
  });
});

describe("baseName", () => {
  it("handles both separators and trailing slashes", () => {
    expect(baseName("/home/me/photos/")).toBe("photos");
    expect(baseName("C:\\Users\\me\\video.mp4")).toBe("video.mp4");
    expect(baseName("file.txt")).toBe("file.txt");
  });
});
