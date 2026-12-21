import { describe, expect, it } from "vitest";

import { asLink, preview } from "./text";

describe("text helpers", () => {
  it("previews the first line and marks what is cut", () => {
    expect(preview("short")).toBe("short");
    expect(preview("line one\nline two")).toBe("line one…");
    expect(preview("x".repeat(100), 10)).toBe("xxxxxxxxxx…");
    expect(preview("😀".repeat(5), 3)).toBe("😀😀😀…");
  });

  it("recognises a text that is only a web link", () => {
    expect(asLink(" https://example.com/a?b=1 ")).toBe("https://example.com/a?b=1");
    expect(asLink("see https://example.com")).toBeNull();
    expect(asLink("file:///etc/passwd")).toBeNull();
    expect(asLink("javascript:alert(1)")).toBeNull();
  });
});
