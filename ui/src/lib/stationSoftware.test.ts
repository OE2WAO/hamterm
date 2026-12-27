import { describe, expect, it } from "vitest";
import { clipSoftware, SOFTWARE_MAX, SOFTWARE_WINDOW, softwareIn, SoftwareScan } from "./stationSoftware";

describe("softwareIn", () => {
  it.each([
    ["OpenBCM V1.13-39-g3c61 (Linux)", "OpenBCM V1.13-39-g3c61"],
    ["(X)NET/LINUX V1.39", "(X)NET/LINUX V1.39"],
    ["[BPQ-6.0.24.1-IHJM$]", "BPQMail 6.0.24.1"],
    ["[FBB-7.05f-AB1FHMR$]", "FBB 7.05f"],
    ["[OpenBCM-1.13-AB1FHMRX$]", "OpenBCM 1.13"],
    ["[JNOS-2.0m-B$]", "JNOS 2.0m"],
    ["Willkommen bei PC/FlexNet V3.3g - OE0XBB", "PC/FlexNet V3.3g"],
    ["TheNetNode  1.79.", "TheNetNode 1.79"],
  ])("%s", (line, want) => expect(softwareIn(line)).toBe(want));

  it.each(["", "Hallo Mike", "OpenBCM ist toll", "[hamterm-0.9.9-H$]", "Mein OE0FBB 7.05", `OpenBCM V1.13 ${"x".repeat(200)}`])("keine Kennung: %s", (line) =>
    expect(softwareIn(line)).toBeNull(),
  );

  it("kürzt lange Kennungen", () => {
    expect(clipSoftware("OpenBCM 1.13")).toBe("OpenBCM 1.13");
    expect(clipSoftware("x".repeat(60))).toHaveLength(SOFTWARE_MAX);
  });
});

describe("SoftwareScan", () => {
  it("Zeile über zwei Pakete; die erste Kennung gilt", () => {
    const s = new SoftwareScan();
    s.push("OpenBCM V1.");
    expect(s.found).toBeNull();
    s.push("13 (Linux)\nFBB 7.05\n");
    expect(s.found).toBe("OpenBCM V1.13");
  });

  it("später gelesener Text zählt nicht", () => {
    const s = new SoftwareScan();
    s.push(`${"Hallo\n".repeat(SOFTWARE_WINDOW / 6)}OpenBCM V1.13\n`);
    expect(s.found).toBeNull();
  });

  it("Weiterverbinden: Meldung und Begrüßung im selben Paket, SessionHops danach", () => {
    const s = new SoftwareScan();
    s.push("(X)NET/LINUX V1.39\n");
    s.push("*** connected to OE0XBB-8\nOpenBCM V1.13 (Linux)\n");
    s.hop();
    expect(s.found).toBe("OpenBCM V1.13");
    s.push("*** reconnected to OE0XBB\n");
    s.hop();
    expect(s.found).toBeNull();
  });

  it("Ziel nach einem Befehl am Knoten: SessionHops ohne Meldung setzt zurück", () => {
    const s = new SoftwareScan();
    s.push("(X)NET/LINUX V1.39\n");
    s.hop();
    expect(s.found).toBeNull();
    s.push("[BPQ-6.0.24.1-IHJM$]\n");
    expect(s.found).toBe("BPQMail 6.0.24.1");
  });
});
