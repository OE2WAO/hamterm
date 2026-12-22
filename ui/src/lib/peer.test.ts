import { beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";

vi.mock("./api", async (orig) => ({
  ...(await orig<typeof import("./api")>()),
  fetchPeerInfo: vi.fn(() => Promise.resolve()),
  stationInfo: vi.fn(),
  saveStation: vi.fn(),
  ensurePathContacts: vi.fn(),
}));

import { ensurePathContacts, fetchPeerInfo, saveStation, stationInfo, type PeerInfoOutcome, type Station } from "./api";
import { setLang, t } from "./i18n";
import { applyEvent, requestPeerInfo, resetTerminal, sessions, transcripts } from "./stores";

function oeffne(id = 1) {
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote: "OE5DXL", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
  applyEvent({ type: "SessionState", id, state: "Connected", reason: null });
}
const sys = (id = 1) => get(transcripts)[id].filter((e) => e.k === "sys") as { key: string; vars?: Record<string, string>; warn?: boolean }[];
const letzte = (id = 1) => sys(id)[sys(id).length - 1];
const peer = (id = 1) => get(sessions).find((s) => s.id === id)!;

describe("hamterm-Gegenstelle", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    vi.mocked(fetchPeerInfo).mockReset();
    vi.mocked(fetchPeerInfo).mockResolvedValue(undefined);
    oeffne();
  });

  it("PeerDetected setzt und löscht die Version mit Systemzeile", () => {
    expect(peer().peer).toBeNull();
    applyEvent({ type: "PeerDetected", id: 1, call: "OE5DXL", version: "0.1.1" });
    expect(peer().peer).toBe("0.1.1");
    expect(letzte()).toMatchObject({ key: "sys_peer", vars: { call: "OE5DXL", version: "0.1.1" } });
    applyEvent({ type: "PeerDetected", id: 1, call: "OE5DXL", version: null });
    expect(peer().peer).toBeNull();
    expect(letzte()).toMatchObject({ key: "sys_peer_lost", vars: { call: "OE5DXL" } });
  });

  const ergebnis = (outcome: PeerInfoOutcome) => {
    applyEvent({ type: "PeerInfoResult", id: 1, call: "OE5DXL", outcome });
  };

  it("neu angelegter Kontakt bekommt den Pfad der Verbindung", async () => {
    resetTerminal();
    applyEvent({ type: "SessionOpened", id: 2, local: "OE2WAO-1", remote: "OE2XGR", port: 4, via: ["DB0ABC"], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    applyEvent({ type: "SessionState", id: 2, state: "Connected", reason: null });
    applyEvent({ type: "SessionHops", id: 2, hops: ["OE5DXL"] });
    const neu = { call: "OE5DXL", kind: "User", path: "" } as Station;
    vi.mocked(stationInfo).mockResolvedValue({ station: neu } as never);
    vi.mocked(saveStation).mockImplementation(async (s) => s);
    vi.mocked(ensurePathContacts).mockResolvedValue([]);
    applyEvent({ type: "PeerInfoResult", id: 2, call: "OE5DXL", outcome: { kind: "Merged", entry: "OE5DXL", created: true, changed: ["name"] } });
    await vi.waitFor(() => expect(letzte(2)).toMatchObject({ key: "sys_peer_path", vars: { entry: "OE5DXL", path: "V DB0ABC, OE2XGR" } }));
    expect(vi.mocked(saveStation).mock.calls[0]).toEqual([{ ...neu, path: "V DB0ABC, OE2XGR" }, "OE5DXL"]);
    expect(ensurePathContacts).toHaveBeenCalledWith("OE5DXL", "V DB0ABC, OE2XGR");
    // Vorhandener Kontakt (nicht neu angelegt): Pfad bleibt unberührt.
    vi.mocked(saveStation).mockClear();
    applyEvent({ type: "PeerInfoResult", id: 2, call: "OE5DXL", outcome: { kind: "Merged", entry: "OE5DXL", created: false, changed: ["qth"] } });
    await Promise.resolve();
    expect(saveStation).not.toHaveBeenCalled();
  });

  it("PeerInfoResult je Ausgang: Systemzeile, peerBusy zurück", async () => {
    const faelle: [PeerInfoOutcome, Record<string, unknown>][] = [
      [{ kind: "Merged", entry: "OE5DXL", created: false, changed: ["name", "qth"] }, { key: "sys_peer_merged", vars: { call: "OE5DXL", fields: "Name, QTH" } }],
      [{ kind: "Merged", entry: "OE5DXL", created: true, changed: ["locator", "email", "website", "note"] }, { key: "sys_peer_created", vars: { entry: "OE5DXL", fields: "Locator, E-Mail, Webseite, Notizen" } }],
      [{ kind: "Merged", entry: "OE5DXL", created: false, changed: [] }, { key: "sys_peer_current", vars: { call: "OE5DXL" } }],
      [{ kind: "NoAnswer" }, { key: "sys_peer_noanswer", warn: true }],
      [{ kind: "Unreadable" }, { key: "sys_peer_unreadable", warn: true }],
      [{ kind: "Empty" }, { key: "sys_peer_empty", vars: { call: "OE5DXL" } }],
      [{ kind: "Failed", message: "kaputt" }, { key: "sys_peer_failed", vars: { call: "OE5DXL", message: "kaputt" }, warn: true }],
    ];
    for (const [o, erwartet] of faelle) {
      await requestPeerInfo(1, "OE5DXL");
      expect(peer().peerBusy).toBe(true);
      ergebnis(o);
      expect(letzte()).toMatchObject(erwartet);
      expect(peer().peerBusy).toBe(false);
    }
  });

  it("requestPeerInfo: Anfrage-Zeile, Fehler gibt peerBusy frei", async () => {
    await requestPeerInfo(1, "OE5DXL");
    expect(fetchPeerInfo).toHaveBeenCalledWith(1);
    expect(letzte()).toMatchObject({ key: "sys_peer_req", vars: { call: "OE5DXL" } });
    ergebnis({ kind: "NoAnswer" });
    vi.mocked(fetchPeerInfo).mockRejectedValue("nicht verbunden");
    await requestPeerInfo(1, "OE5DXL");
    expect(letzte()).toMatchObject({ key: "sys_peer_failed", vars: { call: "OE5DXL", message: "nicht verbunden" }, warn: true });
    expect(peer().peerBusy).toBe(false);
  });

  it("PeerInfoServed: Systemzeile „hat deine Stationsangaben abgeholt“", () => {
    applyEvent({ type: "PeerInfoServed", id: 1, call: "OE5DXL" });
    expect(letzte()).toMatchObject({ key: "sys_peer_served", vars: { call: "OE5DXL" } });
    expect(get(t)("sys_peer_served")).toContain("hat deine Stationsangaben abgeholt");
  });
});

