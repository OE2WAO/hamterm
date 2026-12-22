import { beforeEach, describe, expect, it } from "vitest";
import { formatBytes, formatDuration, formatSpan } from "./format";
import { setLang } from "./i18n";

describe("format", () => {
  beforeEach(() => setLang("de"));

  it("Dauer", () => {
    expect(formatDuration(null)).toBe("0:00");
    expect(formatDuration(0)).toBe("0:00");
    expect(formatDuration(245_000)).toBe("4:05");
    expect(formatDuration(3_723_000)).toBe("1:02:03");
  });

  it("Bytes mit Dezimaltrenner der Sprache", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1,5 kB");
    expect(formatBytes(2 * 1024 * 1024)).toBe("2,0 MB");
    setLang("en");
    expect(formatBytes(1536)).toBe("1.5 kB");
  });
});

describe("formatSpan", () => {
  it("Sekunden, Minuten, Stunden", () => {
    expect(formatSpan(0)).toBe("1 s");
    expect(formatSpan(4000)).toBe("4 s");
    expect(formatSpan(59_400)).toBe("59 s");
    expect(formatSpan(83_000)).toBe("1 min 23 s");
    expect(formatSpan(3_900_000)).toBe("1 h 05 min");
  });
});
