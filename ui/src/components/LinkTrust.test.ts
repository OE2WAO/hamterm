// Kurzzeile der Link-Parameter, Schlüssel prüfen aus Terminal/Info-Spalte,
// Zustellsymbol und Hilfezeile (0.6.1).
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  stationInfo: vi.fn(() => Promise.reject("x")),
  peerKeys: vi.fn(() => Promise.resolve([])),
  setPeerKeyStatus: vi.fn(() => Promise.resolve()),
  send: vi.fn(() => Promise.resolve(1)),
}));

import InfoPanel from "./InfoPanel.svelte";
import TerminalPane from "./TerminalPane.svelte";
import KeyCheckDialog from "./KeyCheckDialog.svelte";
import Composer from "./Composer.svelte";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { setPeerKeyStatus, type HamtermInfo, type LinkStats, type SecurityInfo, type TrustLevel } from "../lib/api";
import { setLang } from "../lib/i18n";
import { clearStationCache } from "../lib/stationCache";
import { applyEvent, keyCheck, keyPending, openKeyCheck, peerSignal, peerTxDelay, portBadFrames, portFx25, portAudio, resetTerminal, sessions, settings } from "../lib/stores";

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

const hstats = { blocks_tx: 0, blocks_rx: 0, payload_tx: 0, payload_rx: 0, wire_tx: 0, wire_rx: 0, chat_raw_tx: 0, chat_sent_tx: 0, chat_raw_rx: 0, chat_sent_rx: 0 };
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
  stats: hstats,
  dict: 2,
  ...extra,
});
const hm = (i: HamtermInfo) => applyEvent({ type: "Hamterm", id: 1, info: i });
const link = (extra: Partial<LinkStats> = {}) =>
  applyEvent({
    type: "SessionStats",
    id: 1,
    stats: { tx_frames: 3, rx_frames: 2, tx_bytes: 100, rx_bytes: 80, retries: 0, rtt_ms: 900, t1_ms: 4200, t1_running: false, t2_ms: 200, t3_ms: 180000, tries: 0, n2: 10, unacked: 0, queued: 0, maxframe: 4, window: 4, paclen: 256, ...extra } as LinkStats,
  });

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
  vi.mocked(setPeerKeyStatus).mockReset().mockResolvedValue(undefined);
});

