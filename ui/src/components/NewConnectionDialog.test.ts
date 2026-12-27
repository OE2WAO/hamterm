import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({
  previewSsid: vi.fn(),
  connect: vi.fn(() => Promise.resolve(3)),
  listStations: vi.fn(() => Promise.resolve([])),
  queryLog: vi.fn(() => Promise.resolve([])),
}));

import NewConnectionDialog from "./NewConnectionDialog.svelte";
import { connect, listStations, previewSsid, queryLog } from "../lib/api";
import { setLang } from "../lib/i18n";
import { activeSession, applyEvent, dialog, resetTerminal, sessions, settings, transcripts } from "../lib/stores";

function einstellungen() {
  settings.set({
    station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [1], ports: [1, 2, 4] }] }],
    ports: [{ id: 4, name: "AXUDP HAMNET", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 } }],
    ui: { theme: "system", lang: "de" },
  } as never);
}

async function warten() {
  for (let i = 0; i < 5; i++) {
    await Promise.resolve();
    await tick();
  }
}

function tippen(el: HTMLInputElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

function abschicken(target: HTMLElement) {
  (target.querySelector("form") as HTMLFormElement).dispatchEvent(
    new Event("submit", { bubbles: true, cancelable: true }),
  );
}

describe("NewConnectionDialog", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    einstellungen();
    document.body.innerHTML = "";
    vi.mocked(previewSsid).mockReset();
    vi.mocked(connect).mockReset();
    vi.mocked(connect).mockResolvedValue(3);
    vi.mocked(listStations).mockReset();
    vi.mocked(listStations).mockResolvedValue([]);
    vi.mocked(queryLog).mockReset();
    vi.mocked(queryLog).mockResolvedValue([]);
  });

  it("schlägt den Port der letzten zustande gekommenen Verbindung vor; eigene Wahl bleibt", async () => {
    settings.update((s) => ({
      ...s!,
      ports: [
        { id: 1, name: "SIM", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 } },
        { id: 2, name: "OE2XZR", kind: { type: "axudp", remote_host: "44.1.2.3", remote_port: 10094, local_port: 10094 } },
      ],
    }) as never);
    vi.mocked(queryLog).mockResolvedValue([
      { remote: "OE2XZR", started_ms: 1, connected_ms: 1, incoming: false, port_id: 2 },
      { remote: "OE2XZR", started_ms: 2, connected_ms: null, incoming: false, port_id: 1 },
    ] as never);
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    const port = target.querySelector("#nc-port") as HTMLSelectElement;
    expect(port.value).toBe("1");
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe2xzr");
    await warten();
    expect(port.value).toBe("2");
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenLastCalledWith(2, 1, "OE2XZR", "");
    unmount(app);
  });

  it("eigene Portwahl geht dem Vorschlag vor", async () => {
    settings.update((s) => ({
      ...s!,
      ports: [
        { id: 1, name: "SIM", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 } },
        { id: 2, name: "OE2XZR", kind: { type: "axudp", remote_host: "44.1.2.3", remote_port: 10094, local_port: 10094 } },
      ],
    }) as never);
    vi.mocked(queryLog).mockResolvedValue([{ remote: "OE2XZR", started_ms: 1, connected_ms: 1, incoming: false, port_id: 2 }] as never);
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    const port = target.querySelector("#nc-port") as HTMLSelectElement;
    port.value = "1";
    port.dispatchEvent(new Event("change", { bubbles: true }));
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "OE2XZR");
    await warten();
    expect(port.value).toBe("1");
    unmount(app);
  });

  it("zeigt den Hinweis auf die automatische SSID", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-2", auto: true });
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await tick();
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe1xbb-8");
    await warten();
    expect(previewSsid).toHaveBeenLastCalledWith("OE1XBB-8", 1);
    const hint = target.querySelector(".ssid-hint")!;
    expect(hint.textContent).toContain("OE2WAO-2");
    expect(hint.classList.contains("auto")).toBe(true);
    unmount(app);
  });

  it("ohne Konflikt steht die feste SSID im Hinweis", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    dialog.set({ open: true, remote: "OE1XBB-8" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    const hint = target.querySelector(".ssid-hint")!;
    expect(hint.textContent).toContain("OE2WAO-1");
    expect(hint.classList.contains("auto")).toBe(false);
    unmount(app);
  });

  it("verbindet mit Port, Gegenstelle und Pfad und schließt", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    dialog.set({ open: true, remote: "oe1xbb-8" });
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE9ZZZ", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await tick();
    tippen(target.querySelector("#nc-via") as HTMLInputElement, "oe3xlr, oe1xkw");
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(4, 1, "OE1XBB-8", "oe3xlr, oe1xkw");
    expect(get(dialog).open).toBe(false);
    // connect war schneller als SessionOpened: der Tab wird beim Eintreffen aktiv.
    expect(get(activeSession)).toBe(1);
    applyEvent({ type: "SessionOpened", id: 3, local: "OE2WAO-1", remote: "OE1XBB-8", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "" });
    expect(get(activeSession)).toBe(3);
    unmount(app);
  });

  it("aus getrenntem Tab: Pfad vorbelegt, neue Verbindung übernimmt den Tab samt Verlauf", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE1XBB-8", port: 4, via: ["OE3XLR"], incoming: false, ssid_auto: false, port_name: "" });
    transcripts.update((m) => ({ ...m, 1: [{ k: "sys", text: "alter Verlauf", t: 1 } as never] }));
    dialog.set({ open: true, remote: "OE1XBB-8", port: 4, path: "V OE3XLR", replace: 1 });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    expect((target.querySelector("#nc-via") as HTMLInputElement).value).toBe("V OE3XLR");
    tippen(target.querySelector("#nc-via") as HTMLInputElement, "");
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(4, 1, "OE1XBB-8", "");
    applyEvent({ type: "SessionOpened", id: 3, local: "OE2WAO-1", remote: "OE1XBB-8", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "" });
    await warten();
    expect(get(sessions).map((s) => s.id)).toEqual([3]);
    expect(get(activeSession)).toBe(3);
    expect(JSON.stringify(get(transcripts)[3])).toContain("alter Verlauf");
    unmount(app);
  });

  it("Gegenstelle mit gespeichertem Pfad: Pfad wird eingetragen und ist änderbar", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    const st = { call: "OE2XZR-8", kind: "Mailbox", name: "Box", path: "V DB0ABC, OE2XGR" };
    vi.mocked(listStations).mockImplementation((q: string) => Promise.resolve((q === "OE2XZR-8" ? [st] : []) as never));
    dialog.set({ open: true, remote: "oe2xzr-8" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    const feld = target.querySelector("#nc-via") as HTMLInputElement;
    expect(feld.value).toBe("V DB0ABC, OE2XGR");
    // Andere Gegenstelle ohne Pfad: Feld leer.
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "OE5DXL");
    await warten();
    expect(feld.value).toBe("");
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "OE2XZR-8");
    await warten();
    expect(feld.value).toBe("V DB0ABC, OE2XGR");
    // Von Hand geändert: gilt nur für diese Verbindung, wird nicht mehr überschrieben.
    tippen(feld, "OE2XGR");
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "OE2XZR-8 ");
    await warten();
    expect(feld.value).toBe("OE2XGR");
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(4, 1, "OE2XZR-8", "OE2XGR");
    unmount(app);
  });

  it("SSID-Vorschau gegen den ersten Knoten des Pfads", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-2", auto: true });
    dialog.set({ open: true, remote: "OE2XZR-8", path: "V DB0ABC, OE2XGR" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    expect(previewSsid).toHaveBeenLastCalledWith("OE2XGR", 1);
    expect(target.querySelector(".ssid-hint")?.textContent).toContain("Zu OE2XGR besteht bereits");
    tippen(target.querySelector("#nc-via") as HTMLInputElement, "V DB0ABC");
    await warten();
    expect(previewSsid).toHaveBeenLastCalledWith("OE2XZR-8", 1);
    unmount(app);
  });

  it("Vorgabe des Pfads (Neu verbinden) hat Vorrang vor dem Kontakt", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    const st = { call: "OE2XZR-8", kind: "Mailbox", name: "Box", path: "V DB0ABC, OE2XGR" };
    vi.mocked(listStations).mockResolvedValue([st] as never);
    dialog.set({ open: true, remote: "OE2XZR-8", path: "OE2XGR, OE2XZR" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    expect((target.querySelector("#nc-via") as HTMLInputElement).value).toBe("OE2XGR, OE2XZR");
    unmount(app);
  });

  it("Fehler im Pfad kommt übersetzt aus dem Rust-Teil", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(connect).mockRejectedValueOnce("Rufzeichen nach V fehlt");
    setLang("en");
    dialog.set({ open: true, remote: "OE1XBB-8", path: "OE2XGR, V" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    abschicken(target);
    await warten();
    expect(target.querySelector("[role=alert]")?.textContent).toContain("Callsign after V missing");
    expect(get(dialog).open).toBe(true);
    unmount(app);
    setLang("de");
  });

  it("zeigt den Fehler und bleibt offen, wenn connect scheitert", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(connect).mockRejectedValueOnce("Port nicht bereit");
    dialog.set({ open: true, remote: "OE1XBB-8" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await tick();
    abschicken(target);
    await warten();
    expect(get(dialog).open).toBe(true);
    expect(target.textContent).toContain("Port nicht bereit");
    unmount(app);
  });

  const sta = (call: string, name: string, port: number | null) => ({
    call, kind: "User" as const, name, qth: "", locator: "", email: "", website: "", notes: "", preferred_port: port, path: "", login_user: "", login_method: "none" as const, login_auto: true,
  });

  it("zeigt Vorschläge aus dem Verzeichnis und übernimmt Rufzeichen und Port", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(listStations).mockResolvedValue([sta("OE2XZR", "Zell am See", 4), sta("OE2ABC", "Anna", null)]);
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await tick();
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe2");
    await warten();
    expect(listStations).toHaveBeenLastCalledWith("OE2", null);
    const knoepfe = [...target.querySelectorAll<HTMLElement>(".suggest .opt")];
    expect(knoepfe.map((b) => b.textContent?.trim())).toEqual(["OE2XZRZell am See", "OE2ABCAnna"]);
    knoepfe[0].click();
    await warten();
    expect((target.querySelector("#nc-call") as HTMLInputElement).value).toBe("OE2XZR");
    expect((target.querySelector("#nc-port") as HTMLSelectElement).value).toBe("4");
    // Die Auswahl löst keine neue Suche aus, die Vorschläge kehren nicht zurück.
    expect(listStations).toHaveBeenCalledTimes(1);
    expect(target.querySelector(".suggest")).toBeNull();
    unmount(app);
  });

  it("Schnellauswahl und zuletzt angerufen: Pfad und bevorzugter Port des Kontakts stehen im Dialog", async () => {
    settings.update((s) => ({
      ...s!,
      ports: [1, 2, 4].map((id) => ({ id, name: `P${id}`, kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 } })),
    }) as never);
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(queryLog).mockResolvedValue([eintrag("OE1XBB-8", 3)]);
    const box = { ...sta("OE2XZR-8", "Box", 2), path: "OE2XGR" };
    const zweite = { ...sta("OE1XBB-8", "Wien", 4), path: "V DB0ABC" };
    vi.mocked(listStations).mockImplementation((q: string) => Promise.resolve([box, zweite].filter((x) => x.call === q) as never));
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2XZR-8", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "P1" });
    // Vorbelegt wie aus „Port oder Pfad ändern“: Pfad und Port gehören zur vorigen Gegenstelle.
    dialog.set({ open: true, remote: "DB0XYZ", port: 1, path: "V DB0Q" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    const pfad = () => (target.querySelector("#nc-via") as HTMLInputElement).value;
    const port = () => (target.querySelector("#nc-port") as HTMLSelectElement).value;
    const feld = target.querySelector("#nc-call") as HTMLInputElement;
    const schnell = target.querySelector(".quickpick button") as HTMLButtonElement;
    expect([pfad(), port()]).toEqual(["V DB0Q", "1"]);
    schnell.click();
    await warten();
    expect([feld.value, pfad(), port()]).toEqual(["OE2XZR-8", "OE2XGR", "2"]);
    // Zuletzt angerufen (Liste ohne Eingabe).
    tippen(feld, "");
    await warten();
    (target.querySelector(".suggest .opt") as HTMLElement).click();
    await warten();
    expect([feld.value, pfad(), port()]).toEqual(["OE1XBB-8", "V DB0ABC", "4"]);
    // Dieselbe Station noch einmal, auch zweimal hintereinander.
    schnell.click();
    await warten();
    schnell.click();
    await warten();
    expect([pfad(), port()]).toEqual(["OE2XGR", "2"]);
    expect(target.querySelector(".suggest")).toBeNull();
    // Vor dem Verbinden änderbar.
    tippen(target.querySelector("#nc-via") as HTMLInputElement, "OE5XBL");
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(2, 1, "OE2XZR-8", "OE5XBL");
    unmount(app);
  });

  it("bleibt ohne Datenbank nutzbar", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(listStations).mockRejectedValue("Datenbank nicht verfügbar: x");
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await tick();
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe2xzr");
    await warten();
    expect(target.querySelector(".suggest")).toBeNull();
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(4, 1, "OE2XZR", "");
    unmount(app);
  });
  const eintrag = (remote: string, started_ms: number, incoming = false) =>
    ({ id: started_ms, started_ms, connected_ms: null, ended_ms: null, local: "OE2WAO-1", remote, via: [], visits: [], incoming, port_id: 4, port_name: "AXUDP", rx_bytes: 0, tx_bytes: 0, end: "Local" }) as never;

  const taste = (el: HTMLElement, key: string) =>
    el.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));

  it("Klick ins leere Feld zeigt die zuletzt angerufenen, Pfeile und Enter übernehmen", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(queryLog).mockResolvedValue([eintrag("OE2XZR-8", 1), eintrag("DB0ABC", 5, true), eintrag("OE1XBB-8", 3)]);
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    expect(queryLog).toHaveBeenCalledWith({ direction: false, limit: 200 });
    const feld = target.querySelector("#nc-call") as HTMLInputElement;
    // Beim Öffnen (Autofokus) noch keine Liste.
    expect(target.querySelector(".suggest")).toBeNull();
    feld.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    await warten();
    const calls = () => [...target.querySelectorAll(".suggest .opt .sc")].map((e) => e.textContent);
    const sel = () => target.querySelector(".suggest .opt.sel .sc")?.textContent;
    expect(calls()).toEqual(["OE1XBB-8", "OE2XZR-8"]);
    // Ohne Pfeiltaste ist nichts markiert.
    expect(sel()).toBeUndefined();
    taste(feld, "ArrowDown");
    await warten();
    expect(sel()).toBe("OE1XBB-8");
    taste(feld, "ArrowDown");
    await warten();
    expect(sel()).toBe("OE2XZR-8");
    taste(feld, "ArrowDown");
    await warten();
    expect(sel()).toBe("OE1XBB-8");
    taste(feld, "ArrowUp");
    await warten();
    expect(sel()).toBe("OE2XZR-8");
    taste(feld, "Enter");
    await warten();
    expect(feld.value).toBe("OE2XZR-8");
    expect(target.querySelector(".suggest")).toBeNull();
    expect(connect).not.toHaveBeenCalled();
    unmount(app);
  });

  it("beim Tippen ist nichts markiert, Esc schließt erst die Liste", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(queryLog).mockResolvedValue([eintrag("OE2XZR-8", 1), eintrag("OE1XBB-8", 3)]);
    vi.mocked(listStations).mockResolvedValue([sta("OE2ABC", "Anna", null)]);
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    const feld = target.querySelector("#nc-call") as HTMLInputElement;
    tippen(feld, "oe2");
    await warten();
    expect([...target.querySelectorAll(".suggest .opt .sc")].map((e) => e.textContent)).toEqual(["OE2XZR-8", "OE2ABC"]);
    expect(target.querySelector(".suggest .opt.sel")).toBeNull();
    taste(feld, "Escape");
    await warten();
    expect(target.querySelector(".suggest")).toBeNull();
    expect(get(dialog).open).toBe(true);
    unmount(app);
  });

  it("Enter ohne Markierung verbindet mit dem eingetippten Rufzeichen ohne SSID", async () => {
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(queryLog).mockResolvedValue([eintrag("OE2XZR-8", 1)]);
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    const feld = target.querySelector("#nc-call") as HTMLInputElement;
    tippen(feld, "oe2xzr");
    await warten();
    expect([...target.querySelectorAll(".suggest .opt .sc")].map((e) => e.textContent)).toEqual(["OE2XZR-8"]);
    const ev = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    feld.dispatchEvent(ev);
    // Enter bleibt beim Formular (Absenden), der Vorschlag wird nicht übernommen.
    expect(ev.defaultPrevented).toBe(false);
    expect(feld.value).toBe("oe2xzr");
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(4, 1, "OE2XZR", "");
    unmount(app);
  });

  it("Platzhalter nennen OE2XZR", async () => {
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await tick();
    expect((target.querySelector("#nc-call") as HTMLInputElement).placeholder).toBe("z. B. OE2XZR-8");
    expect((target.querySelector("#nc-via") as HTMLInputElement).placeholder).toBe("V OE0BBB, OE0XBB");
    expect(target.querySelector("[data-nc-path-hint]")?.textContent).toContain("V vor einem Rufzeichen = Digipeater");
    unmount(app);
  });
});

