/** First line of a text, shortened to `max` characters: "Hello there…". */
export function preview(text: string, max = 80): string {
  const line = text.trim().split(/\r?\n/, 1)[0] ?? "";
  const chars = [...line];
  const more = chars.length > max || text.trim().includes("\n");
  return chars.slice(0, max).join("").trimEnd() + (more ? "…" : "");
}

/** The link when the whole text is one http(s) URL, so it can be opened with a click. */
export function asLink(text: string): string | null {
  const trimmed = text.trim();
  if (!/^https?:\/\/\S+$/i.test(trimmed)) return null;
  try {
    return new URL(trimmed).href;
  } catch {
    return null;
  }
}
