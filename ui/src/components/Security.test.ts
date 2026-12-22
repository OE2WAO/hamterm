import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  stationInfo: vi.fn(() => Promise.reject("x")),
  peerKeys: vi.fn(),
  setPeerKeyStatus: vi.fn(() => Promise.resolve()),
  send: vi.fn(() => Promise.resolve(1)),
}));

import InfoPanel from "./InfoPanel.svelte";
import TabBar from "./TabBar.svelte";
import TerminalPane from "./TerminalPane.svelte";
import KeyWarningDialog from "./KeyWarningDialog.svelte";
import { peerKeys, setPeerKeyStatus, type HamtermInfo, type PeerKey, type SecurityInfo, type TrustLevel } from "../lib/api";
import { setLang } from "../lib/i18n";
import { clearStationCache } from "../lib/stationCache";
import { applyEvent, closeKeyDialog, keyPending, resetTerminal, selectSession, sessions, settings, transcripts } from "../lib/stores";

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

const stats = { blocks_tx: 0, blocks_rx: 0, payload_tx: 0, payload_rx: 0, wire_tx: 0, wire_rx: 0, chat_raw_tx: 0, chat_sent_tx: 0, chat_raw_rx: 0, chat_sent_rx: 0 };
const sec = (trust: TrustLevel, extra: Partial<SecurityInfo> = {}): SecurityInfo => ({
  peer_call: "OE2ABC",
  peer_fingerprint: "a1b2 c3d4 e5f6 0718",
  peer_pubkey: "ab".repeat(32),
  trust,
  check_code: "1111 2222 3333 4444 5555 6666 7777 8888",
  tag_failures: 0,
  encryption: null,
  keychange: false,
  new_key: false,
  other_keys: false,
  ...extra,
});
const info = (extra: Partial<HamtermInfo> = {}): HamtermInfo => ({
  state: "active",
  protocol: 3,
  peer_version: "0.6.0",
  peer_caps: "H",
  reason: null,
  stats,
  dict: 2,
  ...extra,
});
const hm = (i: HamtermInfo) => applyEvent({ type: "Hamterm", id: 1, info: i });

function oeffne() {
  applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2ABC", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
  applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
}

function einhaengen(comp: unknown, props: Record<string, unknown>) {
  const target = document.createElement("div");
  document.body.appendChild(target);
  return { target, app: mount(comp as never, { target, props: props as never }) };
}

const q = (t: HTMLElement, id: string) => t.querySelector(`[data-testid="${id}"]`) as HTMLElement | null;

beforeEach(() => {
  setLang("de");
  resetTerminal();
  clearStationCache();
  document.body.innerHTML = "";
  settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [{ id: 4, name: "AXUDP" }], ui: { theme: "system", lang: "de" } } as never);
  vi.mocked(peerKeys).mockReset();
  vi.mocked(setPeerKeyStatus).mockReset().mockResolvedValue(undefined);
});