describe("NewConnectionDialog: Von", () => {
  const axudp = (id: number, name: string) => ({ id, name, kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100 + id, local_port: 47200 + id } });
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    einstellungen();
    document.body.innerHTML = "";
    vi.mocked(previewSsid).mockReset();
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(connect).mockReset();
    vi.mocked(connect).mockResolvedValue(3);
    vi.mocked(listStations).mockResolvedValue([]);
    vi.mocked(queryLog).mockReset();
    vi.mocked(queryLog).mockResolvedValue([]);
  });
  function zweiProfile(): void {
    settings.set({
      station: { auto_ssid: true, send_sid: true, default_profile: 1 },
      calls: [
        {
          call: "OE2WAO",
          name: "",
          profiles: [
            { id: 1, label: "", ssids: [0], ports: [1] },
            { id: 2, label: "", ssids: [7], ports: [2] },
          ],
        },
      ],
      ports: [axudp(1, "P1"), axudp(2, "P2")],
      ui: { theme: "system", lang: "de" },
    } as never);
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-7", auto: false });
  }
  async function oeffnen() {
    dialog.set({ open: true, remote: "" });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    return { target, app };
  }

  it("Von gibt die Ports vor", async () => {
    zweiProfile();
    const { target, app } = await oeffnen();
    const von = target.querySelector("#nc-from") as HTMLSelectElement;
    expect(von.value).toBe("1");
    expect([...(target.querySelector("#nc-port") as HTMLSelectElement).options].map((o) => o.value)).toEqual(["1"]);
    von.value = "2";
    von.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    const port = target.querySelector("#nc-port") as HTMLSelectElement;
    expect([...port.options].map((o) => o.value)).toEqual(["2"]);
    expect(port.value).toBe("2");
    unmount(app);
  });

  it("Vorauswahl Von aus dem Logbuch", async () => {
    zweiProfile();
    vi.mocked(queryLog).mockResolvedValue([
      { remote: "OE5DXL", local: "OE2WAO-7", started_ms: 1, connected_ms: 1, incoming: false, port_id: 2 },
    ] as never);
    const { target, app } = await oeffnen();
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe5dxl");
    await warten();
    expect((target.querySelector("#nc-from") as HTMLSelectElement).value).toBe("2");
    unmount(app);
  });

  it("Vorgabe profile (Port oder Pfad ändern) wählt Von vor, auch vor dem Logbuch", async () => {
    zweiProfile();
    vi.mocked(queryLog).mockResolvedValue([
      { remote: "OE5DXL", local: "OE2WAO", started_ms: 1, connected_ms: 1, incoming: false, port_id: 1 },
    ] as never);
    dialog.set({ open: true, remote: "OE5DXL", port: 2, path: "", replace: 1, profile: 2 });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    expect((target.querySelector("#nc-from") as HTMLSelectElement).value).toBe("2");
    expect((target.querySelector("#nc-port") as HTMLSelectElement).value).toBe("2");
    unmount(app);
  });

  it("Vorgabe profile, die es nicht (mehr) gibt: wie bisher", async () => {
    zweiProfile();
    dialog.set({ open: true, remote: "", profile: 99 });
    const target = document.createElement("div");
    document.body.appendChild(target);
    const app = mount(NewConnectionDialog, { target });
    await warten();
    expect((target.querySelector("#nc-from") as HTMLSelectElement).value).toBe("1");
    unmount(app);
  });

  it("ohne Logbuch: Standard", async () => {
    zweiProfile();
    const { target, app } = await oeffnen();
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe5dxl");
    await warten();
    expect((target.querySelector("#nc-from") as HTMLSelectElement).value).toBe("1");
    unmount(app);
  });

  it("nur eine Unterkonfiguration: kein Auswahlfeld, Text fest", async () => {
    const { target, app } = await oeffnen();
    expect(target.querySelector("#nc-from")).toBeNull();
    expect(target.querySelector("[data-nc-from]")?.textContent).toContain("OE2WAO");
    unmount(app);
  });

  it("connect bekommt das Profil", async () => {
    zweiProfile();
    const { target, app } = await oeffnen();
    const von = target.querySelector("#nc-from") as HTMLSelectElement;
    von.value = "2";
    von.dispatchEvent(new Event("change", { bubbles: true }));
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe5dxl");
    await warten();
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(2, 2, "OE5DXL", "");
    unmount(app);
  });

  it("Profil ohne eingeschalteten Port wird nicht angeboten", async () => {
    zweiProfile();
    settings.update((s) => ({ ...s!, ports: s!.ports.map((p) => (p.id === 2 ? { ...p, enabled: false } : p)) }) as never);
    const { target, app } = await oeffnen();
    expect(target.querySelector("#nc-from")).toBeNull();
    unmount(app);
  });

  it("kein Profil mit eingeschaltetem Port: Hinweis, Verbinden gesperrt", async () => {
    zweiProfile();
    settings.update((s) => ({ ...s!, ports: s!.ports.map((p) => ({ ...p, enabled: false })) }) as never);
    const { target, app } = await oeffnen();
    tippen(target.querySelector("#nc-call") as HTMLInputElement, "oe5dxl");
    await warten();
    expect((target.querySelector("button[type=submit]") as HTMLButtonElement).disabled).toBe(true);
    unmount(app);
  });
});

