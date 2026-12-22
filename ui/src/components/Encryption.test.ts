import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  stationInfo: vi.fn(() => Promise.reject("x")),
  peerKeys: vi.fn(() => Promise.resolve([])),
  send: vi.fn(() => Promise.resolve(1)),
  groupKeys: vi.fn(() => Promise.resolve([])),
  encryptionRequest: vi.fn(() => Promise.resolve()),
  encryptionAnswer: vi.fn(() => Promise.resolve()),
  encryptionOff: vi.fn(() => Promise.resolve()),
  confirmPlaintext: vi.fn(() => Promise.resolve()),
}));

import TabBar from "./TabBar.svelte";
import TerminalPane from "./TerminalPane.svelte";
import {
  confirmPlaintext,
  encryptionAnswer,
  encryptionOff,
  encryptionRequest,
  groupKeys,
  send,
  type EncryptionInfo,
  type HamtermInfo,
  type SecurityInfo,
  type TrustLevel,
} from "../lib/api";
import { COMPOSER_ID } from "../lib/focus";
import { setLang } from "../lib/i18n";
import { applyEvent, resetTerminal, sessions, settings, transcripts } from "../lib/stores";

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}

const STATION: EncryptionInfo = { method: "station" };
const GRUPPE: EncryptionInfo = { method: "group", group: "Notfunk", group_id: "0a0b0c0d" };
const stats = { blocks_tx: 0, blocks_rx: 0, payload_tx: 0, payload_rx: 0, wire_tx: 0, wire_rx: 0, chat_raw_tx: 0, chat_sent_tx: 0, chat_raw_rx: 0, chat_sent_rx: 0 };
const sec = (trust: TrustLevel = "unconfirmed", extra: Partial<SecurityInfo> = {}): SecurityInfo => ({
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

function einstellungen(notfall: boolean) {
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [{ id: 4, name: "AXUDP" }],
    ui: { theme: "system", lang: "de" },
    advanced: { hamterm_mode: true, emergency: { enabled: notfall, legal_ack_at: notfall ? 1 : null, auto_accept_encryption: false } },
  } as never);
}

function oeffne() {
  applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2ABC", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
  applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
}

function sitzung() {
  return get(sessions).find((s) => s.id === 1)!;
}

function einhaengen(comp: unknown, props: Record<string, unknown>) {
  const target = document.createElement("div");
  document.body.appendChild(target);
  return { target, app: mount(comp as never, { target, props: props as never }) };
}

const q = (t: ParentNode, id: string) => t.querySelector(`[data-testid="${id}"]`) as HTMLElement | null;

beforeEach(() => {
  setLang("de");
  resetTerminal();
  document.body.innerHTML = "";
  einstellungen(true);
  vi.mocked(groupKeys).mockReset().mockResolvedValue([]);
  vi.mocked(encryptionRequest).mockClear();
  vi.mocked(encryptionAnswer).mockClear();
  vi.mocked(encryptionOff).mockClear();
  vi.mocked(confirmPlaintext).mockClear();
  vi.mocked(send).mockClear();
});