describe("Tab: Symbol je Vertrauensstufe", () => {
  it.each([
    ["confirmed", "✓"],
    ["unconfirmed", "○"],
    ["disputed", "⚠"],
  ] as const)("%s", async (trust, zeichen) => {
    oeffne();
    hm(info({ security: sec(trust) }));
    const { target, app } = einhaengen(TabBar, {});
    await warten();
    const s = q(target, "tab-sig")!;
    expect(s.dataset.trust).toBe(trust);
    expect(s.textContent).toBe(zeichen);
    expect(s.className).toContain(trust);
    expect(s.getAttribute("role")).toBe("img");
    expect(s.getAttribute("aria-label")).toBeTruthy();
    unmount(app);
  });

  it("Prüfzeichen-Fehler: Warnzeichen statt grün, Tooltip mit Anzahl", async () => {
    oeffne();
    hm(info({ security: sec("confirmed", { tag_failures: 3 }) }));
    const { target, app } = einhaengen(TabBar, {});
    await warten();
    const s = q(target, "tab-sig")!;
    expect(s.textContent).toBe("⚠");
    expect(s.className).not.toContain("confirmed");
    expect(s.getAttribute("title")).toBe("Prüfzeichen-Fehler: 3");
    unmount(app);
  });

  it("während der Authentisierung und ohne Signatur kein Symbol", async () => {
    oeffne();
    hm(info({ authenticating: true }));
    const { target, app } = einhaengen(TabBar, {});
    await warten();
    expect(q(target, "tab-sig")).toBeNull();
    unmount(app);
  });

  it("dauerhaftes Abzeichen nach BYE ohne Prüfzeichen, bis der Modus wieder aktiv ist", async () => {
    oeffne();
    hm(info({ security: sec("confirmed") }));
    applyEvent({ type: "HamtermNote", id: 1, note: { kind: "EndedUnverified" } });
    hm(info({ state: "off", protocol: 0, reason: "Modus beendet (nicht bestätigt)" }));
    const { target, app } = einhaengen(TabBar, {});
    await warten();
    expect(q(target, "tab-ended-unverified")?.textContent).toBe("Modus beendet (nicht bestätigt)");
    unmount(app);
    // Modus läuft wieder: Abzeichen weg.
    hm(info({ security: sec("confirmed") }));
    const e2 = einhaengen(TabBar, {});
    await warten();
    expect(q(e2.target, "tab-ended-unverified")).toBeNull();
    unmount(e2.app);
  });

  it("ohne unsigniertes BYE kein Abzeichen", async () => {
    oeffne();
    hm(info({ security: sec("confirmed") }));
    hm(info({ state: "off", protocol: 0 }));
    const { target, app } = einhaengen(TabBar, {});
    await warten();
    expect(q(target, "tab-ended-unverified")).toBeNull();
    unmount(app);
  });
});

describe("Info-Spalte: Abschnitt Sicherheit", () => {
  const zeilen = (t: HTMLElement) => [...q(t, "info-sec")!.querySelectorAll("dt")].map((d) => [d.textContent, d.nextElementSibling?.textContent]);

  it("Authentisierung läuft: keine Echtheitsanzeige", async () => {
    oeffne();
    hm(info({ authenticating: true }));
    const { target, app } = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(zeilen(target)).toEqual([["Authentisierung", "Authentisierung läuft"]]);
    unmount(app);
  });

  it("nach der Authentisierung: Signatur, Fingerabdruck, Prüfcode, Fehler, Verfahren, Verschlüsselung", async () => {
    oeffne();
    hm(info({ security: sec("unconfirmed", { tag_failures: 2 }) }));
    const { target, app } = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    const z = zeilen(target);
    expect(z).toContainEqual(["Signatur", "Station echt – unbestätigt"]);
    expect(z).toContainEqual(["Fingerabdruck", "a1b2 c3d4 e5f6 0718"]);
    expect(z).toContainEqual(["Prüfcode", "1111 2222 3333 4444 5555 6666 7777 8888"]);
    expect(z).toContainEqual(["Prüfzeichen-Fehler", "2"]);
    expect(z).toContainEqual(["Verfahren", "Ed25519 · X25519 · HMAC-SHA256/64"]);
    expect(z).toContainEqual(["Inhaltsschutz", "aus"]);
    unmount(app);
  });

  it("bestätigt, strittig (mit Knopf Entscheiden) und ohne Signatur", async () => {
    oeffne();
    hm(info({ security: sec("confirmed") }));
    let e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "sec-sig")?.textContent).toBe("Station echt – bestätigt");
    expect(q(e.target, "sec-decide")).toBeNull();
    unmount(e.app);

    hm(info({ security: sec("disputed") }));
    e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "sec-sig")?.textContent).toBe("Warnung: Schlüssel strittig");
    keyPending.set([]);
    q(e.target, "sec-decide")!.click();
    expect(get(keyPending)).toEqual([1]);
    unmount(e.app);

    hm(info({ protocol: 2, security: null, no_signature: true }));
    e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "sec-none")?.textContent).toBe("Gegenstelle ohne Signatur");
    unmount(e.app);
  });

  it("ohne Version 3 kein Abschnitt", async () => {
    oeffne();
    hm(info({ protocol: 2 }));
    const { target, app } = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(target, "info-sec")).toBeNull();
    unmount(app);
  });
});