describe("NewConnectionDialog: externes Modem", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    einstellungen();
    settings.update((s) => ({
      ...s!,
      ports: [
        ...s!.ports,
        { id: 2, name: "KW", kind: { type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515 } },
      ],
    }) as never);
    document.body.innerHTML = "";
    vi.mocked(previewSsid).mockReset();
    vi.mocked(previewSsid).mockResolvedValue({ call: "OE2WAO-1", auto: false });
    vi.mocked(connect).mockReset();
    vi.mocked(connect).mockResolvedValue(3);
    vi.mocked(listStations).mockResolvedValue([]);
    vi.mocked(queryLog).mockResolvedValue([]);
  });

  const oeffne = async (path: string, port?: number) => {
    dialog.set({ open: true, remote: "N1CALL", path, port });
    const target = document.body.appendChild(document.createElement("div"));
    const app = mount(NewConnectionDialog, { target });
    await warten();
    return { target, app };
  };
  const q = <T extends HTMLElement>(t: HTMLElement, s: string) => t.querySelector(s) as T;
  const portWahl = async (t: HTMLElement, v: string) => {
    const el = q<HTMLSelectElement>(t, "#nc-port");
    el.value = v;
    el.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
  };
  const knopf = (t: HTMLElement) => q<HTMLButtonElement>(t, "button[type='submit']");

  it("gespeicherter Knotenpfad bleibt auf dem Modemport und wird übergeben", async () => {
    const { target, app } = await oeffne("OE3XNR");
    expect(q<HTMLInputElement>(target, "#nc-via").placeholder).toBe("V OE0BBB, OE0XBB");
    await portWahl(target, "2");
    const via = q<HTMLInputElement>(target, "#nc-via");
    expect(via.value).toBe("OE3XNR");
    expect(via.placeholder).toBe("nur Knoten (C …), keine Digipeater");
    expect(q(target, "[data-nc-path-hint]").textContent).toBe("nur Knoten (C …), keine Digipeater");
    expect(previewSsid).toHaveBeenLastCalledWith("OE3XNR", 1);
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(2, 1, "N1CALL", "OE3XNR");
    unmount(app);
  });

  it("Digipeater eines späteren Schritts (hinter einem Knoten) sind erlaubt", async () => {
    const { target, app } = await oeffne("OE3XNR V OE3XLR", 2);
    expect(q(target, "[data-nc-digis]")).toBeNull();
    expect(knopf(target).disabled).toBe(false);
    abschicken(target);
    await warten();
    expect(connect).toHaveBeenCalledWith(2, 1, "N1CALL", "OE3XNR V OE3XLR");
    unmount(app);
  });

  it("Digipeater auf dem Modemport: Meldung wie die Engine, kein Verbinden", async () => {
    const { target, app } = await oeffne(" v OE3XLR, OE3XNR", 2);
    expect(q(target, "[data-nc-digis]").textContent).toBe("Port KW ist ein Modemport: keine Digipeater möglich");
    expect(knopf(target).disabled).toBe(true);
    abschicken(target);
    await warten();
    expect(connect).not.toHaveBeenCalled();
    setLang("en");
    await warten();
    expect(q(target, "[data-nc-digis]").textContent).toBe("Port KW is a modem port: digipeaters are not possible");
    setLang("de");
    // Auf AX.25 ist derselbe Pfad erlaubt.
    await portWahl(target, "4");
    expect(q(target, "[data-nc-digis]")).toBeNull();
    expect(knopf(target).disabled).toBe(false);
    unmount(app);
  });
});
