import { describe, expect, it } from "vitest";
import { dateStyle, fmtDate, fmtDateTime, fmtTimeSec } from "./datetime";

const at = (h: number, m: number, s = 0) => new Date(2026, 10, 22, h, m, s).getTime();

describe("datetime", () => {
  it("dateStyle: auto folgt der Sprache", () => {
    expect(dateStyle("auto", "de")).toBe("de");
    expect(dateStyle("auto", "en")).toBe("us");
    expect(dateStyle("auto", "it")).toBe("de");
    expect(dateStyle(undefined, "de")).toBe("de");
    expect(dateStyle("de", "en")).toBe("de");
    expect(dateStyle("iso", "de")).toBe("iso");
    expect(dateStyle("us", "de")).toBe("us");
    expect(dateStyle("auto", "es")).toBe("eu");
    expect(dateStyle("auto", "fr")).toBe("eu");
    expect(dateStyle("eu", "de")).toBe("eu");
  });

  it("Datum je Stil", () => {
    expect(fmtDate(at(18, 58), "de")).toBe("22.11.2026");
    expect(fmtDate(at(18, 58), "iso")).toBe("2026-11-22");
    expect(fmtDate(at(18, 58), "us")).toBe("11/22/2026");
    expect(fmtDate(at(18, 58), "eu")).toBe("22/11/2026");
  });

  it("Datum mit Uhrzeit", () => {
    expect(fmtDateTime(at(18, 58), "de")).toBe("22.11.2026 18:58");
    expect(fmtDateTime(at(18, 58), "iso")).toBe("2026-11-22 18:58");
    expect(fmtDateTime(at(18, 58), "us")).toBe("11/22/2026 6:58 PM");
    expect(fmtDateTime(at(18, 58), "eu")).toBe("22/11/2026 18:58");
    expect(fmtDateTime(at(0, 5), "us")).toBe("11/22/2026 12:05 AM");
    expect(fmtDateTime(at(12, 5), "us")).toBe("11/22/2026 12:05 PM");
  });

  it("Uhrzeit mit Sekunden", () => {
    expect(fmtTimeSec(at(18, 58, 7), "de")).toBe("18:58:07");
    expect(fmtTimeSec(at(18, 58, 7), "iso")).toBe("18:58:07");
    expect(fmtTimeSec(at(18, 58, 7), "us")).toBe("6:58:07 PM");
    expect(fmtTimeSec(at(0, 5, 9), "us")).toBe("12:05:09 AM");
  });
});
