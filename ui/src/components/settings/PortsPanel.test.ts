import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  retryPort: vi.fn(() => Promise.resolve()),
  serialPorts: vi.fn(() => Promise.resolve([{ name: "COM5", description: "TH-D75" }])),
  cm108Devices: vi.fn(() => Promise.resolve([{ id: "hid-a", name: "USB PnP Sound Device" }])),
  deviceFingerprint: vi.fn(() => Promise.resolve("a")),
  audioDevices: vi.fn(() =>
    Promise.resolve({ inputs: ["USB Audio In", "Mikrofon"], outputs: ["USB Audio Out", "Lautsprecher"] }),
  ),
}));

import PortsPanel from "./PortsPanel.svelte";
import { audioDevices, cm108Devices, deviceFingerprint, retryPort, saveSettings, serialPorts, type PortSettings, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { applyEvent, loadSettings, notice, resetTerminal, settings } from "../../lib/stores";

const basis = (): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] }],
  ports: [],
  ui: { theme: "system", accent: "", colors: {}, font: "", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: {
    ctext_known: { enabled: true, text: "" },
    ctext_unknown: { enabled: true, text: "" },
  },
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function tippen(ziel: HTMLElement, id: string, v: string) {
  const el = ziel.querySelector(`#${id}`) as HTMLInputElement;
  el.value = v;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

function absenden(ziel: HTMLElement) {
  (ziel.querySelector("form.port-form") as HTMLFormElement).dispatchEvent(
    new Event("submit", { bubbles: true, cancelable: true }),
  );
}

function ausfuellen(ziel: HTMLElement, name: string, host: string, ziel_port: string, lokal: string) {
  tippen(ziel, "p-name", name);
  tippen(ziel, "p-host", host);
  tippen(ziel, "p-port", ziel_port);
  tippen(ziel, "p-lport", lokal);
}

describe("PortsPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    notice.set(null);
    resetTerminal();
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Hilfe-Knopf folgt der Port-Art und dem Kenwood-Profil", async () => {
    const c = mount(PortsPanel, { target: ziel });
    const seite = () => (ziel.querySelector("form.port-form [data-help]") as HTMLElement).dataset.help;
    const waehlen = async (id: string, v: string) => {
      const el = ziel.querySelector(`#${id}`) as HTMLSelectElement;
      el.value = v;
      el.dispatchEvent(new Event("change", { bubbles: true }));
      await warten();
    };
    await warten();
    expect(seite()).toBe("ports/axudp");
    await waehlen("p-kind", "soundcard");
    expect(seite()).toBe("ports/soundcard");
    await waehlen("p-kind", "kiss_serial");
    await waehlen("p-init", "none");
    expect(seite()).toBe("ports/kiss-serial");
    await waehlen("p-init", "kenwood");
    expect(seite()).toBe("ports/kenwood");
    unmount(c);
  });

  it("legt einen gültigen AXUDP-Port an und speichert ihn", async () => {
    const c = mount(PortsPanel, { target: ziel });
    ausfuellen(ziel, "HAMNET OE2XZR", "44.143.40.90", "10094", "10094");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    const s = vi.mocked(saveSettings).mock.calls[0][0];
    expect(s.ports).toHaveLength(1);
    expect(s.ports[0].id).toBe(1);
    expect(s.ports[0].name).toBe("HAMNET OE2XZR");
    expect(s.ports[0].kind).toEqual({
      type: "axudp",
      remote_host: "44.143.40.90",
      remote_port: 10094,
      local_port: 10094,
      keepalive: true,
    });
    expect("axudp" in s.ports[0]).toBe(false);
    // Voreinstellungen für AX.25 und Zeichensatz
    expect(s.ports[0].link).toEqual({
      paclen: 256,
      maxframe: 4,
      n2: 10,
      t1_init_ms: 3000,
      t1_min_ms: 1000,
      t1_max_ms: 30000,
      t3_ms: 180000,
      radio_baud: 1200,
    });
    // Neue Ports senden ab 0.6.4 UTF-8.
    expect(s.ports[0].tx_charset).toBe("Utf8");
    expect(ziel.textContent).toContain("HAMNET OE2XZR");
    expect(ziel.querySelector(".form-error")).toBeNull();
    unmount(c);
  });

  it("AXUDP-Felder: leer mit Beispielen als Platzhalter", async () => {
    const c = mount(PortsPanel, { target: ziel });
    await warten();
    const feld = (id: string) => ziel.querySelector(`#${id}`) as HTMLInputElement;
    expect(feld("p-name").placeholder).toBe("z. B. HAMNET Salzburg");
    expect(feld("p-host").placeholder).toBe("z. B. 44.143.40.90");
    expect(feld("p-port").placeholder).toBe("z. B. 10094");
    expect(feld("p-lport").placeholder).toBe("z. B. 10094");
    expect([feld("p-name").value, feld("p-host").value, feld("p-port").value, feld("p-lport").value]).toEqual(["", "", "", ""]);
    expect((ziel.querySelector("#p-charset") as HTMLSelectElement).value).toBe("Utf8");
    // Ohne Ports: Meldung statt Speichern.
    tippen(ziel, "p-name", "X");
    tippen(ziel, "p-host", "44.143.40.90");
    absenden(ziel);
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    expect(ziel.querySelector(".form-error")).not.toBeNull();
    unmount(c);
  });

  it("lehnt den lokalen Port 0 ab und zeigt die Meldung", async () => {
    const c = mount(PortsPanel, { target: ziel });
    ausfuellen(ziel, "Test", "44.143.40.90", "10094", "0");
    absenden(ziel);
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("lokale UDP-Port");
    expect(get(settings)?.ports).toHaveLength(0);
    unmount(c);
  });

  it("Löschen entfernt die Port-Kennung aus allen Unterkonfigurationen", async () => {
    const s = mitPort(1);
    s.ports.push({ ...s.ports[0], id: 2, name: "KISS" });
    s.calls[0].profiles = [
      { id: 1, label: "", ssids: [0], ports: [1, 2] },
      { id: 2, label: "", ssids: [1], ports: [1] },
    ];
    s.calls.push({ call: "OE2XKL", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 3, label: "", ssids: [0], ports: [2, 1] }] });
    loadSettings(s);
    const c = mount(PortsPanel, { target: ziel });
    const knopf = () => ziel.querySelector('button[data-delete="1"]');
    (knopf() as HTMLButtonElement).click();
    await warten();
    (knopf() as HTMLButtonElement).click();
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    const neu = get(settings)!;
    expect(neu.ports.map((p) => p.id)).toEqual([2]);
    expect(neu.calls[0].profiles.map((p) => p.ports)).toEqual([[2], []]);
    expect(neu.calls[1].profiles[0].ports).toEqual([2]);
    unmount(c);
  });

  it("lehnt einen Zielport über 65535 ab", async () => {
    const c = mount(PortsPanel, { target: ziel });
    ausfuellen(ziel, "Test", "44.143.40.90", "65536", "10094");
    absenden(ziel);
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Ziel-UDP-Port");
    unmount(c);
  });

  it("lehnt leeren Namen, leeren Host und doppelten lokalen Port ab", async () => {
    const s = basis();
    s.ports.push({
      id: 1, name: "SIM", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 },
      link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
      tx_charset: "Windows1252",
    });
    loadSettings(s);
    const c = mount(PortsPanel, { target: ziel });
    ausfuellen(ziel, "", "44.143.40.90", "93", "93");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Namen");
    ausfuellen(ziel, "Neu", " ", "93", "93");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Host");
    ausfuellen(ziel, "Neu", "44.143.40.90", "93", "47101");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("SIM");
    expect(saveSettings).not.toHaveBeenCalled();
    unmount(c);
  });

  it("bearbeitet einen Port inklusive Erweitert und Zeichensatz", async () => {
    const s = basis();
    s.ports.push({
      id: 7, name: "SIM", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 },
      link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
      tx_charset: "Windows1252",
    });
    loadSettings(s);
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await tick();
    expect((ziel.querySelector("#p-name") as HTMLInputElement).value).toBe("SIM");
    tippen(ziel, "p-paclen", "128");
    const cs = ziel.querySelector("#p-charset") as HTMLSelectElement;
    cs.value = "Utf8";
    cs.dispatchEvent(new Event("change", { bubbles: true }));
    absenden(ziel);
    await warten();
    const p = vi.mocked(saveSettings).mock.calls[0][0].ports;
    expect(p).toHaveLength(1);
    expect(p[0].id).toBe(7);
    expect(p[0].link.paclen).toBe(128);
    expect(p[0].tx_charset).toBe("Utf8");
    unmount(c);
  });

  it("AXUDP-Keep-Alive: ab Werk an, abschaltbar; ältere Ports ohne Angabe gelten als an", async () => {
    const s = basis();
    s.ports.push(
      {
        id: 7, name: "ALT", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 },
        link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
        tx_charset: "Utf8",
      },
      {
        id: 8, name: "AUS", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47102, local_port: 47103, keepalive: false },
        link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
        tx_charset: "Utf8",
      },
    );
    loadSettings(s);
    const c = mount(PortsPanel, { target: ziel });
    const haken = () => ziel.querySelector("#p-keepalive") as HTMLInputElement;
    // Neuer Port: an.
    expect(haken().checked).toBe(true);
    const bearbeiten = (i: number) => (ziel.querySelectorAll("button[data-edit]")[i] as HTMLButtonElement).click();
    bearbeiten(0);
    await tick();
    expect(haken().checked).toBe(true);
    bearbeiten(1);
    await tick();
    expect(haken().checked).toBe(false);
    // Einschalten und speichern.
    haken().click();
    absenden(ziel);
    await warten();
    const p = vi.mocked(saveSettings).mock.calls[0][0].ports;
    expect(p.find((x) => x.id === 8)?.kind).toMatchObject({ type: "axudp", keepalive: true });
    unmount(c);
  });

  it("lehnt ungültige AX.25-Parameter ab", async () => {
    const c = mount(PortsPanel, { target: ziel });
    ausfuellen(ziel, "Test", "44.143.40.90", "93", "93");
    tippen(ziel, "p-paclen", "999");
    absenden(ziel);
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("PACLEN");
    unmount(c);
  });

  it("löscht einen Port erst nach Bestätigung", async () => {
    const s = basis();
    s.ports.push({
      id: 1, name: "SIM", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 },
      link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
      tx_charset: "Windows1252",
    });
    loadSettings(s);
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("button[data-delete]") as HTMLButtonElement).click();
    await warten();
    expect(saveSettings).not.toHaveBeenCalled();
    (ziel.querySelector("button[data-delete]") as HTMLButtonElement).click();
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(get(settings)?.ports).toHaveLength(0);
    unmount(c);
  });

  it("zeigt spätere Anbindungen ausgegraut", () => {
    const c = mount(PortsPanel, { target: ziel });
    const spaeter = ziel.querySelectorAll(".portcard.later");
    expect(spaeter.length).toBe(2);
    expect(spaeter[0].textContent).toContain("später");
    unmount(c);
  });

  const mitPort = (id: number): Settings => {
    const s = basis();
    s.ports.push({
      id,
      name: "SIM",
      kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 },
      link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
      tx_charset: "Windows1252",
    });
    return s;
  };
  const offeneSitzung = (id: number, port: number) => {
    applyEvent({ type: "SessionOpened", id, local: "OE2WAO", remote: "OE1XBB", port, via: [], incoming: false, ssid_auto: false, port_name: "" });
    applyEvent({ type: "SessionState", id, state: "Connected", reason: null });
  };

  it("Löschen mit offener Verbindung fragt mit Anzahl nach", async () => {
    loadSettings(mitPort(1));
    offeneSitzung(1, 1);
    offeneSitzung(2, 1);
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("button[data-delete]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.textContent).toContain("2 Verbindungen über diesen Port werden getrennt");
    expect(saveSettings).not.toHaveBeenCalled();
    (ziel.querySelector("button[data-delete]") as HTMLButtonElement).click();
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("Ändern von Host verlangt Bestätigung bei offener Verbindung, Link-Parameter nicht", async () => {
    loadSettings(mitPort(1));
    offeneSitzung(1, 1);
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await tick();
    tippen(ziel, "p-paclen", "128");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);

    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await tick();
    tippen(ziel, "p-host", "10.0.0.1");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(ziel.querySelector("#p-warn")?.textContent).toContain("1 Verbindung über diesen Port wird getrennt");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(2);
    expect(vi.mocked(saveSettings).mock.calls[1][0].ports[0].kind).toMatchObject({ remote_host: "10.0.0.1" });
    unmount(c);
  });

  it("Abbrechen nimmt die Warnung zurück", async () => {
    loadSettings(mitPort(1));
    offeneSitzung(1, 1);
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await tick();
    tippen(ziel, "p-host", "10.0.0.1");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector("#p-warn")).not.toBeNull();
    const abbrechen = [...ziel.querySelectorAll("form.port-form button")].find((b) => b.textContent === "Abbrechen") as HTMLButtonElement;
    abbrechen.click();
    await warten();
    expect(ziel.querySelector("#p-warn")).toBeNull();
    expect(saveSettings).not.toHaveBeenCalled();
    unmount(c);
  });

  it("neue Kennung kollidiert nicht mit Kennungen, die noch in der Oberfläche vorkommen", async () => {
    // Port 5 wurde gelöscht, aber Sitzung, Status und Monitor kennen ihn noch.
    applyEvent({ type: "Port", id: 5, status: "Up" });
    applyEvent({ type: "Monitor", time_ms: 1, port: 6, dir: "Rx", summary: null, text: "x", raw: [] });
    offeneSitzung(1, 7);
    const c = mount(PortsPanel, { target: ziel });
    ausfuellen(ziel, "Neu", "44.143.40.90", "93", "93");
    absenden(ziel);
    await warten();
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports[0].id).toBe(8);
    unmount(c);
  });

  it("lehnt ungültige Hosts ab, nimmt Hostnamen und IPv4", async () => {
    const c = mount(PortsPanel, { target: ziel });
    for (const h of ["a b", "300.1.1.1", "1.2.3", "-x.de", "host_name", "a..b"]) {
      ausfuellen(ziel, "T", h, "93", "93");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent, h).toContain("Host");
    }
    expect(saveSettings).not.toHaveBeenCalled();
    for (const [i, h] of ["db0xyz.ampr.org", "44.143.40.90"].entries()) {
      ausfuellen(ziel, "T" + i, h, "93", String(1000 + i));
      absenden(ziel);
      await warten();
    }
    expect(saveSettings).toHaveBeenCalledTimes(2);
    unmount(c);
  });
  it("AXUDP lehnt IPv6-Adressen ab (der Transport kann nur IPv4)", async () => {
    const c = mount(PortsPanel, { target: ziel });
    for (const h of ["fe80::1", "[::1]", "::ffff:44.143.40.90"]) {
      ausfuellen(ziel, "T", h, "93", "93");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent, h).toContain("AXUDP kann nur IPv4");
    }
    expect(saveSettings).not.toHaveBeenCalled();
    unmount(c);
  });
  it("belegter Port: Status übersetzt, Erneut versuchen ruft retryPort", async () => {
    const s = basis();
    s.ports = [
      {
        id: 3, name: "SIM", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 },
        link: { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 },
        tx_charset: "Windows1252",
      },
    ];
    loadSettings(s);
    applyEvent({ type: "Port", id: 3, status: { Busy: 47101 } });
    const c = mount(PortsPanel, { target: ziel });
    await warten();
    const chip = ziel.querySelector(".portcard [data-status]") as HTMLElement;
    expect(chip.textContent).toBe("Belegt");
    expect(chip.title).toContain("belegt oder gesperrt");
    (ziel.querySelector("[data-retry='3']") as HTMLButtonElement).click();
    expect(retryPort).toHaveBeenCalledWith(3);
    applyEvent({ type: "Port", id: 3, status: "Up" });
    await warten();
    expect(ziel.querySelector("[data-retry='3']")).toBeNull();
    unmount(c);
  });

  // --- KISS über TCP und seriell ---

  const art = (ziel: HTMLElement, wert: string) => {
    const sel = ziel.querySelector("#p-kind") as HTMLSelectElement;
    sel.value = wert;
    sel.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const waehlen = (ziel: HTMLElement, id: string, wert: string) => {
    const sel = ziel.querySelector(`#${id}`) as HTMLSelectElement;
    sel.value = wert;
    sel.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const wert = (ziel: HTMLElement, id: string) => (ziel.querySelector(`#${id}`) as HTMLInputElement | null)?.value;
  const LINK = { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 };

  it("KISS über TCP: Felder mit Vorgaben, gespeichert als kiss_tcp", async () => {
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_tcp");
    await tick();
    expect(ziel.querySelector("#p-host")).toBeNull();
    expect(wert(ziel, "p-tcp-host")).toBe("127.0.0.1");
    expect(wert(ziel, "p-tcp-port")).toBe("8001");
    expect(wert(ziel, "p-channel")).toBe("0");
    expect(wert(ziel, "p-radio-baud")).toBe("1200");
    // Lokal: kein Hinweis auf fehlenden Zugangsschutz
    expect(ziel.querySelector("#p-hint-remote")).toBeNull();
    tippen(ziel, "p-name", "Direwolf");
    waehlen(ziel, "p-radio-baud", "9600");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    const p = vi.mocked(saveSettings).mock.calls[0][0].ports[0];
    expect(p.kind.type).toBe("kiss_tcp");
    expect(p).toMatchObject({ name: "Direwolf", kind: { type: "kiss_tcp", host: "127.0.0.1", port: 8001, channel: 0 } });
    expect(p.link.radio_baud).toBe(9600);
    // Portliste: Kennzeichen der Art und Adresse
    const karte = ziel.querySelector(".portcard[data-kind='kiss_tcp']") as HTMLElement;
    expect(karte.querySelector("[data-kind-tag]")?.textContent).toBe("KISS TCP");
    expect(karte.textContent).toContain("127.0.0.1 : 8001");
    unmount(c);
  });

  it("KISS über TCP: Hinweis „kein Zugangsschutz“ nur bei entferntem Host", async () => {
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_tcp");
    await tick();
    for (const h of ["127.0.0.1", "localhost", "LocalHost", "::1", "[::1]"]) {
      tippen(ziel, "p-tcp-host", h);
      await tick();
      expect(ziel.querySelector("#p-hint-remote"), h).toBeNull();
    }
    for (const h of ["192.168.1.20", "pi.local", "44.143.1.2"]) {
      tippen(ziel, "p-tcp-host", h);
      await tick();
      expect(ziel.querySelector("#p-hint-remote")?.textContent, h).toContain("keinen Zugangsschutz");
    }
    unmount(c);
  });

  it("KISS über TCP: ungültiger Kanal und doppelte Kombination abgelehnt, anderer Kanal erlaubt", async () => {
    const s = basis();
    s.ports.push({ id: 1, name: "DW", kind: { type: "kiss_tcp", host: "localhost", port: 8001, channel: 0 }, link: LINK, tx_charset: "Windows1252" });
    loadSettings(s);
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_tcp");
    await tick();
    tippen(ziel, "p-name", "DW2");
    tippen(ziel, "p-channel", "16");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("KISS-Kanal");
    tippen(ziel, "p-channel", "0");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("„DW“");
    expect(saveSettings).not.toHaveBeenCalled();
    tippen(ziel, "p-channel", "1");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("KISS seriell: Auswahl aus der Liste, Profil-Vorgabe, gespeichert als kiss_serial", async () => {
    vi.mocked(serialPorts).mockClear();
    const c = mount(PortsPanel, { target: ziel });
    expect(serialPorts).not.toHaveBeenCalled();
    art(ziel, "kiss_serial");
    await warten();
    expect(serialPorts).toHaveBeenCalledTimes(1);
    const liste = ziel.querySelector("#p-device-list") as HTMLSelectElement;
    expect([...liste.options].map((o) => o.textContent)).toContain("COM5 – TH-D75");
    // Vorgabe-Profil
    const profil = ziel.querySelector("#p-init") as HTMLSelectElement;
    expect(profil.value).toBe("none");
    expect(profil.selectedOptions[0].textContent).toBe("Gerät ist schon im KISS-Modus");
    expect(ziel.querySelector("#p-init-lines")).toBeNull();
    expect(wert(ziel, "p-baud")).toBe("9600");
    expect(ziel.querySelector("#p-hint-serial")?.textContent).toContain("dialout");
    expect(ziel.querySelector("#p-hint-serial")?.textContent).toContain("TH-D75");
    // Ohne Gerät: Meldung
    tippen(ziel, "p-name", "D75");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("serielle Schnittstelle");
    waehlen(ziel, "p-device-list", "COM5");
    await tick();
    expect(wert(ziel, "p-device")).toBe("COM5");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    const p = vi.mocked(saveSettings).mock.calls[0][0].ports[0];
    expect(p.kind).toEqual({
      type: "kiss_serial",
      device: "COM5",
      baud: 9600,
      channel: 0,
      init: "none",
      init_lines: [],
      exit_kiss: false,
      data_band: 0,
      tnc: { use_device: true, txdelay_ms: 300, persist: 63, slottime_ms: 100, txtail_ms: 10, full_duplex: false },
    });
    expect(p.enabled).toBe(true);
    expect(ziel.querySelector(".portcard[data-kind='kiss_serial'] [data-kind-tag]")?.textContent).toBe("KISS seriell");
    unmount(c);
  });

  describe("Geräte während des Bearbeitens anstecken", () => {
    beforeEach(() => {
      vi.useFakeTimers();
      for (const f of [audioDevices, serialPorts, cm108Devices, deviceFingerprint]) vi.mocked(f).mockClear();
      vi.mocked(deviceFingerprint).mockResolvedValue("a");
    });
    afterEach(() => {
      vi.useRealTimers();
      vi.mocked(deviceFingerprint).mockResolvedValue("a");
    });
    const takt = async () => {
      vi.advanceTimersByTime(2000);
      await warten();
    };
    const eingaenge = () => [...(ziel.querySelector("#p-sc-input") as HTMLSelectElement).options].map((o) => o.value);
    const neueKarte = () => {
      vi.mocked(deviceFingerprint).mockResolvedValue("b");
      vi.mocked(audioDevices).mockResolvedValueOnce({ inputs: ["Mikrofon", "Neue Karte", "USB Audio In"], outputs: ["Lautsprecher"] });
    };

    it("Soundkarte erscheint von selbst, die Auswahl bleibt; ohne Änderung wird nichts neu gelesen", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      waehlen(ziel, "p-sc-input", "USB Audio In");
      await takt();
      await takt();
      expect(audioDevices).toHaveBeenCalledTimes(1);
      neueKarte();
      await takt();
      expect(eingaenge()).toContain("Neue Karte");
      expect(wert(ziel, "p-sc-input")).toBe("USB Audio In");
      // Einen Takt später noch einmal (Rechte bzw. Treiber kommen oft verzögert), dann Ruhe.
      await takt();
      expect(audioDevices).toHaveBeenCalledTimes(3);
      await takt();
      expect(audioDevices).toHaveBeenCalledTimes(3);
      unmount(c);
    });

    it("inzwischen andere Anschlussart gewählt: beim Zurückwechseln ist die Liste aktuell", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      art(ziel, "axudp");
      await warten();
      vi.mocked(deviceFingerprint).mockClear();
      await takt();
      expect(deviceFingerprint).not.toHaveBeenCalled();
      neueKarte();
      art(ziel, "soundcard");
      await warten();
      expect(eingaenge()).toContain("Neue Karte");
      unmount(c);
    });

    it("KISS seriell: neue Schnittstelle erscheint von selbst; geschlossen wird nicht mehr geprüft", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "kiss_serial");
      await warten();
      vi.mocked(deviceFingerprint).mockResolvedValue("b");
      vi.mocked(serialPorts).mockResolvedValueOnce([{ name: "COM9", description: null }]);
      await takt();
      expect([...(ziel.querySelector("#p-device-list") as HTMLSelectElement).options].map((o) => o.value)).toContain("COM9");
      expect(audioDevices).not.toHaveBeenCalled();
      unmount(c);
      vi.mocked(deviceFingerprint).mockClear();
      await takt();
      expect(deviceFingerprint).not.toHaveBeenCalled();
    });

    it("„Neu einlesen“ steht auch beim Eingang, ohne PTT", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      (ziel.querySelector("#p-rescan-audio") as HTMLButtonElement).click();
      await warten();
      expect(audioDevices).toHaveBeenCalledTimes(2);
      unmount(c);
    });
  });

  it("KISS seriell: Neu einlesen, Eingabe von Hand, eigene Befehle mit Zeilen", async () => {
    vi.mocked(serialPorts).mockClear();
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_serial");
    await warten();
    vi.mocked(serialPorts).mockResolvedValueOnce([
      { name: "COM5", description: "TH-D75" },
      { name: "COM7", description: null },
    ]);
    (ziel.querySelector("#p-rescan") as HTMLButtonElement).click();
    await warten();
    expect(serialPorts).toHaveBeenCalledTimes(2);
    expect([...(ziel.querySelector("#p-device-list") as HTMLSelectElement).options].map((o) => o.value)).toContain("COM7");
    tippen(ziel, "p-name", "TNC");
    tippen(ziel, "p-device", "/dev/ttyUSB0");
    waehlen(ziel, "p-init", "custom");
    await tick();
    const feld = ziel.querySelector("#p-init-lines") as HTMLTextAreaElement;
    expect(feld).not.toBeNull();
    // Eigene Befehle ohne Zeilen: Meldung
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("Befehl");
    feld.value = "KISS ON\n\n  RESTART  \n";
    feld.dispatchEvent(new Event("input", { bubbles: true }));
    const aus = ziel.querySelector("#p-exit-kiss") as HTMLInputElement;
    aus.checked = true;
    aus.dispatchEvent(new Event("change", { bubbles: true }));
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports[0].kind).toMatchObject({
      type: "kiss_serial",
      device: "/dev/ttyUSB0",
      init: "custom",
      init_lines: ["KISS ON", "RESTART"],
      exit_kiss: true,
    });
    unmount(c);
  });

  it("KISS seriell: Profil TH-D74 / TH-D75 mit Datenband; Bearbeiten füllt das Band", async () => {
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_serial");
    await warten();
    tippen(ziel, "p-name", "D75");
    tippen(ziel, "p-device", "COM5");
    expect(ziel.querySelector("#p-data-band")).toBeNull();
    waehlen(ziel, "p-init", "kenwood_tn");
    await tick();
    const profil = ziel.querySelector("#p-init") as HTMLSelectElement;
    expect(profil.selectedOptions[0].textContent).toBe("Kenwood TH-D74 / TH-D75");
    expect(ziel.querySelector("#p-init-lines")).toBeNull();
    expect(wert(ziel, "p-data-band")).toBe("0");
    waehlen(ziel, "p-data-band", "1");
    // Auch das D72-Profil setzt das Datenband, eigene Befehle nicht.
    waehlen(ziel, "p-init", "kenwood");
    await tick();
    expect(wert(ziel, "p-data-band")).toBe("1");
    waehlen(ziel, "p-init", "custom");
    await tick();
    expect(ziel.querySelector("#p-data-band")).toBeNull();
    waehlen(ziel, "p-init", "kenwood_tn");
    await tick();
    waehlen(ziel, "p-radio-baud", "9600");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    const p = vi.mocked(saveSettings).mock.calls[0][0].ports[0];
    expect(p.kind).toMatchObject({ type: "kiss_serial", device: "COM5", init: "kenwood_tn", init_lines: [], exit_kiss: false, data_band: 1 });
    expect(p.link.radio_baud).toBe(9600);
    unmount(c);

    const s = basis();
    s.ports.push(p);
    loadSettings(s);
    const c2 = mount(PortsPanel, { target: ziel });
    await warten();
    (ziel.querySelector(`button[data-edit='${p.id}']`) as HTMLButtonElement).click();
    await warten();
    expect(wert(ziel, "p-init")).toBe("kenwood_tn");
    expect(wert(ziel, "p-data-band")).toBe("1");
    unmount(c2);
  });

  it("KISS seriell: gleiches Gerät (ohne Groß-/Kleinschreibung) abgelehnt; Kenwood-Profil wählbar", async () => {
    const s = basis();
    s.ports.push({
      id: 1,
      name: "D72",
      kind: { type: "kiss_serial", device: "COM5", baud: 9600, channel: 0, init: "kenwood", init_lines: [], exit_kiss: false },
      link: LINK,
      tx_charset: "Windows1252",
    });
    loadSettings(s);
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_serial");
    await warten();
    tippen(ziel, "p-name", "Zweiter");
    tippen(ziel, "p-device", "com5");
    waehlen(ziel, "p-init", "kenwood");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("„D72“");
    expect(saveSettings).not.toHaveBeenCalled();
    unmount(c);
  });

  it("KISS seriell mit TheFirmware: keine Befehlszeilen, KISS beim Schließen verlassen wählbar", async () => {
    loadSettings(basis());
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_serial");
    await warten();
    tippen(ziel, "p-name", "TNC2");
    tippen(ziel, "p-device", "COM7");
    waehlen(ziel, "p-init", "the_firmware");
    await warten();
    expect(ziel.querySelector("#p-init-lines")).toBeNull();
    expect(ziel.querySelector("#p-init-tf")?.textContent).toContain("TheFirmware");
    (ziel.querySelector("#p-exit-kiss") as HTMLInputElement).click();
    await warten();
    absenden(ziel);
    await warten();
    const p = vi.mocked(saveSettings).mock.lastCall![0].ports.find((x) => x.name === "TNC2")!;
    expect(p.kind).toMatchObject({ type: "kiss_serial", device: "COM7", init: "the_firmware", init_lines: [], exit_kiss: true });
    unmount(c);
  });

  it("Bearbeiten eines seriellen Ports füllt das Formular; Funk-Datenrate trennt offene Verbindungen", async () => {
    const s = basis();
    const port: PortSettings = {
      id: 2,
      name: "TNC",
      kind: { type: "kiss_serial", device: "COM3", baud: 19200, channel: 2, init: "custom", init_lines: ["KISS ON", "RESTART"], exit_kiss: true },
      link: LINK,
      tx_charset: "Windows1252",
    };
    s.ports.push(port);
    loadSettings(s);
    offeneSitzung(1, 2);
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await warten();
    expect(wert(ziel, "p-kind")).toBe("kiss_serial");
    expect(wert(ziel, "p-device")).toBe("COM3");
    expect(wert(ziel, "p-baud")).toBe("19200");
    expect(wert(ziel, "p-channel")).toBe("2");
    expect((ziel.querySelector("#p-init-lines") as HTMLTextAreaElement).value).toBe("KISS ON\nRESTART");
    expect((ziel.querySelector("#p-exit-kiss") as HTMLInputElement).checked).toBe(true);
    // Unverändert speichern: keine Warnung
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    // Gespeichert mit Schalter „aktiv“ und TNC-Vorgaben (ältere Daten ohne beides), Datenband 0.
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports[0]).toEqual({
      ...port,
      enabled: true,
      kind: { ...port.kind, data_band: 0, tnc: { use_device: true, txdelay_ms: 300, persist: 63, slottime_ms: 100, txtail_ms: 10, full_duplex: false } },
    });
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await warten();
    waehlen(ziel, "p-radio-baud", "9600");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector("#p-warn")).not.toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("getrennter KISS-Port: Text „verbinde neu“ mit Grund, ohne „Erneut versuchen“", async () => {
    const s = basis();
    s.ports.push({ id: 4, name: "DW", kind: { type: "kiss_tcp", host: "127.0.0.1", port: 8001, channel: 0 }, link: LINK, tx_charset: "Windows1252" });
    loadSettings(s);
    applyEvent({ type: "Port", id: 4, status: { Reconnecting: "keine Antwort von 127.0.0.1:8001" } });
    const c = mount(PortsPanel, { target: ziel });
    await warten();
    const chip = ziel.querySelector(".portcard [data-status]") as HTMLElement;
    expect(chip.textContent).toBe("getrennt, verbinde neu …");
    expect(chip.title).toBe("keine Antwort von 127.0.0.1:8001");
    expect(ziel.querySelector("[data-retry='4']")).toBeNull();
    unmount(c);
  });

  it("TNC-Parameter: Vorgabe Parameter des Geräts, Felder erst nach Abwahl änderbar", async () => {
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_tcp");
    await tick();
    const geraet = ziel.querySelector("#p-tnc-device") as HTMLInputElement;
    const txdelay = ziel.querySelector("#p-txdelay") as HTMLInputElement;
    expect(geraet.checked).toBe(true);
    expect(txdelay.disabled).toBe(true);
    expect((ziel.querySelector("#p-duplex") as HTMLInputElement).disabled).toBe(true);
    geraet.click();
    await tick();
    expect(txdelay.disabled).toBe(false);
    tippen(ziel, "p-name", "DW");
    tippen(ziel, "p-txdelay", "3000");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("2550");
    expect(saveSettings).not.toHaveBeenCalled();
    tippen(ziel, "p-txdelay", "250");
    absenden(ziel);
    await warten();
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports[0].kind).toMatchObject({
      type: "kiss_tcp",
      tnc: { use_device: false, txdelay_ms: 250, persist: 63, slottime_ms: 100, txtail_ms: 10, full_duplex: false },
    });
    unmount(c);
  });

  it("TNC-Parameter gelten ohne Neustart; zurück zu den Werten des Geräts warnt bei offener Verbindung", async () => {
    const s = basis();
    s.ports.push({ id: 4, name: "DW", kind: { type: "kiss_tcp", host: "127.0.0.1", port: 8001, channel: 0 }, link: LINK, tx_charset: "Windows1252" });
    loadSettings(s);
    offeneSitzung(1, 4);
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await warten();
    // Ausgegraute Werte ändern nichts am Port.
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await warten();
    (ziel.querySelector("#p-tnc-device") as HTMLInputElement).click();
    await tick();
    tippen(ziel, "p-persist", "192");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector("#p-warn")).toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(2);
    // Gesendete Werte nimmt nur ein Neustart zurück.
    (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
    await warten();
    (ziel.querySelector("#p-tnc-device") as HTMLInputElement).click();
    await tick();
    absenden(ziel);
    await warten();
    expect(ziel.querySelector("#p-warn")).not.toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(2);
    unmount(c);
  });

  it("Schalter aktiv: speichert sofort, ausgeschalteter Port zeigt Aus und belegt kein Gerät", async () => {
    const s = basis();
    s.ports.push({
      id: 3,
      name: "D72",
      kind: { type: "kiss_serial", device: "COM16", baud: 9600, channel: 0, init: "kenwood", init_lines: [], exit_kiss: false },
      link: LINK,
      tx_charset: "Windows1252",
    });
    loadSettings(s);
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    const c = mount(PortsPanel, { target: ziel });
    await warten();
    const schalter = ziel.querySelector("input[data-active='3']") as HTMLInputElement;
    expect(schalter.checked).toBe(true);
    schalter.click();
    await warten();
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports.find((p) => p.id === 3)?.enabled).toBe(false);
    expect(ziel.querySelector(".portcard[data-kind='kiss_serial'] [data-status]")?.textContent).toBe("Aus");
    // Zweites Profil für dasselbe Gerät: erlaubt, solange das erste aus ist.
    art(ziel, "kiss_serial");
    await tick();
    tippen(ziel, "p-name", "D72 9600");
    tippen(ziel, "p-device", "COM16");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")).toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(2);
    unmount(c);
  });

  it("KISS über TCP: IPv6-Adresse in eckigen Klammern wird ohne Klammern gespeichert", async () => {
    const c = mount(PortsPanel, { target: ziel });
    art(ziel, "kiss_tcp");
    await tick();
    tippen(ziel, "p-name", "DW6");
    tippen(ziel, "p-tcp-host", " [::1] ");
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(vi.mocked(saveSettings).mock.calls[0][0].ports[0].kind).toMatchObject({ type: "kiss_tcp", host: "::1" });
    unmount(c);
  });
});