describe("Info-Spalte: Kurzzeile der Link-Parameter", () => {
  it("zeigt T1, U und M; T, Q und RNR nur bei Bedarf", async () => {
    oeffne();
    link();
    const { target, app } = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    const zeile = q(target, "link-line")!;
    expect(zeile).not.toBeNull();
    // Ganz oben in der Spalte.
    expect(target.querySelector("aside")!.firstElementChild).toBe(zeile);
    expect(q(target, "ll-t1")!.textContent).toBe("4,2 s");
    expect(q(target, "ll-t1")!.classList.contains("run")).toBe(false);
    expect(q(target, "ll-u")!.textContent).toBe("U0");
    expect(q(target, "ll-u")!.className).not.toMatch(/warn|err/);
    expect(q(target, "ll-m")!.textContent).toBe("M4");
    // T immer sichtbar; 0 = keine Wiederholung offen (neutral).
    expect(q(target, "ll-t")!.textContent).toBe("T0");
    expect(q(target, "ll-t")!.className).not.toMatch(/warn|err/);
    expect(q(target, "ll-t")!.title).toContain("keine Wiederholung offen");
    expect(q(target, "ll-q")).toBeNull();
    expect(q(target, "ll-busy")).toBeNull();

    link({ t1_ms: 850, t1_running: true, unacked: 2, window: 3, tries: 3, queued: 5, peer_busy: true });
    await warten();
    expect(q(target, "ll-t1")!.textContent).toBe("850 ms");
    expect(q(target, "ll-t1")!.classList.contains("run")).toBe(true);
    expect(q(target, "ll-u")!.textContent).toBe("U2");
    expect(q(target, "ll-u")!.title).toBe("Unbestätigte Frames: 2 von 4");
    expect(q(target, "ll-u")!.className).toContain("warn");
    expect(q(target, "ll-m")!.textContent).toBe("M3");
    expect(q(target, "ll-t")!.textContent).toBe("T3");
    expect(q(target, "ll-t")!.className).toContain("warn");
    expect(q(target, "ll-t")!.title).toBe("Sendeversuch (Tries): 3 von 10");
    expect(q(target, "ll-q")!.textContent).toBe("Q5");
    expect(q(target, "ll-busy")!.textContent).toBe("RNR");

    // Kurz vor N2: rot.
    link({ tries: 8 });
    await warten();
    expect(q(target, "ll-t")!.className).toContain("err");
    // Fenster voll (U = Maxframe): rot.
    link({ unacked: 4 });
    await warten();
    expect(q(target, "ll-u")!.className).toContain("err");
    unmount(app);
  });

  it("ohne Link-Werte oder nach dem Trennen: Leiste bleibt (gleiche Höhe), zeigt nur den Zustand", async () => {
    oeffne();
    let e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "link-line")).not.toBeNull();
    expect(q(e.target, "ll-off")!.textContent).toBe("Verbunden");
    expect(q(e.target, "ll-u")).toBeNull();
    unmount(e.app);
    link();
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "ll-off")!.textContent).toBe("Getrennt");
    expect(q(e.target, "ll-t1")).toBeNull();
    unmount(e.app);
  });

  it("Soundkarten-Port: DCD rechts in der Leiste, auch ohne Link-Werte; andere Ports ohne DCD", async () => {
    portAudio.set({});
    oeffne();
    let e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "ll-dcd")).toBeNull();
    applyEvent({ type: "PortAudio", id: 4, level_dbfs: -20, dcd: false });
    await warten();
    expect(q(e.target, "ll-dcd")!.textContent).toBe("DCD");
    expect(q(e.target, "ll-dcd")!.classList.contains("on")).toBe(false);
    expect(q(e.target, "ll-dcd")!.title).toBe("Kanal frei (DCD)");
    applyEvent({ type: "PortAudio", id: 4, level_dbfs: -12, dcd: true });
    await warten();
    expect(q(e.target, "ll-dcd")!.classList.contains("on")).toBe(true);
    unmount(e.app);
    link();
    e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    const zeile = q(e.target, "link-line")!;
    expect(zeile.lastElementChild).toBe(q(e.target, "ll-dcd"));
    // Port nicht mehr „Up“: keine Anzeige.
    applyEvent({ type: "Port", id: 4, status: "Off" });
    await warten();
    expect(q(e.target, "ll-dcd")).toBeNull();
    unmount(e.app);
  });

  it("gemessene TXDelay der direkt gehörten Station (Gegenstelle oder erster Digipeater)", async () => {
    peerTxDelay.set({});
    oeffne();
    const e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "peer-txdelay")).toBeNull();
    // Andere Station oder anderer Port: nicht anzeigen.
    applyEvent({ type: "PeerTxDelay", port: 4, call: "OE2XYZ", ms: 120 });
    applyEvent({ type: "PeerTxDelay", port: 5, call: "OE2ABC", ms: 150 });
    await warten();
    expect(q(e.target, "peer-txdelay")).toBeNull();
    applyEvent({ type: "PeerTxDelay", port: 4, call: "OE2ABC-0", ms: 280 });
    await warten();
    expect(q(e.target, "peer-txdelay")!.textContent).toBe("280 ms");
    expect(q(e.target, "peer-txdelay")!.title).toContain("OE2ABC");
    unmount(e.app);

    // Über einen Digipeater: gehört wird der Digipeater.
    applyEvent({ type: "SessionOpened", id: 2, local: "OE2WAO-1", remote: "OE2DEF", port: 4, via: ["OE2XGR", "OE5XBL"], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    const d = einhaengen(InfoPanel, { session: get(sessions).find((s) => s.id === 2)! });
    applyEvent({ type: "PeerTxDelay", port: 4, call: "OE2DEF", ms: 500 });
    await warten();
    expect(q(d.target, "peer-txdelay")).toBeNull();
    applyEvent({ type: "PeerTxDelay", port: 4, call: "OE2XGR", ms: 200 });
    await warten();
    expect(q(d.target, "peer-txdelay")!.textContent).toBe("200 ms");
    unmount(d.app);
  });

  it("Signalqualität der direkt gehörten Station und Prüfsummenfehler des Ports", async () => {
    peerSignal.set({});
    portBadFrames.set({});
    portFx25.set({});
    portAudio.set({});
    oeffne();
    const e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    applyEvent({ type: "PeerSignal", port: 4, call: "OE2XYZ", quality: 40, level_dbfs: -30 });
    await warten();
    expect(q(e.target, "peer-signal")).toBeNull();
    expect(q(e.target, "bad-frames")).toBeNull();
    applyEvent({ type: "PeerSignal", port: 4, call: "OE2ABC-0", quality: 90, level_dbfs: -11.6 });
    applyEvent({ type: "PeerSignal", port: 4, call: "OE2ABC", quality: 70, level_dbfs: -12.4 });
    applyEvent({ type: "PortAudio", id: 4, level_dbfs: -20, dcd: false });
    await warten();
    expect(q(e.target, "peer-signal")!.textContent).toBe("70 % · -12 dB");
    expect(q(e.target, "peer-signal")!.title).toContain("88 %");
    expect(q(e.target, "bad-frames")!.textContent).toBe("0");
    applyEvent({ type: "PortBadFrames", id: 4, count: 2 });
    applyEvent({ type: "PortBadFrames", id: 4, count: 1 });
    applyEvent({ type: "PortBadFrames", id: 5, count: 9 });
    await warten();
    expect(q(e.target, "bad-frames")!.textContent).toBe("3");
    expect(q(e.target, "fx25")).toBeNull();
    applyEvent({ type: "PortFx25", id: 4, frames: 3, rescued: 1 });
    applyEvent({ type: "PortFx25", id: 4, frames: 2, rescued: 0 });
    applyEvent({ type: "PortFx25", id: 5, frames: 9, rescued: 9 });
    await warten();
    expect(q(e.target, "fx25")!.textContent).toBe("1 von 5 gerettet");
    unmount(e.app);
  });

  it("Titelleiste des Terminals und Kurzzeile haben dieselbe feste Höhe", () => {
    const css = readFileSync(resolve(process.cwd(), "src/lib/theme.css"), "utf8");
    const regel = (sel: string) => css.split(/\r?\n/).find((z) => z.startsWith(sel + "{")) ?? "";
    expect(regel(".linkbar")).toContain("height:var(--bar-h)");
    expect(regel(".linkline")).toContain("height:var(--bar-h)");
    expect(regel(".linkbar")).toContain("box-sizing:border-box");
    expect(regel(".linkline")).toContain("box-sizing:border-box");
    expect(regel(".linkbar")).toContain("flex-wrap:nowrap");
    expect(regel(".linkline")).toContain("flex-wrap:nowrap");
  });

  it("Signatur als Symbol in der Kurzzeile: je Stufe, ohne Signatur eigenes Symbol", async () => {
    oeffne();
    link();
    hm(info({ security: sec("unconfirmed") }));
    const e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    const s = q(e.target, "ll-sig")!;
    expect(s.dataset.trust).toBe("unconfirmed");
    expect(s.title).toBe("Signatur von OE2ABC: Schlüssel noch nicht bestätigt – klicken zum Prüfen");
    s.click();
    await warten();
    expect(get(keyCheck)).toBe(1);
    hm(info({ security: sec("confirmed") }));
    await warten();
    expect(q(e.target, "ll-sig")!.dataset.trust).toBe("confirmed");
    expect(q(e.target, "ll-nosig")).toBeNull();
    hm(info({ protocol: 2, security: null, no_signature: true }));
    await warten();
    expect(q(e.target, "ll-sig")).toBeNull();
    expect(q(e.target, "ll-nosig")!.title).toBe("Gegenstelle ohne Signatur");
    hm(info({ protocol: 2, security: null }));
    await warten();
    expect(q(e.target, "ll-nosig")).toBeNull();
    unmount(e.app);
  });
});