describe("Schlüssel-Symbol", () => {
  it("nur mit Notfallfunktionen und Modus v3 nach dem Handshake", async () => {
    oeffne();
    einstellungen(false);
    hm(info({ security: sec() }));
    let { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    expect(q(target, "enc-key"), "Notfallfunktionen aus").toBeNull();
    unmount(app);
    einstellungen(true);
    hm(info({ protocol: 2 }));
    ({ target, app } = einhaengen(TerminalPane, { session: sitzung() }));
    await warten();
    expect(q(target, "enc-key"), "Version 2").toBeNull();
    unmount(app);
    hm(info({ authenticating: true }));
    ({ target, app } = einhaengen(TerminalPane, { session: sitzung() }));
    await warten();
    expect(q(target, "enc-key"), "Handshake läuft").toBeNull();
    unmount(app);
    hm(info({ security: sec() }));
    ({ target, app } = einhaengen(TerminalPane, { session: sitzung() }));
    await warten();
    const k = q(target, "enc-key") as HTMLButtonElement;
    expect(k).not.toBeNull();
    expect(k.disabled).toBe(false);
    unmount(app);
  });

  it("deaktiviert mit Grund bei strittigem Schlüssel", async () => {
    oeffne();
    hm(info({ security: sec("disputed") }));
    const { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    const k = q(target, "enc-key") as HTMLButtonElement;
    expect(k.disabled).toBe(true);
    expect(k.title).toContain("strittig");
    unmount(app);
  });

  it("Auswahl: Stationsschlüssel oder eigener lesbarer Gruppenschlüssel", async () => {
    vi.mocked(groupKeys).mockResolvedValue([
      { id: "0a0b0c0d", name: "Notfunk", created_ms: 1, readable: true, file_name: "Notfunk.hamterm-group" },
      { id: "01010101", name: "Fremd", created_ms: 2, readable: false, file_name: "Fremd.hamterm-group" },
    ]);
    oeffne();
    hm(info({ security: sec() }));
    const { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    q(target, "enc-key")!.click();
    await warten();
    const menu = q(target, "enc-menu")!;
    expect(menu.textContent).toContain("Stationsschlüssel");
    expect(menu.textContent).toContain("Notfunk");
    expect(menu.textContent, "nicht lesbare Gruppe fehlt").not.toContain("Fremd");
    (menu.querySelector('[data-group="0a0b0c0d"]') as HTMLElement).click();
    await warten();
    expect(encryptionRequest).toHaveBeenCalledWith(1, "0a0b0c0d");
    q(target, "enc-key")!.click();
    await warten();
    (q(target, "enc-menu")!.querySelector('[data-group=""]') as HTMLElement).click();
    await warten();
    expect(encryptionRequest).toHaveBeenLastCalledWith(1, null);
    unmount(app);
  });

  it("bei laufender Verschlüsselung: Klick schaltet aus", async () => {
    oeffne();
    hm(info({ security: sec("confirmed", { encryption: STATION }) }));
    const { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    const k = q(target, "enc-key")!;
    expect(k.getAttribute("aria-pressed")).toBe("true");
    k.click();
    await warten();
    expect(encryptionOff).toHaveBeenCalledWith(1);
    unmount(app);
  });
});

describe("Rückfrage der Gegenstelle", () => {
  it("Annehmen und Ablehnen", async () => {
    oeffne();
    hm(info({ security: sec("unconfirmed", { enc_request: STATION }) }));
    const { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    const dlg = q(target, "enc-dialog")!;
    expect(dlg.textContent).toContain("OE2ABC möchte Inhaltsschutz");
    expect(dlg.textContent).toContain("Stationsschlüssel");
    q(dlg, "enc-accept")!.click();
    await warten();
    expect(encryptionAnswer).toHaveBeenCalledWith(1, true);
    q(dlg, "enc-reject")!.click();
    await warten();
    expect(encryptionAnswer).toHaveBeenLastCalledWith(1, false);
    unmount(app);
    // Entschieden (Engine meldet keine Anfrage mehr): kein Dialog.
    hm(info({ security: sec() }));
    const neu = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    expect(q(neu.target, "enc-dialog")).toBeNull();
    unmount(neu.app);
  });

  it("nennt den Gruppennamen", async () => {
    oeffne();
    hm(info({ security: sec("unconfirmed", { enc_request: GRUPPE }) }));
    const { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    expect(q(target, "enc-dialog")!.textContent).toContain("Gruppe Notfunk");
    unmount(app);
  });
});

describe("Farbe am Tab und Eingabefeld", () => {
  it("verschlüsselt: Abzeichen am Tab, Eingabe in der Verschlüsselungsfarbe", async () => {
    oeffne();
    hm(info({ security: sec("unconfirmed", { encryption: GRUPPE }) }));
    const tab = einhaengen(TabBar, {});
    const pane = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    const b = q(tab.target, "tab-enc")!;
    expect(b).not.toBeNull();
    expect(b.title).toContain("Gruppe Notfunk");
    expect(pane.target.querySelector(".inrow")!.classList.contains("enc")).toBe(true);
    expect(q(pane.target, "composer-enc")!.textContent).toContain("Gruppe Notfunk");
    unmount(tab.app);
    unmount(pane.app);
    // Klartext: nichts davon.
    hm(info({ security: sec() }));
    const tab2 = einhaengen(TabBar, {});
    const pane2 = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    expect(q(tab2.target, "tab-enc")).toBeNull();
    expect(pane2.target.querySelector(".inrow")!.classList.contains("enc")).toBe(false);
    unmount(tab2.app);
    unmount(pane2.app);
  });
});

describe("hamterm-Modus an Tab und Eingabezeile", () => {
  it("aktiv: Rufzeichen an Tab und Eingabezeile als Pille; beendet: nichts davon", async () => {
    oeffne();
    const tab0 = einhaengen(TabBar, {});
    const pane0 = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    expect(q(tab0.target, "tab-hm")).toBeNull();
    expect(tab0.target.querySelector(".tab")!.classList.contains("hmode")).toBe(false);
    expect(q(pane0.target, "composer-hm")).toBeNull();
    unmount(tab0.app);
    unmount(pane0.app);
    hm(info({ security: sec() }));
    const tab = einhaengen(TabBar, {});
    const pane = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    expect(q(tab.target, "tab-hm")!.title).toBe("hamterm-Modus aktiv");
    expect(q(tab.target, "tab-hm")!.textContent).toBe("OE2ABC");
    expect(tab.target.querySelector(".tab")!.classList.contains("hmode")).toBe(true);
    const zeile = pane.target.querySelector(".inrow")!;
    expect(zeile.classList.contains("hmode")).toBe(true);
    expect(zeile.classList.contains("enc")).toBe(false);
    expect(q(pane.target, "composer-hm")!.textContent).toBe("OE2ABC");
    unmount(tab.app);
    unmount(pane.app);
    // Geschützt: beide Klassen, die Farbe kommt dann aus --enc.
    hm(info({ security: sec("unconfirmed", { encryption: GRUPPE }) }));
    const pane2 = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    const zeile2 = pane2.target.querySelector(".inrow")!;
    expect(zeile2.classList.contains("hmode") && zeile2.classList.contains("enc")).toBe(true);
    unmount(pane2.app);
    hm(info({ state: "off" }));
    const tab3 = einhaengen(TabBar, {});
    await warten();
    expect(q(tab3.target, "tab-hm")).toBeNull();
    unmount(tab3.app);
  });
});

describe("Sperre nach Ende durch die Gegenstelle", () => {
  it("Eingabe gesperrt bis „Klartext senden“", async () => {
    oeffne();
    hm(info({ security: sec(), plaintext_locked: true }));
    const { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    const lock = q(target, "plain-lock")!;
    expect(lock.textContent).toContain("Inhaltsschutz beendet – Klartext senden?");
    const feld = document.getElementById(COMPOSER_ID) as HTMLTextAreaElement;
    expect(feld.readOnly).toBe(true);
    feld.value = "geheim";
    feld.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await warten();
    expect(send).not.toHaveBeenCalled();
    q(lock, "plain-confirm")!.click();
    await warten();
    expect(confirmPlaintext).toHaveBeenCalledWith(1);
    unmount(app);
    // Engine meldet die Sperre aufgehoben: Eingabe wieder frei.
    hm(info({ security: sec() }));
    const neu = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    expect(q(neu.target, "plain-lock")).toBeNull();
    expect((document.getElementById(COMPOSER_ID) as HTMLTextAreaElement).readOnly).toBe(false);
    unmount(neu.app);
  });
});

describe("Kennzeichnung je Block und Systemzeilen", () => {
  it("verschlüsselt, unverschlüsselt empfangen, getrennte Blöcke", async () => {
    oeffne();
    applyEvent({ type: "SessionData", id: 1, text: "eins\n", encryption: STATION });
    applyEvent({ type: "SessionData", id: 1, text: "zwei\n", encryption: GRUPPE });
    applyEvent({ type: "SessionData", id: 1, text: "drei\n", unencrypted: true });
    applyEvent({ type: "SessionData", id: 1, text: "vier\n" });
    const out = get(transcripts)[1].filter((e) => e.k === "out");
    expect(out.length, "nie gemischt").toBe(4);
    const { target, app } = einhaengen(TerminalPane, { session: sitzung() });
    await warten();
    const marks = [...target.querySelectorAll('[data-testid="enc-mark"]')].map((e) => e.textContent);
    expect(marks).toEqual(["geschützt (Stationsschlüssel)", "geschützt (Gruppe Notfunk)"]);
    expect(q(target, "unenc-mark")!.textContent).toBe("ungeschützt empfangen");
    unmount(app);
  });

  it("Systemzeilen ein/aus/abgelehnt", () => {
    oeffne();
    const n = (note: unknown) => applyEvent({ type: "HamtermNote", id: 1, note } as never);
    n({ kind: "EncOn", by: "OE2ABC", encryption: STATION });
    n({ kind: "EncOff", by: "OE2ABC" });
    n({ kind: "EncRefused", reason: 2 });
    n({ kind: "EncRefused", reason: 5 });
    n({ kind: "EncEnded" });
    n({ kind: "SecDiscarded" });
    n({ kind: "UnencryptedFile" });
    n({ kind: "FileTxPaused" });
    const keys = get(transcripts)[1].filter((e) => e.k === "sys").map((e) => (e.k === "sys" ? e.key : ""));
    expect(keys).toEqual(expect.arrayContaining(["sys_enc_on_station", "sys_enc_off", "sys_enc_refused", "sys_enc_ended", "sys_enc_discarded", "sys_enc_unencrypted_file", "sys_enc_file_paused"]));
  });
});