describe("PortsPanel: Rufzeichen je Port", () => {
  let ziel: HTMLElement;
  const axudp = (id: number): PortSettings =>
    ({ id, name: `P${id}`, kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 10094, local_port: 10000 + id } }) as PortSettings;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    resetTerminal();
    const b = basis();
    b.ports = [axudp(1)];
    b.calls[0].profiles = [
      { id: 1, label: "", ssids: [0], ports: [1] },
      { id: 2, label: "", ssids: [5], ports: [] },
    ];
    loadSettings(b);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Häkchen im Port setzt dieselbe Zuordnung wie bei der Station", async () => {
    const c = mount(PortsPanel, { target: ziel });
    await warten();
    const box = ziel.querySelector("[data-port-calls] [data-assign='2']") as HTMLInputElement;
    expect(box.checked).toBe(false);
    box.checked = true;
    box.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    const s = vi.mocked(saveSettings).mock.calls[0][0];
    expect(s.calls[0].profiles[1].ports).toEqual([1]);
    expect(s.calls[0].profiles[0].ports).toEqual([1]);
    unmount(c);
  });

  it("neuer Port nur bei der Standard-Unterkonfiguration", async () => {
    const c = mount(PortsPanel, { target: ziel });
    ausfuellen(ziel, "NEU", "44.1.2.3", "10094", "10095");
    absenden(ziel);
    await warten();
    const s = vi.mocked(saveSettings).mock.calls[0][0];
    const neu = s.ports.find((p) => p.name === "NEU")!.id;
    expect(s.calls[0].profiles[0].ports).toContain(neu);
    expect(s.calls[0].profiles[1].ports).not.toContain(neu);
    unmount(c);
  });

  describe("Soundkarte", () => {
    const art = (ziel: HTMLElement, wert: string) => {
      const sel = ziel.querySelector("#p-kind") as HTMLSelectElement;
      sel.value = wert;
      sel.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const waehlen = (ziel: HTMLElement, id: string, wert: string) => {
      const sel = ziel.querySelector(`#${id}`) as HTMLSelectElement;
      sel.value = wert;
      sel.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const LINK = { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 };
    const TNC = { use_device: false, txdelay_ms: 300, persist: 63, slottime_ms: 100, txtail_ms: 10, full_duplex: false };
    const karte = (id: number, over: Record<string, unknown> = {}): PortSettings => ({
      id,
      name: `SC${id}`,
      kind: {
        type: "soundcard",
        input_device: "USB Audio In",
        output_device: "USB Audio Out",
        channel: "mono",
        modem: "afsk1200",
        tx_level: 50,
        ptt: "rts",
        ptt_device: "COM5",
        civ_address: 164,
        civ_baud: 115200,
        tnc: TNC,
        ...over,
      } as PortSettings["kind"],
      link: LINK,
      tx_charset: "Utf8",
    });
    const mitPorts = (...l: PortSettings[]) => {
      const s = basis();
      s.ports.push(...l);
      loadSettings(s);
    };
    const da = (ziel: HTMLElement, id: string) => ziel.querySelector(`#${id}`) as HTMLInputElement | null;

    it("soundcard type shows device, ptt and level fields", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      const ein = ziel.querySelector("#p-sc-input") as HTMLSelectElement;
      expect([...ein.options].map((o) => o.value)).toEqual(expect.arrayContaining(["USB Audio In", "Mikrofon"]));
      const aus = ziel.querySelector("#p-sc-output") as HTMLSelectElement;
      expect([...aus.options].map((o) => o.value)).toContain("Lautsprecher");
      expect(da(ziel, "p-sc-channel")).not.toBeNull();
      expect(da(ziel, "p-md-mode")).not.toBeNull();
      expect(da(ziel, "p-md-baud")).not.toBeNull();
      expect(da(ziel, "p-sc-level")?.type).toBe("range");
      expect(da(ziel, "p-sc-ptt")).not.toBeNull();
      expect(da(ziel, "p-sc-ptt-device")).not.toBeNull();
      expect(ziel.querySelector("#p-sc-level-hint")?.textContent).toContain("Pegelanzeige erscheint");
      unmount(c);
    });

    it("civ fields only for civ", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      expect(da(ziel, "p-sc-civ-addr")).toBeNull();
      expect(da(ziel, "p-sc-civ-baud")).toBeNull();
      waehlen(ziel, "p-sc-ptt", "civ");
      await tick();
      expect(da(ziel, "p-sc-civ-addr")?.value).toBe("A4");
      expect(da(ziel, "p-sc-civ-baud")?.value).toBe("115200");
      waehlen(ziel, "p-sc-ptt", "dtr");
      await tick();
      expect(da(ziel, "p-sc-civ-addr")).toBeNull();
      unmount(c);
    });

    it("ptt device hidden for none", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      expect(da(ziel, "p-sc-ptt-device")).not.toBeNull();
      waehlen(ziel, "p-sc-ptt", "none");
      await tick();
      expect(da(ziel, "p-sc-ptt-device")).toBeNull();
      unmount(c);
    });

    it("tnc use_device hidden for soundcard", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "kiss_tcp");
      await tick();
      expect(da(ziel, "p-tnc-device")).not.toBeNull();
      art(ziel, "soundcard");
      await tick();
      expect(da(ziel, "p-tnc-device")).toBeNull();
      const tx = da(ziel, "p-txdelay");
      expect(tx).not.toBeNull();
      expect(tx?.disabled).toBe(false);
      unmount(c);
    });

    it("Persistenz und Slot-Zeit stehen unter Erweitert und werden gespeichert", async () => {
      mitPorts(karte(1, { tnc: { ...TNC, persist: 192, slottime_ms: 20 } }));
      const c = mount(PortsPanel, { target: ziel });
      (ziel.querySelector('[data-edit="1"]') as HTMLElement).click();
      await warten();
      const adv = ziel.querySelector("details.adv") as HTMLDetailsElement;
      expect(adv.open).toBe(true);
      expect(adv.querySelector<HTMLInputElement>("#p-persist")?.value).toBe("192");
      expect(adv.querySelector("#p-slottime")).not.toBeNull();
      expect(ziel.querySelector("#p-tnc #p-persist")).toBeNull();
      tippen(ziel, "p-persist", "128");
      tippen(ziel, "p-slottime", "50");
      absenden(ziel);
      await warten();
      const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.id === 1) as PortSettings;
      expect(p.kind).toMatchObject({ tnc: { persist: 128, slottime_ms: 50, txdelay_ms: 300 } });
      unmount(c);
    });

    it("KISS: gesperrt mit Hinweis, solange das Gerät die Werte vorgibt; AXUDP hat sie nicht", async () => {
      const c = mount(PortsPanel, { target: ziel });
      expect(da(ziel, "p-persist")).toBeNull();
      art(ziel, "kiss_tcp");
      await tick();
      expect(da(ziel, "p-persist")?.disabled).toBe(true);
      expect(ziel.querySelector("#p-access-hint")?.textContent).toContain("Parameter des Geräts verwenden");
      da(ziel, "p-tnc-device")?.click();
      await tick();
      expect(da(ziel, "p-persist")?.disabled).toBe(false);
      tippen(ziel, "p-persist", "200");
      [...ziel.querySelectorAll<HTMLButtonElement>("details.adv button")].at(-1)?.click();
      await tick();
      expect(da(ziel, "p-persist")?.value).toBe("63");
      unmount(c);
    });

    it("saving builds soundcard kind with defaults", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      tippen(ziel, "p-name", "Funk");
      waehlen(ziel, "p-sc-input", "USB Audio In");
      waehlen(ziel, "p-sc-output", "USB Audio Out");
      waehlen(ziel, "p-sc-ptt-device", "COM5");
      absenden(ziel);
      await warten();
      expect(saveSettings).toHaveBeenCalledTimes(1);
      const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard") as PortSettings;
      expect(p.kind).toEqual({
        type: "soundcard",
        input_device: "USB Audio In",
        output_device: "USB Audio Out",
        channel: "mono",
        modem: { mode: "afsk", baud: 1200, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 },
        tx_level: 50,
        ptt: "rts",
        ptt_device: "COM5",
        civ_address: 164,
        civ_baud: 115200,
        ptt_gpio: 3,
        tnc: { ...TNC, txtail_ms: 50 },
      });
      expect(p.link.radio_baud).toBe(1200);
      expect(ziel.querySelector(".portcard[data-kind='soundcard'] [data-kind-tag]")?.textContent).toBe("Soundkarte");
      unmount(c);
    });

    it("changing only the gpio pin warns about open connections, saving unchanged does not", async () => {
      // Ältere Einstellungen ohne ptt_gpio: gilt als Vorgabe 3.
      mitPorts(karte(1, { ptt: "cm108", ptt_device: "hid-a", ptt_gpio: undefined }));
      applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO", remote: "OE1XBB", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });
      applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
      const c = mount(PortsPanel, { target: ziel });
      await warten();
      (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
      await warten();
      absenden(ziel);
      await warten();
      expect(saveSettings).toHaveBeenCalledTimes(1);
      (ziel.querySelector("button[data-edit]") as HTMLButtonElement).click();
      await warten();
      waehlen(ziel, "p-sc-gpio", "4");
      absenden(ziel);
      await warten();
      expect(saveSettings).toHaveBeenCalledTimes(1);
      expect(da(ziel, "p-warn")).not.toBeNull();
      unmount(c);
    });

    it("cm108 ptt picks the only hid device and saves the gpio pin", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      tippen(ziel, "p-name", "Funk");
      waehlen(ziel, "p-sc-input", "USB Audio In");
      waehlen(ziel, "p-sc-output", "USB Audio Out");
      waehlen(ziel, "p-sc-ptt-device", "COM5");
      expect(da(ziel, "p-sc-gpio")).toBeNull();
      waehlen(ziel, "p-sc-ptt", "cm108");
      await warten();
      // Serielle Auswahl weg, HID-Gerät vorgewählt, GPIO 3 vorgegeben.
      expect(da(ziel, "p-sc-ptt-device")).toBeNull();
      expect((ziel.querySelector("#p-sc-ptt-hid") as HTMLSelectElement).value).toBe("hid-a");
      expect((ziel.querySelector("#p-sc-gpio") as HTMLSelectElement).value).toBe("3");
      expect(da(ziel, "p-hint-cm108")?.textContent).toContain("TOT");
      waehlen(ziel, "p-sc-gpio", "4");
      absenden(ziel);
      await warten();
      expect(saveSettings).toHaveBeenCalledTimes(1);
      const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard") as PortSettings;
      expect(p.kind).toMatchObject({ ptt: "cm108", ptt_device: "hid-a", ptt_gpio: 4 });
      unmount(c);
    });

    it("switching between cm108 and a serial ptt clears the device", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      tippen(ziel, "p-name", "Funk");
      waehlen(ziel, "p-sc-input", "USB Audio In");
      waehlen(ziel, "p-sc-output", "USB Audio Out");
      waehlen(ziel, "p-sc-ptt", "cm108");
      await warten();
      waehlen(ziel, "p-sc-ptt", "rts");
      await warten();
      expect((ziel.querySelector("#p-sc-ptt-device") as HTMLSelectElement).value).toBe("");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("PTT");
      expect(saveSettings).not.toHaveBeenCalled();
      unmount(c);
    });

    it("saved cm108 device that is missing stays selectable and marked", async () => {
      mitPorts(karte(1, { ptt: "cm108", ptt_device: "hid-weg", ptt_gpio: 2 }));
      const c = mount(PortsPanel, { target: ziel });
      (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
      await warten();
      const hid = ziel.querySelector("#p-sc-ptt-hid") as HTMLSelectElement;
      expect(hid.value).toBe("hid-weg");
      expect(hid.selectedOptions[0].textContent).toContain("nicht gefunden");
      expect((ziel.querySelector("#p-sc-gpio") as HTMLSelectElement).value).toBe("2");
      unmount(c);
    });

    it("missing device stays selectable and marked", async () => {
      mitPorts(karte(1, { input_device: "Altes Gerät" }));
      const c = mount(PortsPanel, { target: ziel });
      (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
      await warten();
      const ein = ziel.querySelector("#p-sc-input") as HTMLSelectElement;
      expect(ein.value).toBe("Altes Gerät");
      expect(ein.selectedOptions[0].textContent).toContain("nicht gefunden");
      unmount(c);
    });

    it("validates soundcard fields", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      tippen(ziel, "p-name", "Funk");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("Eingang");
      waehlen(ziel, "p-sc-input", "USB Audio In");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("Ausgang");
      waehlen(ziel, "p-sc-output", "USB Audio Out");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("PTT");
      waehlen(ziel, "p-sc-ptt", "civ");
      await tick();
      waehlen(ziel, "p-sc-ptt-device", "COM5");
      tippen(ziel, "p-sc-civ-addr", "ZZ");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("CI-V");
      expect(saveSettings).not.toHaveBeenCalled();
      tippen(ziel, "p-sc-civ-addr", "94");
      absenden(ziel);
      await warten();
      expect(saveSettings).toHaveBeenCalledTimes(1);
      expect((vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard")?.kind as { civ_address: number }).civ_address).toBe(0x94);
      unmount(c);
    });

    it("rejects duplicate input device and ptt device of a kiss serial port", async () => {
      mitPorts(karte(1, { ptt: "none", ptt_device: "" }), {
        id: 2,
        name: "D75",
        kind: { type: "kiss_serial", device: "COM5", baud: 9600, channel: 0, init: "none", init_lines: [], exit_kiss: false, data_band: 0, tnc: TNC },
        link: LINK,
        tx_charset: "Utf8",
      } as unknown as PortSettings);
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      tippen(ziel, "p-name", "Zweite");
      waehlen(ziel, "p-sc-input", "USB Audio In");
      waehlen(ziel, "p-sc-output", "Lautsprecher");
      waehlen(ziel, "p-sc-ptt", "none");
      await tick();
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("„SC1“");
      waehlen(ziel, "p-sc-input", "Mikrofon");
      waehlen(ziel, "p-sc-ptt", "rts");
      await tick();
      waehlen(ziel, "p-sc-ptt-device", "COM5");
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("„D75“");
      expect(saveSettings).not.toHaveBeenCalled();
      unmount(c);
    });

    it("rejects duplicate output device of another soundcard port", async () => {
      mitPorts(karte(1, { ptt: "none", ptt_device: "" }));
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      tippen(ziel, "p-name", "Zweite");
      waehlen(ziel, "p-sc-input", "Mikrofon");
      // Gleicher Ausgang, nur anders geschrieben, ist dasselbe Gerät.
      const aus = ziel.querySelector("#p-sc-output") as HTMLSelectElement;
      const opt = document.createElement("option");
      opt.value = "usb audio out";
      aus.appendChild(opt);
      waehlen(ziel, "p-sc-output", "usb audio out");
      waehlen(ziel, "p-sc-ptt", "none");
      await tick();
      absenden(ziel);
      await warten();
      expect(ziel.querySelector(".form-error")?.textContent).toContain("Ausgang");
      expect(ziel.querySelector(".form-error")?.textContent).toContain("„SC1“");
      expect(saveSettings).not.toHaveBeenCalled();
      waehlen(ziel, "p-sc-output", "Lautsprecher");
      absenden(ziel);
      await warten();
      expect(saveSettings).toHaveBeenCalledTimes(1);
      unmount(c);
    });

    it("saves radio_baud 1200 for soundcard even after a 9600 KISS port was edited", async () => {
      mitPorts({
        id: 2,
        name: "D75",
        kind: { type: "kiss_serial", device: "COM5", baud: 9600, channel: 0, init: "none", init_lines: [], exit_kiss: false, data_band: 0, tnc: TNC },
        link: { ...LINK, radio_baud: 9600 },
        tx_charset: "Utf8",
      } as unknown as PortSettings);
      const c = mount(PortsPanel, { target: ziel });
      (ziel.querySelector("[data-edit='2']") as HTMLButtonElement).click();
      await warten();
      art(ziel, "soundcard");
      await warten();
      waehlen(ziel, "p-sc-input", "USB Audio In");
      waehlen(ziel, "p-sc-output", "USB Audio Out");
      waehlen(ziel, "p-sc-ptt", "none");
      await tick();
      absenden(ziel);
      await warten();
      // Bestätigung bei Neustart abwarten, falls nötig.
      if (!vi.mocked(saveSettings).mock.calls.length) {
        absenden(ziel);
        await warten();
      }
      expect(saveSettings).toHaveBeenCalledTimes(1);
      const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.id === 2) as PortSettings;
      expect(p.kind.type).toBe("soundcard");
      expect(p.link.radio_baud).toBe(1200);
      unmount(c);
    });

    it("new soundcard port defaults to TXTAIL 50 ms, existing ports keep theirs", async () => {
      mitPorts(karte(1, { tnc: { ...TNC, txtail_ms: 10 } }));
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      expect(da(ziel, "p-txtail")?.value).toBe("50");
      // Zurück auf eine andere Art: Vorgabe der anderen Arten.
      art(ziel, "kiss_tcp");
      await tick();
      expect(da(ziel, "p-txtail")?.value).toBe("10");
      (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
      await warten();
      expect(da(ziel, "p-txtail")?.value).toBe("10");
      unmount(c);
    });

    it("CI-V address 00 is saved as 0", async () => {
      const c = mount(PortsPanel, { target: ziel });
      art(ziel, "soundcard");
      await warten();
      tippen(ziel, "p-name", "Funk");
      waehlen(ziel, "p-sc-input", "USB Audio In");
      waehlen(ziel, "p-sc-output", "USB Audio Out");
      waehlen(ziel, "p-sc-ptt", "civ");
      await tick();
      waehlen(ziel, "p-sc-ptt-device", "COM5");
      tippen(ziel, "p-sc-civ-addr", "00");
      absenden(ziel);
      await warten();
      expect(saveSettings).toHaveBeenCalledTimes(1);
      const k = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard")?.kind as { civ_address: number };
      expect(k.civ_address).toBe(0);
      unmount(c);
    });

    it("shows level meter only while the port is up", async () => {
      mitPorts(karte(1));
      applyEvent({ type: "Port", id: 1, status: "Up" });
      const c = mount(PortsPanel, { target: ziel });
      (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
      await warten();
      applyEvent({ type: "PortAudio", id: 1, level_dbfs: -12, dcd: true });
      await warten();
      expect(ziel.querySelector("[data-audio-level]")).not.toBeNull();
      expect(ziel.querySelector("#p-sc-level-hint")).toBeNull();
      applyEvent({ type: "Port", id: 1, status: "Off" });
      await warten();
      expect(ziel.querySelector("[data-audio-level]")).toBeNull();
      expect(ziel.querySelector("#p-sc-level-hint")).not.toBeNull();
      unmount(c);
    });

    describe("Modem", () => {
      const AFSK1200 = { mode: "afsk", baud: 1200, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 };
      const weiteres = (id: number, base: number, over: Record<string, unknown> = {}): PortSettings => ({
        id,
        name: `M${id}`,
        kind: {
          type: "soundcard_modem",
          base,
          modem: { ...AFSK1200, mode: "fsk", baud: 9600 },
          tx_level: 40,
          txdelay_ms: 200,
          txtail_ms: 30,
          ...over,
        } as PortSettings["kind"],
        link: { ...LINK, radio_baud: 9600 },
        tx_charset: "Utf8",
      });
      const fertig = (ziel: HTMLElement) => {
        tippen(ziel, "p-name", "Funk");
        waehlen(ziel, "p-sc-input", "USB Audio In");
        waehlen(ziel, "p-sc-output", "USB Audio Out");
        waehlen(ziel, "p-sc-ptt", "none");
      };

      it("Verfahren FSK blendet Mitte/Shift aus und den Scrambler ein", async () => {
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard");
        await warten();
        const modus = ziel.querySelector("#p-md-mode") as HTMLSelectElement;
        expect([...modus.options].map((o) => o.value)).toEqual(["afsk", "fsk"]);
        expect(modus.value).toBe("afsk");
        expect(da(ziel, "p-md-mid")?.value).toBe("1700");
        expect(da(ziel, "p-md-shift")?.value).toBe("1000");
        expect(ziel.querySelector("#p-md-tones")?.textContent).toContain("1200 Hz");
        expect(ziel.querySelector("#p-md-tones")?.textContent).toContain("2200 Hz");
        expect(da(ziel, "p-md-scrambler")).toBeNull();
        waehlen(ziel, "p-md-mode", "fsk");
        await tick();
        expect(da(ziel, "p-md-mid")).toBeNull();
        expect(da(ziel, "p-md-shift")).toBeNull();
        expect(ziel.querySelector("#p-md-tones")).toBeNull();
        expect(da(ziel, "p-md-scrambler")?.checked).toBe(true);
        // Gespeichert wird FSK mit Scrambler; die Töne bleiben erhalten.
        waehlen(ziel, "p-md-baud", "9600");
        fertig(ziel);
        await tick();
        absenden(ziel);
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard") as PortSettings;
        expect((p.kind as { modem: unknown }).modem).toEqual({ ...AFSK1200, mode: "fsk", baud: 9600 });
        expect(p.link.radio_baud).toBe(9600);
        unmount(c);
      });

      it("FX.25: ab Werk aus; Hinweis bei zu großem Paclen; gespeichert je Modem", async () => {
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard");
        await warten();
        const fx = ziel.querySelector("#p-md-fx25") as HTMLSelectElement;
        expect([...fx.options].map((o) => o.textContent!.trim().split(" ")[0])).toEqual(["aus", "16", "32", "64"]);
        expect(fx.selectedIndex).toBe(0);
        expect(ziel.querySelector("#p-md-fx25-paclen")).toBeNull();
        fx.selectedIndex = 2;
        fx.dispatchEvent(new Event("change", { bubbles: true }));
        await tick();
        expect(ziel.querySelector("#p-md-fx25-paclen")?.textContent).toContain("höchstens 180");
        tippen(ziel, "p-paclen", "180");
        await tick();
        expect(ziel.querySelector("#p-md-fx25-paclen")).toBeNull();
        fertig(ziel);
        await tick();
        absenden(ziel);
        await warten();
        const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard") as PortSettings;
        expect((p.kind as { modem: unknown }).modem).toEqual({ ...AFSK1200, fx25: 32 });
        unmount(c);
      });

      it("Baud 300 setzt 1700/200, 1200 wieder 1700/1000; eigene Töne bleiben", async () => {
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard");
        await warten();
        const baud = ziel.querySelector("#p-md-baud") as HTMLSelectElement;
        expect([...baud.options].map((o) => o.value)).toEqual(["300", "1200", "2400", "4800", "9600", "other"]);
        expect(baud.value).toBe("1200");
        waehlen(ziel, "p-md-baud", "300");
        await tick();
        expect(da(ziel, "p-md-mid")?.value).toBe("1700");
        expect(da(ziel, "p-md-shift")?.value).toBe("200");
        expect(ziel.querySelector("#p-md-tones")?.textContent).toContain("1600 Hz");
        expect(ziel.querySelector("#p-md-tones")?.textContent).toContain("1800 Hz");
        expect(ziel.querySelector("#p-md-hint-tones")).toBeNull();
        waehlen(ziel, "p-md-baud", "1200");
        await tick();
        expect(da(ziel, "p-md-shift")?.value).toBe("1000");
        // 2400: Töne bleiben, Hinweis erscheint.
        waehlen(ziel, "p-md-baud", "2400");
        await tick();
        expect(da(ziel, "p-md-mid")?.value).toBe("1700");
        expect(da(ziel, "p-md-shift")?.value).toBe("1000");
        expect(ziel.querySelector("#p-md-hint-tones")?.textContent).toContain("Gegenstation");
        // Selbst geänderte Töne bleiben auch bei 300.
        tippen(ziel, "p-md-mid", "2400");
        tippen(ziel, "p-md-shift", "2400");
        waehlen(ziel, "p-md-baud", "300");
        await tick();
        expect(da(ziel, "p-md-mid")?.value).toBe("2400");
        expect(da(ziel, "p-md-shift")?.value).toBe("2400");
        unmount(c);
      });

      it("andere Baud über das Zahlfeld; ungültige Werte gemeldet", async () => {
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard");
        await warten();
        expect(da(ziel, "p-md-baud-other")).toBeNull();
        waehlen(ziel, "p-md-baud", "other");
        await tick();
        fertig(ziel);
        tippen(ziel, "p-md-baud-other", "30000");
        await tick();
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("Baud");
        tippen(ziel, "p-md-baud-other", "600");
        tippen(ziel, "p-md-shift", "5000");
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("Töne");
        expect(saveSettings).not.toHaveBeenCalled();
        tippen(ziel, "p-md-shift", "1000");
        absenden(ziel);
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard") as PortSettings;
        expect((p.kind as { modem: { baud: number } }).modem.baud).toBe(600);
        unmount(c);
      });

      it("alte Einstellung afsk1200 wird als AFSK 1200 angezeigt und als Objekt gespeichert", async () => {
        mitPorts(karte(1));
        const c = mount(PortsPanel, { target: ziel });
        expect(ziel.querySelector(".portcard small")?.textContent).toContain("AFSK 1200 Bd");
        (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
        await warten();
        expect((ziel.querySelector("#p-md-mode") as HTMLSelectElement).value).toBe("afsk");
        expect((ziel.querySelector("#p-md-baud") as HTMLSelectElement).value).toBe("1200");
        expect(da(ziel, "p-md-mid")?.value).toBe("1700");
        expect(da(ziel, "p-md-shift")?.value).toBe("1000");
        absenden(ziel);
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard") as PortSettings;
        expect((p.kind as { modem: unknown }).modem).toEqual(AFSK1200);
        unmount(c);
      });

      it("weiteres Modem listet nur Soundkarten-Ports als Grundport", async () => {
        mitPorts(karte(1), karte(2, { input_device: "Mikrofon", output_device: "Lautsprecher", ptt: "none", ptt_device: "" }), {
          id: 3,
          name: "D75",
          kind: { type: "kiss_serial", device: "COM7", baud: 9600, channel: 0, init: "none", init_lines: [], exit_kiss: false, data_band: 0, tnc: TNC },
          link: LINK,
          tx_charset: "Utf8",
        } as unknown as PortSettings);
        const c = mount(PortsPanel, { target: ziel });
        const kinds = [...(ziel.querySelector("#p-kind") as HTMLSelectElement).options].map((o) => o.value);
        expect(kinds).toContain("soundcard_modem");
        art(ziel, "soundcard_modem");
        await warten();
        const base = ziel.querySelector("#p-md-base") as HTMLSelectElement;
        expect([...base.options].map((o) => o.value).filter((v) => v)).toEqual(["1", "2"]);
        expect(ziel.querySelector("#p-hint-soundcard-modem")?.textContent).toContain("Grundport");
        // Keine Geräte- und PTT-Felder, keine Persistenz/Slottime.
        expect(da(ziel, "p-sc-input")).toBeNull();
        expect(da(ziel, "p-sc-ptt")).toBeNull();
        expect(da(ziel, "p-persist")).toBeNull();
        expect(da(ziel, "p-slottime")).toBeNull();
        expect(ziel.querySelector("details.adv #p-access-hint")?.textContent).toContain("beim Grundport");
        expect(da(ziel, "p-tnc-device")).toBeNull();
        expect(da(ziel, "p-sc-level")).not.toBeNull();
        expect(da(ziel, "p-txdelay")?.disabled).toBe(false);
        expect(da(ziel, "p-txtail")?.disabled).toBe(false);
        expect(da(ziel, "p-md-mode")).not.toBeNull();
        unmount(c);
      });

      it("Speichern erzeugt soundcard_modem mit Grundport", async () => {
        mitPorts(karte(1));
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard_modem");
        await warten();
        tippen(ziel, "p-name", "9k6");
        waehlen(ziel, "p-md-base", "1");
        waehlen(ziel, "p-md-mode", "fsk");
        waehlen(ziel, "p-md-baud", "9600");
        await tick();
        tippen(ziel, "p-txdelay", "150");
        absenden(ziel);
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        const p = vi.mocked(saveSettings).mock.calls[0][0].ports.find((x) => x.kind.type === "soundcard_modem") as PortSettings;
        expect(p.kind).toEqual({
          type: "soundcard_modem",
          base: 1,
          modem: { ...AFSK1200, mode: "fsk", baud: 9600 },
          tx_level: 50,
          txdelay_ms: 150,
          txtail_ms: 50,
        });
        expect(p.link.radio_baud).toBe(9600);
        expect(ziel.querySelector(".portcard[data-kind='soundcard_modem'] [data-kind-tag]")?.textContent).toBe("Weiteres Modem");
        expect(ziel.querySelector(".portcard[data-kind='soundcard_modem'] small")?.textContent).toContain("SC1");
        expect(ziel.querySelector(".portcard[data-kind='soundcard_modem'] small")?.textContent).toContain("FSK 9600 Bd");
        unmount(c);
      });

      it("weiteres Modem: Grundport fehlt, gleiches Modem doppelt auf dem Kanal", async () => {
        mitPorts(karte(1), weiteres(2, 1));
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard_modem");
        await warten();
        tippen(ziel, "p-name", "Noch eins");
        waehlen(ziel, "p-md-base", "");
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("Grundport");
        waehlen(ziel, "p-md-base", "1");
        // AFSK 1200 hat schon der Grundport.
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("„SC1“");
        // FSK 9600 hat schon M2.
        waehlen(ziel, "p-md-mode", "fsk");
        waehlen(ziel, "p-md-baud", "9600");
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("„M2“");
        expect(saveSettings).not.toHaveBeenCalled();
        waehlen(ziel, "p-md-baud", "4800");
        absenden(ziel);
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        unmount(c);
      });

      it("Bearbeiten eines weiteren Modems füllt das Formular", async () => {
        mitPorts(karte(1), weiteres(2, 1));
        const c = mount(PortsPanel, { target: ziel });
        (ziel.querySelector("[data-edit='2']") as HTMLButtonElement).click();
        await warten();
        expect((ziel.querySelector("#p-kind") as HTMLSelectElement).value).toBe("soundcard_modem");
        expect((ziel.querySelector("#p-md-base") as HTMLSelectElement).value).toBe("1");
        expect((ziel.querySelector("#p-md-mode") as HTMLSelectElement).value).toBe("fsk");
        expect((ziel.querySelector("#p-md-baud") as HTMLSelectElement).value).toBe("9600");
        expect(da(ziel, "p-sc-level")?.value).toBe("40");
        expect(da(ziel, "p-txdelay")?.value).toBe("200");
        expect(da(ziel, "p-txtail")?.value).toBe("30");
        unmount(c);
      });

      it("Pegelanzeige des weiteren Modems zeigt den Eingang des Grundports", async () => {
        mitPorts(karte(1), weiteres(2, 1));
        applyEvent({ type: "Port", id: 1, status: "Up" });
        const c = mount(PortsPanel, { target: ziel });
        (ziel.querySelector("[data-edit='2']") as HTMLButtonElement).click();
        await warten();
        applyEvent({ type: "PortAudio", id: 1, level_dbfs: -12, dcd: false });
        await warten();
        expect(ziel.querySelector("[data-audio-level]")).not.toBeNull();
        applyEvent({ type: "Port", id: 1, status: "Off" });
        await warten();
        expect(ziel.querySelector("[data-audio-level]")).toBeNull();
        expect(ziel.querySelector("#p-sc-level-hint")).not.toBeNull();
        unmount(c);
      });

      it("Grundport mit weiteren Modems: nicht löschbar und nicht umstellbar", async () => {
        mitPorts(karte(1), weiteres(2, 1));
        const c = mount(PortsPanel, { target: ziel });
        const del = ziel.querySelector("[data-delete='1']") as HTMLButtonElement;
        del.click();
        await warten();
        del.click();
        await warten();
        expect(ziel.querySelector("[data-base-of='1']")?.textContent).toContain("„M2“");
        expect(saveSettings).not.toHaveBeenCalled();
        (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
        await warten();
        art(ziel, "kiss_tcp");
        await tick();
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("„M2“");
        expect(saveSettings).not.toHaveBeenCalled();
        unmount(c);
      });

      it("neues weiteres Modem warnt vor dem Trennen der Verbindungen am Grundport", async () => {
        mitPorts(karte(1));
        applyEvent({ type: "SessionOpened", id: 7, local: "OE2WAO", remote: "OE1XBB", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });
        applyEvent({ type: "SessionState", id: 7, state: "Connected", reason: null });
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard_modem");
        await warten();
        tippen(ziel, "p-name", "9k6");
        waehlen(ziel, "p-md-mode", "fsk");
        waehlen(ziel, "p-md-baud", "9600");
        absenden(ziel);
        await warten();
        expect(saveSettings).not.toHaveBeenCalled();
        expect(ziel.querySelector("#p-warn")?.textContent).toContain("1 Verbindung auf diesem Soundkanal");
        absenden(ziel);
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        unmount(c);
      });

      const offeneVerbindung = (port: number) => {
        applyEvent({ type: "SessionOpened", id: 7, local: "OE2WAO", remote: "OE1XBB", port, via: [], incoming: false, ssid_auto: false, port_name: "" });
        applyEvent({ type: "SessionState", id: 7, state: "Connected", reason: null });
      };

      it("Schalter „aktiv“ eines weiteren Modems fragt nach, wenn am Kanal Verbindungen offen sind", async () => {
        mitPorts(karte(1), weiteres(2, 1));
        offeneVerbindung(1);
        const c = mount(PortsPanel, { target: ziel });
        await warten();
        const schalter = ziel.querySelector("input[data-active='2']") as HTMLInputElement;
        schalter.click();
        await warten();
        expect(saveSettings).not.toHaveBeenCalled();
        expect(schalter.checked).toBe(true);
        expect(ziel.querySelector("[data-channel-warn='2']")?.textContent).toContain("1 Verbindung auf diesem Soundkanal");
        // Abbrechen: nichts gespeichert, Hinweis weg.
        (ziel.querySelector("[data-channel-cancel='2']") as HTMLButtonElement).click();
        await warten();
        expect(ziel.querySelector("[data-channel-warn='2']")).toBeNull();
        expect(saveSettings).not.toHaveBeenCalled();
        // Erneut, dann bestätigen: ausgeschaltet gespeichert.
        schalter.click();
        await warten();
        (ziel.querySelector("[data-channel-confirm='2']") as HTMLButtonElement).click();
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        expect(vi.mocked(saveSettings).mock.calls[0][0].ports.find((p) => p.id === 2)?.enabled).toBe(false);
        unmount(c);
      });

      it("Schalter „aktiv“ ohne offene Verbindungen oder ohne weitere Modems speichert sofort", async () => {
        mitPorts(karte(1), weiteres(2, 1), karte(3));
        offeneVerbindung(3);
        const c = mount(PortsPanel, { target: ziel });
        await warten();
        // Kanal 1/2 ohne Verbindung.
        (ziel.querySelector("input[data-active='2']") as HTMLInputElement).click();
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        // Soundkarte 3 ohne weitere Modems: wie andere Port-Arten keine Rückfrage.
        (ziel.querySelector("input[data-active='3']") as HTMLInputElement).click();
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(2);
        expect(ziel.querySelector("[data-channel-warn]")).toBeNull();
        unmount(c);
      });

      it("„Erneut versuchen“ an einem weiteren Modem fragt nach, wenn am Kanal Verbindungen offen sind", async () => {
        mitPorts(karte(1), weiteres(2, 1));
        offeneVerbindung(1);
        applyEvent({ type: "Port", id: 1, status: "Up" });
        applyEvent({ type: "Port", id: 2, status: { Error: "Abtastrate 22050 Hz reicht nicht" } });
        const c = mount(PortsPanel, { target: ziel });
        await warten();
        vi.mocked(retryPort).mockClear();
        (ziel.querySelector("[data-retry='2']") as HTMLButtonElement).click();
        await warten();
        expect(retryPort).not.toHaveBeenCalled();
        expect(ziel.querySelector("[data-channel-warn='2']")).not.toBeNull();
        (ziel.querySelector("[data-channel-confirm='2']") as HTMLButtonElement).click();
        await warten();
        expect(retryPort).toHaveBeenCalledWith(2);
        expect(ziel.querySelector("[data-channel-warn='2']")).toBeNull();
        unmount(c);
      });

      it("FSK höchstens 9600 Bd, AFSK bis 19200 Bd", async () => {
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard");
        await warten();
        fertig(ziel);
        waehlen(ziel, "p-md-mode", "fsk");
        waehlen(ziel, "p-md-baud", "other");
        await tick();
        expect(da(ziel, "p-md-baud-other")?.max).toBe("9600");
        tippen(ziel, "p-md-baud-other", "12000");
        await tick();
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("9600");
        expect(saveSettings).not.toHaveBeenCalled();
        waehlen(ziel, "p-md-mode", "afsk");
        await tick();
        expect(da(ziel, "p-md-baud-other")?.max).toBe("19200");
        absenden(ziel);
        await warten();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        unmount(c);
      });

      it("weiteres Modem: ausgeblendete Persistenz/Slottime werden nicht geprüft", async () => {
        mitPorts(karte(1));
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard");
        await warten();
        tippen(ziel, "p-persist", "999");
        tippen(ziel, "p-slottime", "99999");
        art(ziel, "soundcard_modem");
        await warten();
        tippen(ziel, "p-name", "9k6");
        waehlen(ziel, "p-md-base", "1");
        waehlen(ziel, "p-md-mode", "fsk");
        waehlen(ziel, "p-md-baud", "9600");
        await tick();
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")).toBeNull();
        expect(saveSettings).toHaveBeenCalledTimes(1);
        unmount(c);
      });

      it("Portkarte nennt den Grund, warum das weitere Modem aus ist", async () => {
        mitPorts({ ...karte(1), enabled: false }, weiteres(2, 1));
        const c = mount(PortsPanel, { target: ziel });
        await warten();
        const chip = ziel.querySelector(".portcard[data-kind='soundcard_modem'] [data-status]") as HTMLElement;
        expect(chip.textContent).toContain("Aus – Grundport „SC1“ ist ausgeschaltet");
        unmount(c);
      });

      it("Fehler der Prüfung im Backend erscheint im Formular", async () => {
        vi.mocked(saveSettings).mockRejectedValueOnce(new Error("Port „Funk“: Baud 7 ungültig (50 bis 19200)"));
        const c = mount(PortsPanel, { target: ziel });
        art(ziel, "soundcard");
        await warten();
        fertig(ziel);
        await tick();
        absenden(ziel);
        await warten();
        expect(ziel.querySelector(".form-error")?.textContent).toContain("Baud 7 ungültig");
        unmount(c);
      });
    });
  });
});

describe("PortsPanel: externes Modem", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    vi.mocked(saveSettings).mockReset();
    vi.mocked(saveSettings).mockResolvedValue(undefined);
    notice.set(null);
    resetTerminal();
    loadSettings(basis());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  const feld = <T extends HTMLElement = HTMLInputElement>(id: string) => ziel.querySelector(`#${id}`) as T;
  const waehlen = (id: string, v: string) => {
    const el = feld<HTMLSelectElement>(id);
    el.value = v;
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const gespeichert = () => vi.mocked(saveSettings).mock.calls.at(-1)![0].ports;
  const LINK = { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 };
  const modem = (id: number, over: Record<string, unknown> = {}): PortSettings => ({
    id,
    name: `ARDOP${id}`,
    kind: {
      type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515, bandwidth: 500, attempts: 5, listen: false,
      ptt: "none", ptt_device: "", civ_address: 164, civ_baud: 115200, ptt_gpio: 3, program: "", args: "", ...over,
    } as PortSettings["kind"],
    link: LINK,
    tx_charset: "Utf8",
  });
  const mitPorts = (...l: PortSettings[]) => {
    const s = basis();
    s.ports.push(...l);
    loadSettings(s);
  };
  const neu = async () => {
    const c = mount(PortsPanel, { target: ziel });
    waehlen("p-kind", "external_modem");
    await warten();
    tippen(ziel, "p-name", "KW");
    return c;
  };

  const typOptionen = () => [...feld<HTMLSelectElement>("p-em-modem").options].map((x) => [x.value, x.disabled, x.textContent]);
  const ALLE_TYPEN = [
    ["ardop", false, "ARDOP"],
    ["vara_hf", false, "VARA HF"],
    ["vara_fm", false, "VARA FM"],
  ];
  const typ = async (v: string) => {
    waehlen("p-em-modem", v);
    await warten();
  };

  it("Art und Modemtypen", async () => {
    const c = await neu();
    expect(feld<HTMLSelectElement>("p-kind").selectedOptions[0].textContent).toBe("Externes Modem");
    expect(typOptionen()).toEqual(ALLE_TYPEN);
    expect(feld("p-tnc")).toBeNull();
    expect(feld("p-radio-baud")).toBeNull();
    expect(feld("p-hint-ext-modem").textContent).toContain("PTT");
    unmount(c);
  });

  it("alle drei Modemtypen wählbar", async () => {
    mitPorts(modem(1, { modem: "vara_hf", port: 8300, bandwidth: 2750 }));
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
    await warten();
    expect(typOptionen()).toEqual(ALLE_TYPEN);
    expect(feld<HTMLSelectElement>("p-em-modem").value).toBe("vara_hf");
    expect(feld("p-em-port").value).toBe("8300");
    expect(feld("p-em-bw").value).toBe("2750");
    unmount(c);
  });

  it("Typwechsel setzt Vorgaben", async () => {
    const c = await neu();
    const bandbreiten = () => [...feld<HTMLSelectElement>("p-em-bw").options].map((o) => o.value);
    expect(feld("p-em-port").value).toBe("8515");
    expect(feld("p-em-bw").value).toBe("500");
    expect(bandbreiten()).toEqual(["200", "500", "1000", "2000"]);
    await typ("vara_hf");
    expect(feld("p-em-port").value).toBe("8300");
    expect(feld("p-em-bw").value).toBe("2300");
    expect(bandbreiten()).toEqual(["500", "2300", "2750"]);
    expect(feld("p-em-attempts")).toBeNull();
    await typ("vara_fm");
    expect(feld("p-em-bw")).toBeNull();
    expect(feld("p-em-attempts")).toBeNull();
    expect(feld("p-em-port").value).toBe("8300");
    await typ("ardop");
    expect(feld("p-em-port").value).toBe("8515");
    expect(feld("p-em-bw").value).toBe("500");
    expect(feld("p-em-attempts").value).toBe("5");
    tippen(ziel, "p-em-port", "9000");
    for (const m of ["vara_hf", "vara_fm", "ardop"]) {
      await typ(m);
      expect(feld("p-em-port").value).toBe("9000");
    }
    unmount(c);
  });

  it("Typwechsel über VARA FM: VARA HF bekommt 2300", async () => {
    const c = await neu();
    await typ("vara_fm");
    await typ("vara_hf");
    expect(feld("p-em-bw").value).toBe("2300");
    unmount(c);
  });

  it("VARA speichern", async () => {
    const c = await neu();
    // Ein ungültiger, dann ausgeblendeter Wert von ARDOP blockiert das Speichern nicht.
    tippen(ziel, "p-em-attempts", "1");
    await typ("vara_fm");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")).toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(gespeichert()[0].kind).toMatchObject({ type: "external_modem", modem: "vara_fm", port: 8300, attempts: 5 });
    expect(ziel.querySelector(".portcard small")?.textContent).toBe("VARA FM 127.0.0.1:8300");
    unmount(c);
  });

  it("Hinweis je Typ", async () => {
    const c = await neu();
    const hinweis = () => feld("p-hint-ext-modem").textContent;
    expect(hinweis()).not.toContain("EA5HVK");
    for (const m of ["vara_hf", "vara_fm"]) {
      await typ(m);
      expect(hinweis()).toContain("EA5HVK");
    }
    await typ("ardop");
    expect(hinweis()).not.toContain("EA5HVK");
    unmount(c);
  });

  it("Überschneidung mit einem ausgeschalteten Modemport ist erlaubt (wie im Backend)", async () => {
    mitPorts({ ...modem(1), enabled: false });
    const c = await neu();
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")).toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("ausgeschalteter Modemport darf die Adresse eines anderen haben", async () => {
    mitPorts(modem(1), { ...modem(2), enabled: false });
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("[data-edit='2']") as HTMLButtonElement).click();
    await warten();
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")).toBeNull();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("Vorgaben werden so gespeichert; PTT „keine“", async () => {
    const c = await neu();
    expect(feld("p-em-host").value).toBe("127.0.0.1");
    expect(feld("p-em-port").value).toBe("8515");
    expect(feld<HTMLSelectElement>("p-sc-ptt").value).toBe("none");
    expect(feld("p-sc-ptt-device")).toBeNull();
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(gespeichert()[0].kind).toEqual({
      type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515, bandwidth: 500, attempts: 5, listen: false,
      ptt: "none", ptt_device: "", civ_address: 164, civ_baud: 115200, ptt_gpio: 3, program: "", args: "",
    });
    expect(ziel.querySelector(".portcard [data-kind-tag]")?.textContent).toBe("Externes Modem");
    expect(ziel.querySelector(".portcard small")?.textContent).toBe("ARDOP 127.0.0.1:8515 · 500 Hz");
    unmount(c);
  });

  it("Datenport-Hinweis folgt dem Befehlsport", async () => {
    const c = await neu();
    expect(feld("p-em-data-port").textContent).toBe("Datenport 8516");
    tippen(ziel, "p-em-port", "9000");
    await tick();
    expect(feld("p-em-data-port").textContent).toBe("Datenport 9001");
    unmount(c);
  });

  it("Platzhalter und Beschreibung für Programm und Argumente je Modemtyp", async () => {
    const c = await neu();
    const stand = () => [feld("p-em-program").placeholder, feld("p-em-args").placeholder];
    const texte = () => ["p-em-program", "p-em-args"].map((id) => feld(id).parentElement!.querySelector("small")!.textContent);
    expect(stand()).toEqual(["ardopcf", "{port} 0 0"]);
    expect(texte().join(" ")).toContain("ardopcf");
    for (const [m, programm] of [
      ["vara_hf", "VARA.exe"],
      ["vara_fm", "VARAFM.exe"],
    ]) {
      await typ(m);
      expect(stand()).toEqual([programm, ""]);
      expect(texte().join(" ")).not.toContain("ardopcf");
      expect(texte().join(" ")).toContain("wine");
    }
    await typ("ardop");
    expect(stand()).toEqual(["ardopcf", "{port} 0 0"]);
    unmount(c);
  });

  it("Befehlszeile zeigt Programm und Argumente mit eingesetztem Port", async () => {
    const c = await neu();
    expect(feld("p-em-cmdline")).toBeNull();
    tippen(ziel, "p-em-program", String.raw` "C:\Program Files\ardop\ardopcf.exe" `);
    tippen(ziel, "p-em-args", '{port}  "USB Audio" x={port} ""');
    await tick();
    const z = feld("p-em-cmdline");
    expect(z.readOnly).toBe(true);
    expect(z.value).toBe(String.raw`"C:\Program Files\ardop\ardopcf.exe" 8515 "USB Audio" x=8515 ""`);
    tippen(ziel, "p-em-port", "8600");
    await tick();
    expect(feld("p-em-cmdline").value).toContain(" 8600 ");
    absenden(ziel);
    await warten();
    expect(gespeichert()[0].kind).toMatchObject({
      program: String.raw`"C:\Program Files\ardop\ardopcf.exe"`,
      args: '{port}  "USB Audio" x={port} ""',
    });
    unmount(c);
  });

  // Fälle wie in `launch.rs` (`args_are_split_and_port_replaced`, `args_edge_cases`): [Argumente, Port, Anzeige].
  it.each([
    ['{port} "USB Audio" plughw:1,0', "8515", 'p 8515 "USB Audio" plughw:1,0'],
    ["  ", "1", "p"],
    ['a ""  b', "1", 'p a "" b'],
    [String.raw`--p="tcp {port}"x C:\a\b.exe`, "7", String.raw`p "--p=tcp 7x" C:\a\b.exe`],
    ['a "b c  d', "1", 'p a "b c  d"'],
  ])("Befehlszeile wie expand_args: %s", async (args, port, anzeige) => {
    const c = await neu();
    tippen(ziel, "p-em-program", "p");
    tippen(ziel, "p-em-args", args);
    tippen(ziel, "p-em-port", port);
    await tick();
    expect(feld("p-em-cmdline").value).toBe(anzeige);
    unmount(c);
  });

  it("Erweitert: beim Modemport nur Paclen", async () => {
    const c = await neu();
    const felder = ["p-maxframe", "p-n2", "p-t1", "p-t1min", "p-t1max", "p-t3"];
    expect(felder.filter((i) => feld(i) !== null)).toEqual([]);
    tippen(ziel, "p-paclen", "128");
    absenden(ziel);
    await warten();
    expect(gespeichert()[0].link).toEqual({ ...LINK, paclen: 128 });
    waehlen("p-kind", "axudp");
    await warten();
    expect(felder.filter((i) => feld(i) === null)).toEqual([]);
    unmount(c);
  });

  it("Laden eines gespeicherten Modemports füllt alle Felder", async () => {
    mitPorts(modem(1, {
      host: "192.168.0.5", port: 8600, bandwidth: 2000, attempts: 9, listen: true, ptt: "civ", ptt_device: "COM5",
      civ_address: 0x94, civ_baud: 19200, program: "ardopcf", args: "{port} 0 0",
    }));
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
    await warten();
    expect(feld<HTMLSelectElement>("p-kind").value).toBe("external_modem");
    expect(["p-em-modem", "p-em-host", "p-em-port", "p-em-bw", "p-em-attempts", "p-sc-ptt", "p-sc-ptt-device", "p-sc-civ-addr", "p-sc-civ-baud", "p-em-program", "p-em-args"].map((i) => feld(i).value))
      .toEqual(["ardop", "192.168.0.5", "8600", "2000", "9", "civ", "COM5", "94", "19200", "ardopcf", "{port} 0 0"]);
    expect(feld("p-em-listen").checked).toBe(true);
    absenden(ziel);
    await warten();
    expect(gespeichert()[0].kind).toEqual(modem(1, {
      host: "192.168.0.5", port: 8600, bandwidth: 2000, attempts: 9, listen: true, ptt: "civ", ptt_device: "COM5",
      civ_address: 0x94, civ_baud: 19200, program: "ardopcf", args: "{port} 0 0",
    }).kind);
    unmount(c);
  });

  it("PTT wie bei der Soundkarte: CM108 wählt das einzige Gerät, Wechsel leert es", async () => {
    const c = await neu();
    waehlen("p-sc-ptt", "cm108");
    await warten();
    expect(feld<HTMLSelectElement>("p-sc-ptt-hid").value).toBe("hid-a");
    waehlen("p-sc-gpio", "4");
    absenden(ziel);
    await warten();
    expect(gespeichert()[0].kind).toMatchObject({ ptt: "cm108", ptt_device: "hid-a", ptt_gpio: 4 });
    waehlen("p-kind", "external_modem");
    await warten();
    tippen(ziel, "p-name", "Zwei");
    tippen(ziel, "p-em-port", "8600");
    await warten();
    waehlen("p-sc-ptt", "cm108");
    await warten();
    waehlen("p-sc-ptt", "rts");
    await warten();
    expect(feld<HTMLSelectElement>("p-sc-ptt-device").value).toBe("");
    vi.mocked(saveSettings).mockClear();
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("PTT");
    expect(saveSettings).not.toHaveBeenCalled();
    unmount(c);
  });

  it("PTT-Vorgabe folgt der Art: Soundkarte RTS, Modem keine", async () => {
    const c = mount(PortsPanel, { target: ziel });
    waehlen("p-kind", "soundcard");
    await warten();
    expect(feld<HTMLSelectElement>("p-sc-ptt").value).toBe("rts");
    waehlen("p-kind", "external_modem");
    await warten();
    expect(feld<HTMLSelectElement>("p-sc-ptt").value).toBe("none");
    waehlen("p-kind", "soundcard");
    await warten();
    expect(feld<HTMLSelectElement>("p-sc-ptt").value).toBe("rts");
    unmount(c);
  });

  it("prüft Host, Befehlsport, Versuche und Überschneidung mit anderem Modem", async () => {
    mitPorts(modem(1));
    const c = await neu();
    const fehler = async () => {
      absenden(ziel);
      await warten();
      return ziel.querySelector(".form-error")?.textContent ?? "";
    };
    expect(await fehler()).toContain("ARDOP1");
    tippen(ziel, "p-em-port", "8516");
    expect(await fehler()).toContain("ARDOP1");
    tippen(ziel, "p-em-port", "65535");
    expect(await fehler()).toContain("65534");
    tippen(ziel, "p-em-port", "8600");
    tippen(ziel, "p-em-attempts", "1");
    expect(await fehler()).toContain("15");
    tippen(ziel, "p-em-attempts", "5");
    tippen(ziel, "p-em-host", " ");
    expect(await fehler()).toContain("Host");
    expect(saveSettings).not.toHaveBeenCalled();
    unmount(c);
  });

  it("PTT-Schnittstelle: nicht doppelt mit KISS seriell oder anderem Modem", async () => {
    mitPorts(modem(1, { ptt: "rts", ptt_device: "COM5" }));
    const c = await neu();
    tippen(ziel, "p-em-port", "8600");
    waehlen("p-sc-ptt", "rts");
    await warten();
    waehlen("p-sc-ptt-device", "COM5");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("COM5");
    waehlen("p-kind", "kiss_serial");
    await warten();
    tippen(ziel, "p-device", "com5");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector(".form-error")?.textContent).toContain("ARDOP1");
    expect(saveSettings).not.toHaveBeenCalled();
    unmount(c);
  });

  it("Änderung am Modemport fragt bei offener Verbindung nach", async () => {
    mitPorts(modem(1));
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO", remote: "N1CALL", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "ARDOP1" });
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    const c = mount(PortsPanel, { target: ziel });
    (ziel.querySelector("[data-edit='1']") as HTMLButtonElement).click();
    await warten();
    waehlen("p-em-bw", "1000");
    absenden(ziel);
    await warten();
    expect(ziel.querySelector("#p-warn")).not.toBeNull();
    expect(saveSettings).not.toHaveBeenCalled();
    absenden(ziel);
    await warten();
    expect(saveSettings).toHaveBeenCalledTimes(1);
    unmount(c);
  });
});
