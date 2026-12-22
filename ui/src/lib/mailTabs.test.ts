import { beforeEach, describe, expect, it } from "vitest";
import { get } from "svelte/store";
import type { MailStatus, SyncReport, WinlinkReport, WinlinkStatus } from "./api";
import { mailState, winlinkStates } from "./mail";
import { startMailTabs } from "./mailTabs";
import { applyEvent, mailSessions, resetTerminal, sessions, tabsSnapshot, unread, view } from "./stores";

const offen = (id: number) =>
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote: "OE0BOX-8", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });
const getrennt = (id: number) => applyEvent({ type: "SessionState", id, state: "Disconnected", reason: null });
const ids = () => get(sessions).map((s) => s.id);

function stand(session: number | null, errors: string[] | null = null): MailStatus {
  return {
    running: session !== null,
    last_ok_ms: null,
    last_report: errors === null ? null : ({ errors, finished_ms: 1 } as unknown as SyncReport),
    radio_session: session,
  } as unknown as MailStatus;
}

describe("Tabs der Mail-Automatik", () => {
  let stop: () => void;
  beforeEach(() => {
    stop?.();
    resetTerminal();
    mailState.set(null);
    winlinkStates.set({});
    view.set("mail");
    stop = startMailTabs();
  });

  it("Lauf ohne Fehler: Tab schließt nach dem Trennen", () => {
    offen(1);
    offen(5);
    mailState.set(stand(5));
    mailState.set(stand(null, []));
    expect(ids()).toEqual([1, 5]);
    getrennt(5);
    expect(ids()).toEqual([1]);
  });

  it("schon getrennt beim Laufende: Tab schließt sofort", () => {
    offen(5);
    mailState.set(stand(5));
    getrennt(5);
    mailState.set(stand(null, []));
    expect(ids()).toEqual([]);
  });

  it("Lauf mit Fehler: Tab bleibt bis zum nächsten Lauf", () => {
    offen(5);
    mailState.set(stand(5));
    getrennt(5);
    mailState.set(stand(null, ["Funk: Weg zur Box"]));
    expect(ids()).toEqual([5]);
    offen(6);
    mailState.set(stand(6));
    expect(ids()).toEqual([6]);
  });

  it("Empfang der Mail-Sitzung zählt nicht als ungelesen und wird nicht gespeichert", () => {
    offen(1);
    offen(5);
    mailState.set(stand(5));
    applyEvent({ type: "SessionData", id: 5, text: "OE2WAO de OE0BOX>" });
    applyEvent({ type: "SessionData", id: 1, text: "Hallo" });
    expect(get(unread)).toEqual({ 1: 1 });
    expect(get(mailSessions).has(5)).toBe(true);
    expect(tabsSnapshot().tabs).toHaveLength(1);
  });

  /** Stand des Winlink-Kontos: Sitzung über Packet, Fehler des letzten Laufs. */
  const wl = (session: number | null, error: string | null | undefined = undefined) => ({
    OE2WAO: {
      account: "winlink",
      call: "OE2WAO",
      running: session !== null,
      packet_session: session,
      packet_gateway: "OE2XZR-11",
      last_report: error === undefined ? null : ({ error, finished_ms: 1 } as unknown as WinlinkReport),
    } as unknown as WinlinkStatus,
  });

  it("Winlink über Packet: Tab wie beim PR-Box-Abruf (ohne Fehler zu, mit Fehler bleibt er)", () => {
    offen(1);
    offen(5);
    winlinkStates.set(wl(5));
    expect(get(mailSessions).has(5)).toBe(true);
    applyEvent({ type: "SessionData", id: 5, text: "[WL2K-5.0-B2FWIHJM$]" });
    expect(get(unread)).toEqual({});
    winlinkStates.set(wl(null, null));
    getrennt(5);
    expect(ids()).toEqual([1]);
    offen(6);
    winlinkStates.set(wl(6));
    getrennt(6);
    winlinkStates.set(wl(null, "Winlink-Anmeldung abgelehnt"));
    expect(ids()).toEqual([1, 6]);
  });

  /** Stand mit Kontoprüfung über Packet: läuft (Sitzung) oder beendet mit Ergebnis. */
  const pruefung = (session: number | null, checkError: string | null | undefined, syncError: string | null | undefined) => {
    const st = wl(null, syncError).OE2WAO as unknown as Record<string, unknown>;
    return {
      OE2WAO: {
        ...st,
        running: session !== null,
        packet_session: session,
        checking: session !== null,
        last_check: checkError === undefined ? null : { error: checkError, finished_ms: 2 },
      } as unknown as WinlinkStatus,
    };
  };

  it("Konto prüfen über Packet: mit Fehler bleibt der Tab, auch nach fehlerfreiem Abgleich", () => {
    offen(5);
    winlinkStates.set(pruefung(5, undefined, null));
    expect(get(mailSessions).has(5)).toBe(true);
    getrennt(5);
    winlinkStates.set(pruefung(null, "Winlink-Anmeldung abgelehnt", null));
    expect(ids()).toEqual([5]);
  });

  it("Konto prüfen über Packet: ohne Fehler zu, auch nach fehlerhaftem oder ohne Abgleich", () => {
    offen(5);
    winlinkStates.set(pruefung(5, undefined, "Zeitüberschreitung"));
    getrennt(5);
    winlinkStates.set(pruefung(null, null, "Zeitüberschreitung"));
    expect(ids()).toEqual([]);
    offen(6);
    winlinkStates.set(pruefung(6, undefined, undefined));
    getrennt(6);
    winlinkStates.set(pruefung(null, null, undefined));
    expect(ids()).toEqual([]);
  });

  it("PR-Box und Winlink gleichzeitig: beide Sitzungen sind Mail-Tabs", () => {
    offen(5);
    offen(6);
    mailState.set(stand(5));
    winlinkStates.set(wl(6));
    expect([...get(mailSessions)].sort()).toEqual([5, 6]);
    expect(ids()).toEqual([5, 6]);
  });
});