describe("Terminal: nicht bestätigte Zeile und Systemzeilen", () => {
  it("unbestätigter Text trägt Warnklasse und Hinweis, bestätigter nicht und beide bleiben getrennt", async () => {
    oeffne();
    applyEvent({ type: "SessionData", id: 1, text: "echt\r" });
    applyEvent({ type: "SessionData", id: 1, text: "gefälscht\r", unverified: true });
    applyEvent({ type: "SessionData", id: 1, text: "wieder echt\r" });
    expect(get(transcripts)[1].filter((x) => x.k === "out").map((x) => x.k === "out" && !!x.unverified)).toEqual([false, true, false]);
    const { target, app } = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    const zeilen = [...target.querySelectorAll(".e-out")];
    expect(zeilen).toHaveLength(3);
    expect(zeilen.map((z) => z.classList.contains("unverified"))).toEqual([false, true, false]);
    expect(zeilen[1].querySelector('[data-testid="unverified-mark"]')?.textContent).toBe("nicht bestätigt");
    expect(zeilen[0].querySelector('[data-testid="unverified-mark"]')).toBeNull();
    unmount(app);
  });

  it("Meldungen werden zu Systemzeilen (Lücke, Rufzeichen, ohne Signatur)", async () => {
    oeffne();
    applyEvent({ type: "HamtermNote", id: 1, note: { kind: "BlocksMissing", count: 3 } });
    applyEvent({ type: "HamtermNote", id: 1, note: { kind: "CallMismatch", declared: "OE2ABC", seen: "OE2XZR" } });
    applyEvent({ type: "HamtermNote", id: 1, note: { kind: "NoSignature" } });
    const { target, app } = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    const t = target.textContent ?? "";
    expect(t).toContain("3 Blöcke fehlen");
    expect(t).toContain("Gegenstelle meldet sich als OE2ABC, verbunden über OE2XZR");
    expect(t).toContain("Gegenstelle ohne Signatur");
    unmount(app);
  });

  it("strittiger Schlüssel öffnet den Warnungsdialog im Terminal", async () => {
    vi.mocked(peerKeys).mockResolvedValue([]);
    oeffne();
    hm(info({ security: sec("disputed") }));
    const { target, app } = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    expect(q(document.body, "kw-dialog")).not.toBeNull();
    expect(get(keyPending)).toEqual([1]);
    unmount(app);
    void target;
  });
});