describe("Schlüssel prüfen aus Terminal und Info-Spalte", () => {
  it("Info-Spalte: unbestätigt → Knopf öffnet die Prüfung; bestätigt ohne Knopf", async () => {
    oeffne();
    hm(info({ security: sec("unconfirmed") }));
    let e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    q(e.target, "sec-check")!.click();
    expect(get(keyCheck)).toBe(1);
    unmount(e.app);

    hm(info({ security: sec("confirmed") }));
    e = einhaengen(InfoPanel, { session: get(sessions)[0] });
    await warten();
    expect(q(e.target, "sec-check")).toBeNull();
    unmount(e.app);
  });

  it("Terminal: Schild je Stufe; Klick öffnet Prüfung, Stimmt überein bestätigt genau den Schlüssel", async () => {
    oeffne();
    hm(info({ security: sec("unconfirmed") }));
    const { target, app } = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    const knopf = q(target, "term-sig")!;
    expect(knopf.dataset.trust).toBe("unconfirmed");
    expect(knopf.title).toBe("Signatur von OE2ABC: Schlüssel noch nicht bestätigt – klicken zum Prüfen");
    knopf.click();
    await warten();
    const d = q(document.body, "kc-dialog")!;
    expect(d).not.toBeNull();
    expect(q(d, "kc-code-1")!.textContent).toBe("1111 2222 3333 4444");
    expect(q(d, "kc-code-2")!.textContent).toBe("5555 6666 7777 8888");
    q(d, "kc-confirm")!.click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenCalledWith("OE2ABC", "ab".repeat(32), "confirm");
    expect(get(keyCheck)).toBeNull();
    expect(q(document.body, "kc-dialog")).toBeNull();

    unmount(app);
    // Die Engine meldet die neue Stufe: grünes Schild (die Sitzung kommt in der App frisch aus dem Store).
    hm(info({ security: sec("confirmed") }));
    const e2 = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    expect(q(e2.target, "term-sig")!.dataset.trust).toBe("confirmed");
    unmount(e2.app);
  });

  it("strittig: Schild öffnet den Warnungsdialog, nicht die einfache Prüfung", async () => {
    oeffne();
    hm(info({ security: sec("disputed") }));
    keyPending.set([]);
    openKeyCheck(1);
    expect(get(keyPending)).toEqual([1]);
    expect(get(keyCheck)).toBeNull();
  });

  it("während der Authentisierung kein Schild", async () => {
    oeffne();
    hm(info({ authenticating: true }));
    const { target, app } = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    expect(q(target, "term-sig")).toBeNull();
    unmount(app);
  });

  it("Dialog bei bestätigtem Schlüssel: Hinweis, kein Bestätigen; Fehler bleibt sichtbar", async () => {
    oeffne();
    hm(info({ security: sec("confirmed") }));
    let e = einhaengen(KeyCheckDialog, { session: get(sessions)[0], onclose: vi.fn() });
    await warten();
    expect(q(e.target, "kc-done")).not.toBeNull();
    expect(q(e.target, "kc-confirm")).toBeNull();
    unmount(e.app);

    hm(info({ security: sec("unconfirmed") }));
    vi.mocked(setPeerKeyStatus).mockRejectedValue("Tresor gesperrt");
    const onclose = vi.fn();
    e = einhaengen(KeyCheckDialog, { session: get(sessions)[0], onclose });
    await warten();
    q(e.target, "kc-confirm")!.click();
    await warten();
    expect(onclose).not.toHaveBeenCalled();
    expect(e.target.querySelector("[role=alert]")!.textContent).toContain("Tresor gesperrt");
    unmount(e.app);
  });

  it("ohne vollständigen Prüfcode kein Bestätigen", async () => {
    oeffne();
    hm(info({ security: sec("unconfirmed", { check_code: "" }) }));
    const e = einhaengen(KeyCheckDialog, { session: get(sessions)[0], onclose: vi.fn() });
    await warten();
    expect(q(e.target, "kc-code-missing")).not.toBeNull();
    expect((q(e.target, "kc-confirm") as HTMLButtonElement).disabled).toBe(true);
    unmount(e.app);
  });
});

