import { afterEach, describe, expect, it } from "vitest";

import { language, setLanguage, t } from "./i18n";

describe("language setting", () => {
  afterEach(() => setLanguage("system"));

  it("changes the texts at once", () => {
    setLanguage("pl");
    expect(language).toBe("pl");
    expect(t("qr.cancel")).toBe("Anuluj");
    setLanguage("en");
    expect(language).toBe("en");
    expect(t("qr.cancel")).toBe("Cancel");
  });
});
