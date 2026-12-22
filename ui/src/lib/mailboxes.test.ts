import { describe, expect, it } from "vitest";
import { mailboxEntries, mailboxKey } from "./mailboxes";
import { winlinkEnabled, winlinkPacketOn, winlinkTelnetOn } from "./winlink";

const mail = { host: "box.example", radio: { box_call: "" } };
function settings(notfall: boolean, wlEnabled = true) {
  return {
    advanced: { emergency: { enabled: notfall, legal_ack_at: 1 } },
    calls: [
      { call: "OE2WAO", mail, winlink: { enabled: wlEnabled, packet: { enabled: true } }, profiles: [] },
      { call: "OE2XYZ", mail, profiles: [] },
    ],
  } as never;
}
const ov = (extra: object = {}) =>
  [
    { call: "OE2WAO", configured: true, unread: 4, running: false, winlink: true, unread_prbox: 3, unread_winlink: 1, winlink_visible: true, ...extra },
    { call: "OE2XYZ", configured: true, unread: 0, running: false, unread_prbox: 0, unread_winlink: 0, winlink_visible: false },
  ] as never;
const keys = (e: { call: string; account: string | null }[]) => e.map((x) => mailboxKey(x as never));

describe("Postfachliste", () => {
  it("zwei Rufzeichen, Postfächer gruppiert", () => {
    const e = mailboxEntries(settings(true), ov(), {}, {});
    expect(keys(e)).toEqual(["OE2WAO|prbox", "OE2WAO|winlink", "OE2XYZ|prbox"]);
    expect(e.map((x) => x.unread)).toEqual([3, 1, 0]);
  });
  it("Notfall aus: kein Winlink-Postfach, auch mit Mails", () => {
    const wl = { OE2WAO: { counts: { inbox_unread: 5, outbox: 0, boards: [] }, last_ok_ms: 1 } } as never;
    const e = mailboxEntries(settings(false), ov({ winlink_visible: true }), {}, wl);
    expect(keys(e).some((k) => k.endsWith("|winlink"))).toBe(false);
    expect(keys(e)).toContain("OE2WAO|prbox");
  });
  it("Postfach kommt zurück", () => {
    const e = mailboxEntries(settings(true), ov({ winlink_visible: true }), {}, {});
    expect(keys(e)).toContain("OE2WAO|winlink");
  });
  it("gerade eingeschaltet: Postfach erscheint trotz veralteter Übersicht", () => {
    const e = mailboxEntries(settings(true), ov({ winlink_visible: false }), {}, {});
    expect(keys(e)).toContain("OE2WAO|winlink");
  });
  it("nicht eingerichtet", () => {
    const s = { advanced: { emergency: { enabled: true, legal_ack_at: 1 } }, calls: [{ call: "OE2ABC", profiles: [] }] } as never;
    const e = mailboxEntries(s, [{ call: "OE2ABC", configured: false, unread: 0, running: false }] as never, {}, {});
    expect(e).toEqual([{ call: "OE2ABC", account: null, unread: 0 }]);
    expect(mailboxKey(e[0])).toBe("OE2ABC|none");
  });
  it("Winlink aus, aber Mails da", () => {
    const wl = { OE2WAO: { counts: { inbox_unread: 2, outbox: 0, boards: [] }, last_ok_ms: null } } as never;
    const e = mailboxEntries(settings(true, false), [], {}, wl);
    const w = e.find((x) => x.account === "winlink");
    expect(w?.unread).toBe(2);
  });
  it("PR-Box aus den Einstellungen, nicht aus veralteter Übersicht", () => {
    // Übersicht noch „nicht eingerichtet“, Einstellungen haben schon einen Host: PR-Box da.
    const neu = mailboxEntries(settings(true), [{ call: "OE2WAO", configured: false, unread: 0, running: false }] as never, {}, {});
    expect(keys(neu)).toContain("OE2WAO|prbox");
    // Übersicht noch „eingerichtet“, Host in den Einstellungen gelöscht: keine PR-Box.
    const s = { advanced: { emergency: { enabled: false } }, calls: [{ call: "OE2WAO", mail: { host: "", radio: { box_call: "" } }, profiles: [] }] } as never;
    const weg = mailboxEntries(s, [{ call: "OE2WAO", configured: true, unread: 3, running: false }] as never, {}, {});
    expect(keys(weg)).toEqual(["OE2WAO|none"]);
  });
  it("frischer Stand geht vor der Übersicht", () => {
    const ms = { OE2WAO: { counts: { inbox_unread: 9 } } } as never;
    const e = mailboxEntries(settings(true), ov(), ms, {});
    expect(e[0].unread).toBe(9);
  });
});

describe("wirksame Winlink-Regel", () => {
  it("Notfall aus: alles false; telnet_enabled fehlt: Telnet an", () => {
    expect(winlinkEnabled(settings(false), "OE2WAO")).toBe(false);
    expect(winlinkTelnetOn(settings(false), "OE2WAO")).toBe(false);
    expect(winlinkPacketOn(settings(false), "OE2WAO")).toBe(false);
    expect(winlinkEnabled(settings(true), "OE2WAO")).toBe(true);
    expect(winlinkTelnetOn(settings(true), "OE2WAO")).toBe(true);
    expect(winlinkPacketOn(settings(true), "OE2WAO")).toBe(true);
  });
});
