import { afterEach, describe, expect, it } from "vitest";
import { splitWinlinkAddrs, winlinkAddressValid, winlinkAllowed, winlinkEnabled, winlinkGroupVisible, WINLINK_ATTACH_WARN, WINLINK_SUBJECT_MAX } from "./winlink";
import { setWinlinkTestModeForTests, WINLINK_TEST_HOST, winlinkPacketAllowed, winlinkModemAllowed, winlinkModemGatewayValid, winlinkModemOn, winlinkPacketOn, winlinkTestMode } from "./winlink";

describe("Winlink-Adressen (wie address::validate im Backend)", () => {
  it("gültig: Rufzeichen, …@winlink.org, Internet-Adresse, SMTP:-Präfix", () => {
    for (const ok of ["oe2wao", "OE2WAO", " oe2wao-7 ", "OE2WAO@winlink.org", "la5nta@WINLINK.org", "x@y.at", "SMTP:x@y.at", "a.b@c.example.org", "OE2WAO-15"])
      expect(winlinkAddressValid(ok), ok).toBe(true);
  });

  it("ungültig wie die Fehlerfälle in Rust", () => {
    for (const bad of ["", "  ", "a b", "x@", "@y.at", "x@y", "x y@z.at", "AB", "12345", "OE2WAO-", "a@b@c.at", "OE2WAO-123", "ABCDEFGH1", "x@.y.at", "x@y.at.", "x@y..at", "a<b@c.at", "AB-1@winlink.org", "x\u0007@y.at"])
      expect(winlinkAddressValid(bad), JSON.stringify(bad)).toBe(false);
  });

  it("Internet-Adresse höchstens 254 Byte", () => {
    const local = "a".repeat(240);
    expect(winlinkAddressValid(`${local}@y.example.at`)).toBe(true);
    expect(winlinkAddressValid(`${"a".repeat(250)}@y.example.at`)).toBe(false);
  });

  it("Liste: Komma/Semikolon trennen, leere weglassen", () => {
    expect(splitWinlinkAddrs(" OE1ABC, x@y.at ;; ;OE3XYZ ")).toEqual(["OE1ABC", "x@y.at", "OE3XYZ"]);
    expect(splitWinlinkAddrs("  ")).toEqual([]);
  });

  it("Grenzen: Betreff 128 Zeichen, Hinweis ab 120 KB Anhang", () => {
    expect(WINLINK_SUBJECT_MAX).toBe(128);
    expect(WINLINK_ATTACH_WARN).toBe(120 * 1024);
  });

  it("Freigabe wie im Backend: eingeschaltet und Rechtshinweis bestätigt", () => {
    const mit = (e: object) => ({ advanced: { emergency: e }, calls: [{ call: "OE2WAO", winlink: { enabled: true } }] }) as never;
    expect(winlinkAllowed(mit({ enabled: true, legal_ack_at: 1 }))).toBe(true);
    expect(winlinkAllowed(mit({ enabled: true, legal_ack_at: null }))).toBe(false);
    expect(winlinkAllowed(mit({ enabled: true }))).toBe(false);
    expect(winlinkAllowed(mit({ enabled: false, legal_ack_at: 1 }))).toBe(false);
    expect(winlinkAllowed(null)).toBe(false);
    expect(winlinkEnabled(mit({ enabled: true, legal_ack_at: null }), "OE2WAO")).toBe(false);
  });

  it("Winlink eingeschaltet je Rufzeichen; Gruppe sichtbar, wenn ein oder Mails da", () => {
    const s = { advanced: { emergency: { enabled: true, legal_ack_at: 1 } }, calls: [{ call: "OE2WAO", winlink: { enabled: true } }, { call: "OE2XYZ", winlink: { enabled: false } }, { call: "OE3ABC" }] } as never;
    expect(winlinkEnabled(s, "oe2wao")).toBe(true);
    expect(winlinkEnabled(s, "OE2XYZ")).toBe(false);
    expect(winlinkEnabled(s, "OE3ABC")).toBe(false);
    expect(winlinkEnabled(null, "OE2WAO")).toBe(false);
    const an = { ...(s as object), calls: [{ call: "OE2WAO", winlink: { enabled: true } }] } as never;
    const no = { advanced: { emergency: { enabled: true, legal_ack_at: 1 } }, calls: [{ call: "OE2WAO", winlink: { enabled: false } }] } as never;
    const aus = { advanced: { emergency: { enabled: false } }, calls: [{ call: "OE2WAO", winlink: { enabled: true } }] } as never;
    const st = (inbox_unread: number, outbox: number, last_ok_ms: number | null = null) => ({ counts: { inbox_unread, outbox, boards: [] }, last_ok_ms }) as never;
    expect(winlinkGroupVisible(an, "OE2WAO", null)).toBe(true);
    expect(winlinkGroupVisible(no, "OE2WAO", null)).toBe(false);
    expect(winlinkGroupVisible(aus, "OE2WAO", st(5, 0, 1))).toBe(false);
    expect(winlinkGroupVisible(no, "OE2WAO", st(0, 0))).toBe(false);
    expect(winlinkGroupVisible(no, "OE2WAO", st(1, 0))).toBe(true);
    expect(winlinkGroupVisible(no, "OE2WAO", st(0, 2))).toBe(true);
    expect(winlinkGroupVisible(no, "OE2WAO", st(0, 0, 123))).toBe(true);
    // Nur Entwürfe da: Gruppe bleibt sichtbar.
    expect(winlinkGroupVisible(no, "OE2WAO", { counts: { inbox_unread: 0, outbox: 0, drafts: 1, boards: [] }, last_ok_ms: null } as never)).toBe(true);
  });
});