describe("hamterm-Modus im Store", () => {
  const info = (state: "off" | "offered" | "active", reason: string | null = null) => ({
    type: "Hamterm" as const,
    id: 1,
    info: {
      state,
      protocol: state === "active" ? 1 : 0,
      peer_version: "0.6.0",
      peer_caps: "H",
      reason,
      stats: { blocks_tx: 0, blocks_rx: 0, payload_tx: 0, payload_rx: 0, wire_tx: 0, wire_rx: 0, chat_raw_tx: 0, chat_sent_tx: 0, chat_raw_rx: 0, chat_sent_rx: 0 },
      dict: null,
    },
  });

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    oeffne();
  });

  it("active setzt den Stand mit Systemzeile, off mit Grund meldet das Ende", () => {
    const vor = sys().length;
    applyEvent(info("offered"));
    expect(sys()).toHaveLength(vor);
    applyEvent(info("active"));
    expect(peer().hamterm?.state).toBe("active");
    expect(letzte()).toMatchObject({ key: "sys_hmode_on" });
    applyEvent(info("active"));
    expect(sys().filter((s) => s.key === "sys_hmode_on")).toHaveLength(1);
    applyEvent(info("off", "keine Antwort"));
    expect(peer().hamterm?.state).toBe("off");
    expect(letzte()).toMatchObject({ key: "sys_hmode_off", vars: { reason: "keine Antwort" } });
  });

  it("Ablehnung ohne aktiven Modus erzeugt keine Ende-Zeile", () => {
    const vor = sys().length;
    applyEvent(info("offered"));
    applyEvent(info("off", "abgelehnt"));
    expect(sys()).toHaveLength(vor);
    expect(peer().hamterm?.reason).toBe("abgelehnt");
  });
});
