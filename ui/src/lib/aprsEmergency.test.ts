import { beforeEach, describe, expect, it } from "vitest";
import { get } from "svelte/store";
import type { AprsEmergency } from "./api";
import {
  ackEmergency,
  applyEmergency,
  closeEmergency,
  dropEmergencies,
  emergencies,
  emergencyIndex,
  emergencyJump,
  emergencySilent,
  emergencySound,
  endEmergency,
  reopenEmergency,
  stepEmergency,
} from "./aprsEmergency";

const alarm = (key: string, extra: Partial<AprsEmergency> = {}): AprsEmergency => ({
  key,
  name: key,
  from: key,
  kind: "Emergency",
  sign: "MicE",
  text: "Hilfe",
  pos: { lat: 47.85, lon: 13.16 },
  symbol: null,
  port: 1,
  port_name: "Funk",
  via: null,
  local: "OE2WAO",
  time_ms: 1000,
  first: true,
  ...extra,
});

describe("APRS-Notfälle", () => {
  beforeEach(() => {
    emergencies.set([]);
    emergencyIndex.set(0);
    emergencyJump.set(null);
    emergencySilent.set(false);
  });

  it("neuer Notfall holt die Karte und läutet, bis er quittiert ist", () => {
    expect(get(emergencySound)).toBe(false);
    expect(applyEmergency(alarm("OE0BBB-9"))).toBe(true);
    expect(get(emergencyJump)).toBe("OE0BBB-9");
    expect(get(emergencySound)).toBe(true);
    ackEmergency("OE0BBB-9", 5000);
    expect(get(emergencySound)).toBe(false);
    expect(get(emergencies)[0]).toMatchObject({ ackedMs: 5000, open: false });
  });

  it("ignorierter Absender: Meldung verschwindet, auch die zu seinem Objekt", () => {
    applyEmergency(alarm("OE0AAA"));
    applyEmergency(alarm("obj:UNFALL", { from: "OE0AAA" }));
    applyEmergency(alarm("OE0BBB-9"));
    dropEmergencies((from) => from === "OE0AAA");
    expect(get(emergencies).map((i) => i.alert.key)).toEqual(["OE0BBB-9"]);
  });

  it("ein Probealarm ersetzt keinen laufenden Notfall, nach dem Ende schon", () => {
    applyEmergency(alarm("OE0BBB-9"));
    const probe = alarm("OE0BBB-9", { kind: "Test", sign: "Message", text: "!TESTALARM!" });
    expect(applyEmergency(probe)).toBe(false);
    expect(get(emergencies)).toHaveLength(1);
    expect(get(emergencies)[0].alert).toMatchObject({ kind: "Emergency", text: "Hilfe" });
    endEmergency("OE0BBB-9");
    expect(applyEmergency(probe)).toBe(true);
    expect(get(emergencies)[0].alert.kind).toBe("Test");
  });

  it("aus einer quittierten Probe wird mit der nächsten Notfallbake ein neuer Alarm", () => {
    applyEmergency(alarm("OE0BBB-9", { kind: "Test" }));
    ackEmergency("OE0BBB-9");
    expect(applyEmergency(alarm("OE0BBB-9", { first: false }))).toBe(true);
    expect(get(emergencySound)).toBe(true);
    expect(get(emergencies)[0]).toMatchObject({ ackedMs: null, open: true });
  });

  it("eine Bake ohne Kennzeichen beendet keinen Notruf aus einer Nachricht", () => {
    applyEmergency(alarm("OE0BBB-9", { sign: "Message" }));
    endEmergency("OE0BBB-9");
    expect(get(emergencies)[0].ended).toBe(false);
    expect(get(emergencySound)).toBe(true);
  });

  it("ein Notruf aus einer Nachricht bleibt, auch wenn danach eine Notfallbake kam und endet", () => {
    for (const first of [true, false]) {
      emergencies.set([]);
      applyEmergency(alarm("OE0BBB-9", { sign: "Message" }));
      applyEmergency(alarm("OE0BBB-9", { first }));
      endEmergency("OE0BBB-9");
      expect(get(emergencies)[0].ended).toBe(false);
      expect(get(emergencySound)).toBe(true);
    }
  });

  it("nach einer Probe per Nachricht endet der Notfall einer Bake wie üblich", () => {
    applyEmergency(alarm("OE0BBB-9", { kind: "Test", sign: "Message" }));
    applyEmergency(alarm("OE0BBB-9"));
    endEmergency("OE0BBB-9");
    expect(get(emergencies)[0].ended).toBe(true);
  });

  it("weitere Baken führen nach und öffnen nach dem Quittieren nichts", () => {
    applyEmergency(alarm("OE0BBB-9"));
    ackEmergency("OE0BBB-9");
    emergencyJump.set(null);
    expect(applyEmergency(alarm("OE0BBB-9", { first: false, text: "neu", time_ms: 9000 }))).toBe(false);
    expect(get(emergencies)[0]).toMatchObject({ open: false, alert: { text: "neu", time_ms: 9000 } });
    expect(get(emergencyJump)).toBeNull();
    // Geschlossen: eine weitere Bake bringt ihn nicht zurück.
    closeEmergency("OE0BBB-9");
    applyEmergency(alarm("OE0BBB-9", { first: false }));
    expect(get(emergencies)).toEqual([]);
  });

  it("zweiter Notfall lässt die Karte stehen; nach dem Quittieren kommt er dran", () => {
    applyEmergency(alarm("OE0BBB-9"));
    emergencyJump.set(null);
    applyEmergency(alarm("OE0AAA"));
    expect(get(emergencyJump)).toBeNull();
    expect(get(emergencyIndex)).toBe(0);
    stepEmergency(-1);
    expect(get(emergencyIndex)).toBe(1);
    expect(get(emergencyJump)).toBe("OE0AAA");
    ackEmergency("OE0AAA");
    expect(get(emergencyIndex)).toBe(0);
    expect(get(emergencyJump)).toBe("OE0BBB-9");
    expect(get(emergencySound)).toBe(true);
  });

  it("„Ton aus“ gilt bis zum nächsten neuen Notfall", () => {
    applyEmergency(alarm("OE0BBB-9"));
    emergencySilent.set(true);
    expect(get(emergencySound)).toBe(false);
    applyEmergency(alarm("OE0BBB-9", { first: false }));
    expect(get(emergencySound)).toBe(false);
    applyEmergency(alarm("OE0AAA"));
    expect(get(emergencySound)).toBe(true);
  });

  it("aufgehoben: quittierte verschwinden, andere bleiben ohne Ton mit Hinweis", () => {
    applyEmergency(alarm("OE0BBB-9"));
    endEmergency("OE0BBB-9");
    expect(get(emergencies)[0].ended).toBe(true);
    expect(get(emergencySound)).toBe(false);
    ackEmergency("OE0BBB-9");
    endEmergency("OE0BBB-9");
    expect(get(emergencies)).toEqual([]);
  });

  it("Zeigen öffnet wieder groß ohne Ton; Schließen hält die Auswahl gültig", () => {
    applyEmergency(alarm("OE0BBB-9"));
    applyEmergency(alarm("OE0AAA"));
    ackEmergency("OE0BBB-9");
    ackEmergency("OE0AAA");
    reopenEmergency("OE0AAA");
    expect(get(emergencies)[1].open).toBe(true);
    expect(get(emergencySound)).toBe(false);
    closeEmergency("OE0BBB-9");
    expect(get(emergencies)[get(emergencyIndex)].alert.key).toBe("OE0AAA");
    closeEmergency("OE0AAA");
    expect(get(emergencyIndex)).toBe(0);
  });
});