describe("Terminal: Zustellsymbol", () => {
  it("Uhr bis zur Bestätigung, bei Wiederholung gelb, danach Haken", async () => {
    oeffne();
    applyEvent({ type: "Greeting", id: 1, text: "Hallo\n", send: 7 });
    const { target, app } = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    let ack = q(target, "ack")!;
    expect(ack.classList.contains("pend")).toBe(true);
    expect(ack.classList.contains("retry")).toBe(false);
    expect(ack.title).toBe("Gesendet, noch nicht bestätigt");
    expect(ack.querySelector("svg")).not.toBeNull();

    link({ tries: 2 });
    unmount(app);
    const e = einhaengen(TerminalPane, { session: get(sessions)[0] });
    await warten();
    ack = q(e.target, "ack")!;
    expect(ack.classList.contains("retry")).toBe(true);
    expect(ack.title).toBe("Noch nicht bestätigt – Wiederholung 2 läuft");

    applyEvent({ type: "Delivered", id: 1, send: 7 });
    await warten();
    ack = q(e.target, "ack")!;
    expect(ack.classList.contains("ok")).toBe(true);
    expect(ack.title).toBe("Empfang bestätigt");
    unmount(e.app);
  });
});

describe("Hilfezeile unter der Eingabe", () => {
  it("trägt die Klasse, die bei kleinem Fenster ausblendet", async () => {
    oeffne();
    const { target, app } = einhaengen(Composer, { session: get(sessions)[0] });
    await warten();
    expect(q(target, "composer-hint")!.classList.contains("composer-hint")).toBe(true);
    // jsdom wertet keine Media-Queries aus: die Regel selbst prüfen.
    const themeCss = readFileSync(resolve(process.cwd(), "src/lib/theme.css"), "utf8");
    expect(themeCss).toContain("@media (max-height: 720px), (max-width: 900px){ .composer-hint{display:none} }");
    unmount(app);
  });
});