describe("Warnungsdialog", () => {
  const key = (pubkey: string, fingerprint: string, status: PeerKey["status"]): PeerKey => ({
    pubkey, fingerprint, status, first_seen_ms: 0, last_seen_ms: 0, check_code: null,
  });
  const NEU = "ab".repeat(32);
  const ALT = "cd".repeat(32);
  const ERS = "ef".repeat(32);

  async function offen() {
    oeffne();
    hm(info({ security: sec("disputed") }));
    vi.mocked(peerKeys).mockResolvedValue([
      key(ALT, "9999 8888 7777 6666", "confirmed"),
      key(ERS, "0000 1111 2222 3333", "replaced"),
      key(NEU, "a1b2 c3d4 e5f6 0718", "disputed"),
    ]);
    const onclose = vi.fn();
    const e = einhaengen(KeyWarningDialog, { session: get(sessions)[0], onclose });
    await warten();
    return { ...e, onclose };
  }

  it("Text, Fingerabdrücke alt/neu (ersetzte nicht gezählt)", async () => {
    const { target, app } = await offen();
    expect(q(target, "kw-question")?.textContent).toBe("Weiterer Rechner von OE2ABC oder fremder Sender?");
    expect(q(target, "kw-old")?.textContent).toBe("9999 8888 7777 6666");
    expect(q(target, "kw-new")?.textContent).toBe("a1b2 c3d4 e5f6 0718");
    expect(peerKeys).toHaveBeenCalledWith("OE2ABC");
    unmount(app);
  });

  it("Prüfcode vergleichen zeigt beide Teile, Stimmt überein → confirmed", async () => {
    const { target, app, onclose } = await offen();
    expect(q(target, "kw-code")).toBeNull();
    q(target, "kw-compare")!.click();
    await warten();
    expect(q(target, "kw-code-1")?.textContent).toBe("1111 2222 3333 4444");
    expect(q(target, "kw-code-2")?.textContent).toBe("5555 6666 7777 8888");
    q(target, "kw-match")!.click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenCalledWith("OE2ABC", NEU, "confirm");
    expect(onclose).toHaveBeenCalled();
    unmount(app);
  });

  it("Zusätzlich annehmen → add_also, Ersetzen → replace", async () => {
    let e = await offen();
    q(e.target, "kw-add")!.click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenLastCalledWith("OE2ABC", NEU, "add_also");
    unmount(e.app);

    e = await offen();
    q(e.target, "kw-replace")!.click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenLastCalledWith("OE2ABC", NEU, "replace");
    unmount(e.app);
  });

  it("Später schließt ohne Befehl, Tab bleibt rot", async () => {
    const { target, app, onclose } = await offen();
    q(target, "kw-later")!.click();
    await warten();
    expect(setPeerKeyStatus).not.toHaveBeenCalled();
    expect(onclose).toHaveBeenCalled();
    expect(get(sessions)[0].hamterm?.security?.trust).toBe("disputed");
    unmount(app);
  });

  it("Fehler der Aktion bleibt sichtbar, Dialog bleibt offen", async () => {
    const { target, app, onclose } = await offen();
    vi.mocked(setPeerKeyStatus).mockRejectedValueOnce("kaputt");
    q(target, "kw-add")!.click();
    await warten();
    expect(target.querySelector('[role="alert"]')?.textContent).toContain("kaputt");
    expect(onclose).not.toHaveBeenCalled();
    unmount(app);
  });
});