describe("Winlink-Testbetrieb", () => {
  afterEach(() => setWinlinkTestModeForTests(null));
  const s = (on: boolean) =>
    ({ advanced: { emergency: { enabled: on, legal_ack_at: 1 } }, calls: [{ call: "OE2WAO", winlink: { enabled: true, packet: { enabled: true } } }] }) as never;

  it("Tests laufen ohne Testbetrieb; umschaltbar und zurücksetzbar", () => {
    expect(winlinkTestMode()).toBe(false);
    setWinlinkTestModeForTests(true);
    expect(winlinkTestMode()).toBe(true);
    setWinlinkTestModeForTests(null);
    expect(winlinkTestMode()).toBe(false);
    expect(WINLINK_TEST_HOST).toBe("cms-z.winlink.org");
  });

  it("Freigabe folgt den Notfallfunktionen; Packet im Testbetrieb nie", () => {
    setWinlinkTestModeForTests(true);
    expect(winlinkAllowed(s(true))).toBe(true);
    expect(winlinkAllowed(s(false))).toBe(false);
    expect(winlinkPacketAllowed(s(true))).toBe(false);
    expect(winlinkPacketAllowed(s(false))).toBe(false);
    expect(winlinkPacketOn(s(true), "OE2WAO")).toBe(false);
  });

  it("außerhalb des Testbetriebs ist Packet wie bisher", () => {
    expect(winlinkPacketAllowed(s(true))).toBe(true);
    expect(winlinkPacketAllowed(s(false))).toBe(false);
    expect(winlinkPacketOn(s(true), "OE2WAO")).toBe(true);
  });
});

describe("Winlink über Funkmodem", () => {
  afterEach(() => setWinlinkTestModeForTests(null));
  const s = (on: boolean, modem = true) =>
    ({ advanced: { emergency: { enabled: on, legal_ack_at: 1 } }, calls: [{ call: "OE2WAO", winlink: { enabled: true, modem: { enabled: modem } } }] }) as never;

  it("im Testbetrieb nie", () => {
    setWinlinkTestModeForTests(true);
    expect(winlinkModemAllowed(s(true))).toBe(false);
    expect(winlinkModemOn(s(true), "OE2WAO")).toBe(false);
  });

  it("mit Notfallfunktionen und eingeschaltetem Weg", () => {
    expect(winlinkModemAllowed(s(true))).toBe(true);
    expect(winlinkModemOn(s(true), "OE2WAO")).toBe(true);
    expect(winlinkModemOn(s(true, false), "OE2WAO")).toBe(false);
    expect(winlinkModemOn(s(false), "OE2WAO")).toBe(false);
  });

  it("Gateway: Rufzeichen, SSID nicht nötig (wie modem_gateway_valid)", () => {
    for (const g of ["OE0RMS", "OE0RMS-10", "oe0rms-15", "OE0RMS-0"]) expect(winlinkModemGatewayValid(g), g).toBe(true);
    for (const g of ["", "OE 0RMS", "OE0RMS-16", "OE0RMS-", "OE0RMSXY", "OE0/RMS"]) expect(winlinkModemGatewayValid(g), g).toBe(false);
  });
});
