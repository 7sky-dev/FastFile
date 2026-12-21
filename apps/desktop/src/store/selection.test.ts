import { beforeEach, describe, expect, it } from "vitest";

import { hasContent, textBytes, useSelection } from "./selection";

describe("selection", () => {
  beforeEach(() => useSelection.getState().clear());

  it("names plain paths after their last component", () => {
    useSelection.getState().add(["C:\\Users\\me\\video.mp4", "/home/me/photos/"], "file");
    expect(useSelection.getState().items.map((item) => item.name)).toEqual(["video.mp4", "photos"]);
  });

  it("keeps the name the system gave a content URI", () => {
    const uri = "content://com.android.providers.media.documents/document/image%3A1042";
    useSelection.getState().add([{ path: uri, name: "IMG_2041.jpg" }], "file");
    expect(useSelection.getState().items).toEqual([{ path: uri, name: "IMG_2041.jpg", kind: "file" }]);
  });

  it("keeps a text next to the files and drops a blank one", () => {
    useSelection.getState().add(["/a.txt"]);
    useSelection.getState().setText("https://example.com");
    expect(hasContent(useSelection.getState())).toBe(true);
    useSelection.getState().setText("   ");
    expect(useSelection.getState().text).toBeNull();
    useSelection.getState().clear();
    useSelection.getState().setText("hello");
    expect(hasContent(useSelection.getState())).toBe(true);
    useSelection.getState().setText(null);
    expect(hasContent(useSelection.getState())).toBe(false);
  });

  it("counts text in UTF-8 bytes, like the protocol", () => {
    expect(textBytes("zażółć")).toBe(10);
  });

  it("ignores files that are already selected", () => {
    useSelection.getState().add(["/a.txt"]);
    useSelection.getState().add([{ path: "/a.txt", name: "a.txt" }, "/b.txt"]);
    expect(useSelection.getState().items.map((item) => item.path)).toEqual(["/a.txt", "/b.txt"]);
  });
});