describe("Entscheidungen, Warteschlange und genauer Schlüssel", () => {
  const key = (pubkey: string, fingerprint: string, status: PeerKey["status"]): PeerKey => ({
    pubkey, fingerprint, status, first_seen_ms: 0, last_seen_ms: 0, check_code: null,
  });

  it("die Oberfläche zeigt nur, was die Engine meldet: nach der Aktion kein eigenes Umschalten, späteres Ereignis bleibt maßgeblich", async () => {
    oeffne();
    hm(info({ security: sec("disputed") }));
    vi.mocked(peerKeys).mockResolvedValue([key("ab".repeat(32), "a1b2 c3d4 e5f6 0718", "disputed")]);
    const { target, app } = einhaengen(KeyWarningDialog, { session: get(sessions)[0], onclose: vi.fn() });
    await warten();
    q(target, "kw-add")!.click();
    await warten();
    // Noch keine Engine-Meldung: Anzeige unverändert strittig.
    expect(get(sessions)[0].hamterm?.security?.trust).toBe("disputed");
    // Engine meldet die neue Stufe; ein späteres Zählerereignis dreht sie nicht zurück.
    hm(info({ security: sec("unconfirmed") }));
    hm(info({ security: sec("unconfirmed", { tag_failures: 0 }), stats: { ...stats, blocks_rx: 5 } }));
    expect(get(sessions)[0].hamterm?.security?.trust).toBe("unconfirmed");
    expect(get(keyPending)).toEqual([]);
    unmount(app);
  });

  it("A: Stimmt überein nur mit vollständigem Prüfcode", async () => {
    oeffne();
    hm(info({ security: sec("disputed", { check_code: "1111 2222" }) }));
    vi.mocked(peerKeys).mockResolvedValue([key("ab".repeat(32), "a1b2 c3d4 e5f6 0718", "disputed")]);
    const { target, app } = einhaengen(KeyWarningDialog, { session: get(sessions)[0], onclose: vi.fn() });
    await warten();
    q(target, "kw-compare")!.click();
    await warten();
    expect(q(target, "kw-code-missing")).not.toBeNull();
    expect(q(target, "kw-code-1")).toBeNull();
    expect((q(target, "kw-match") as HTMLButtonElement).disabled).toBe(true);
    unmount(app);
  });

  it("B: Aktion auf den genau gemeldeten Schlüssel, auch bei gleichem Fingerabdruck-Text", async () => {
    oeffne();
    const gleich = "a1b2 c3d4 e5f6 0718";
    hm(info({ security: sec("disputed", { peer_pubkey: "11".repeat(32), peer_fingerprint: gleich }) }));
    vi.mocked(peerKeys).mockResolvedValue([
      key("22".repeat(32), gleich, "confirmed"),
      key("11".repeat(32), gleich, "disputed"),
    ]);
    const { target, app } = einhaengen(KeyWarningDialog, { session: get(sessions)[0], onclose: vi.fn() });
    await warten();
    q(target, "kw-replace")!.click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenCalledWith("OE2ABC", "11".repeat(32), "replace");
    unmount(app);
  });

  it("C: Systemzeile und Dialog auch bei neuem Schlüssel oder neuer Stufe, nicht nur beim ersten Mal", async () => {
    oeffne();
    const warn = () => get(transcripts)[1].filter((x) => x.k === "sys" && x.key === "sys_sec_disputed").length;
    hm(info({ security: sec("unconfirmed") }));
    expect(get(keyPending)).toEqual([]);
    hm(info({ security: sec("disputed") }));
    expect(warn()).toBe(1);
    expect(get(keyPending)).toEqual([1]);
    // Später, dann gleiches Ereignis erneut: kein neues Öffnen, keine zweite Zeile.
    closeKeyDialog(1);
    hm(info({ security: sec("disputed"), stats: { ...stats, blocks_rx: 1 } }));
    expect(get(keyPending)).toEqual([]);
    expect(warn()).toBe(1);
    // Anderer Schlüssel, gleiche Stufe: neue Zeile und Dialog.
    hm(info({ security: sec("disputed", { peer_pubkey: "cd".repeat(32) }) }));
    expect(warn()).toBe(2);
    expect(get(keyPending)).toEqual([1]);
  });

  it("Fremdes Grundrufzeichen: strittig, aber keine Zeile „anderer Schlüssel“ und kein Warnungsdialog", async () => {
    oeffne();
    applyEvent({ type: "HamtermNote", id: 1, note: { kind: "CallMismatch", declared: "OE5DXL", seen: "OE9XYZ" } });
    hm(info({ security: sec("disputed", { peer_call: "OE5DXL", call_mismatch: true }) }));
    const zeilen = get(transcripts)[1].flatMap((x) => (x.k === "sys" ? [x.key] : []));
    expect(zeilen).toContain("sys_hm_call_mismatch");
    expect(zeilen).not.toContain("sys_sec_disputed");
    expect(get(keyPending)).toEqual([]);
    selectSession(1);
    expect(get(keyPending)).toEqual([]);
    const { target, app } = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(target, "sec-decide")).toBeNull();
    unmount(app);
  });

  it("D: Warteschlange mehrerer Sitzungen; Später nimmt heraus, erneut nur beim Aktivieren des Tabs", async () => {
    oeffne();
    applyEvent({ type: "SessionOpened", id: 2, local: "OE2WAO-1", remote: "OE2DEF", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    applyEvent({ type: "SessionState", id: 2, state: "Connected", reason: null });
    hm(info({ security: sec("disputed") }));
    applyEvent({ type: "Hamterm", id: 2, info: info({ security: sec("disputed", { peer_call: "OE2DEF", peer_pubkey: "ee".repeat(32) }) }) });
    expect(get(keyPending)).toEqual([1, 2]);
    closeKeyDialog(1);
    expect(get(keyPending)).toEqual([2]);
    // Zählerereignisse öffnen nicht erneut.
    hm(info({ security: sec("disputed"), stats: { ...stats, blocks_rx: 9 } }));
    expect(get(keyPending)).toEqual([2]);
    // Tab aktivieren: erneut gefragt.
    selectSession(1);
    expect(get(keyPending)).toEqual([2, 1]);
    // Entscheidung der Engine entfernt den Eintrag.
    hm(info({ security: sec("confirmed") }));
    expect(get(keyPending)).toEqual([2]);
  });
});
