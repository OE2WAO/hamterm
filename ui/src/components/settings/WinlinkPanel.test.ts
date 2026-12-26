import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  winlinkCheck: vi.fn(() => Promise.resolve()),
  winlinkAbort: vi.fn(() => Promise.resolve()),
  winlinkSetPassword: vi.fn(() => Promise.resolve()),
  winlinkHasPassword: vi.fn(() => Promise.resolve(false)),
}));

import WinlinkPanel from "./WinlinkPanel.svelte";
import { saveSettings, winlinkAbort, winlinkCheck, winlinkHasPassword, winlinkSetPassword, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { setWinlinkTestModeForTests } from "../../lib/winlink";
import { mailAnchor, mailSettingsCall } from "../../lib/mail";
import { loadSettings, settings } from "../../lib/stores";
import { get } from "svelte/store";

const eintrag = (call: string, winlink?: Partial<NonNullable<Settings["calls"][number]["winlink"]>>) => ({
  call, name: "", locator: "", qth: "", email: "", website: "", note: "",
  profiles: [{ id: 1, label: "", ssids: [1], ports: [] }],
  ...(winlink
    ? {
        winlink: {
          enabled: false, call: "", host: "cms.winlink.org", port: 8772, interval_min: 0, prefer: "telnet" as const,
          packet: { enabled: false, port: 0, gateway: "", via: "", interval_min: 0 },
          modem: { enabled: false, port: 0, gateway: "", interval_min: 0 },
          ...winlink,
        },
      }
    : {}),
});

const basis = (w?: Partial<NonNullable<Settings["calls"][number]["winlink"]>>): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 },
  calls: [eintrag("OE2WAO", w)],
  ports: [],
  ui: { theme: "system", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "auto" },
  monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
  diagnostics: { log_level: "info" },
  notify: { flash: true, toast: false, badge: false, sound: false },
  incoming: { accept: "all", focus_tab: false },
  texts: { ctext_known: { enabled: true, text: "" }, ctext_unknown: { enabled: true, text: "" } },
});

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}
function aendern(el: HTMLInputElement | HTMLSelectElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}
const q = <T extends Element = HTMLInputElement>(sel: string) => document.querySelector(sel) as T;
const gespeichert = () => vi.mocked(saveSettings).mock.calls.at(-1)![0] as Settings;

describe("WinlinkPanel", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | null = null;
  /** Einhängen; die Ansicht des vorigen Tests wird abgehängt (sonst liest sie mit). */
  const einhaengen = () => (app = mount(WinlinkPanel, { target: ziel }));
  beforeEach(() => {
    if (app) unmount(app);
    app = null;
    setLang("de");
    for (const f of [saveSettings, winlinkCheck, winlinkAbort, winlinkSetPassword, winlinkHasPassword]) vi.mocked(f).mockClear();
    mailAnchor.set(null);
    mailSettingsCall.set(null);
    vi.mocked(saveSettings).mockImplementation(() => Promise.resolve());
    vi.mocked(winlinkHasPassword).mockImplementation(() => Promise.resolve(false));
    vi.mocked(winlinkCheck).mockImplementation(() => Promise.resolve());
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("zeigt Hinweis auf das Winlink-Konto und Standardwerte auch ohne winlink-Abschnitt", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(ziel.textContent).toContain("Winlink-Konto auf winlink.org");
    expect(q("#wl-host").value).toBe("cms.winlink.org");
    expect(q("#wl-port").value).toBe("8772");
    expect(q("#wl-interval").value).toBe("0");
    expect(q("#wl-call").placeholder).toBe("OE2WAO");
  });

  it("Schalter, Rufzeichen, Host, Port und Intervall werden je Rufzeichen gespeichert", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("#wl-on").click();
    await warten();
    expect(gespeichert().calls[0].winlink?.enabled).toBe(true);
    aendern(q("#wl-call"), " oe2wao ");
    await warten();
    expect(gespeichert().calls[0].winlink?.call).toBe("OE2WAO");
    aendern(q("#wl-host"), "localhost");
    await warten();
    expect(gespeichert().calls[0].winlink?.host).toBe("localhost");
    aendern(q("#wl-port"), "9000");
    await warten();
    expect(gespeichert().calls[0].winlink?.port).toBe(9000);
    aendern(q("#wl-interval"), "30");
    await warten();
    expect(gespeichert().calls[0].winlink?.interval_min).toBe(30);
    expect(gespeichert().calls[0].winlink?.enabled).toBe(true);
  });

  it("Rufzeichen-Auswahl: Einstellungen des anderen Rufzeichens bleiben unberührt", async () => {
    const s = basis({ host: "a.example" });
    s.calls.push(eintrag("OE2XKL", { host: "b.example" }));
    loadSettings(s);
    einhaengen();
    await warten();
    const sel = q<HTMLSelectElement>("select[data-winlink-call]");
    expect([...sel.options].map((o) => o.value)).toEqual(["OE2WAO", "OE2XKL"]);
    aendern(sel, "OE2XKL");
    await warten();
    expect(q("#wl-host").value).toBe("b.example");
    aendern(q("#wl-host"), "c.example");
    await warten();
    expect(gespeichert().calls[0].winlink?.host).toBe("a.example");
    expect(gespeichert().calls[1].winlink?.host).toBe("c.example");
    expect(vi.mocked(winlinkHasPassword)).toHaveBeenLastCalledWith("OE2XKL");
  });

  it("Port ungültig: alter Wert bleibt", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    aendern(q("#wl-port"), "abc");
    await warten();
    expect(q("#wl-port").value).toBe("8772");
    expect(vi.mocked(saveSettings)).not.toHaveBeenCalled();
  });

  it("Passwort wird über winlinkSetPassword gespeichert und als gespeichert angezeigt", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("#wl-pw-save").disabled).toBe(true);
    const pw = q("#wl-pw");
    pw.value = "geheim";
    pw.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    q("#wl-pw-save").click();
    await warten();
    expect(winlinkSetPassword).toHaveBeenCalledWith("OE2WAO", "geheim");
    expect(ziel.textContent).toContain("gespeichert");
    expect(q("#wl-pw")).toBeNull();
    q("#wl-pw-remove").click();
    await warten();
    expect(winlinkSetPassword).toHaveBeenLastCalledWith("OE2WAO", null);
    expect(q("#wl-pw")).not.toBeNull();
  });

  it("vorhandenes Passwort wird als gespeichert gezeigt", async () => {
    vi.mocked(winlinkHasPassword).mockImplementation(() => Promise.resolve(true));
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("#wl-pw")).toBeNull();
    expect(ziel.textContent).toContain("gespeichert");
  });

  it("gesperrter Passwortspeicher: Hinweis statt „kein Passwort“", async () => {
    vi.mocked(winlinkHasPassword).mockImplementation(() => Promise.reject("Schlüsselbund gesperrt"));
    loadSettings(basis());
    einhaengen();
    await warten();
    expect(q("[data-error='vault']").textContent).toContain("Schlüsselbund gesperrt");
  });

  it("Passwort-Fehler beim Speichern wird angezeigt", async () => {
    vi.mocked(winlinkSetPassword).mockImplementationOnce(() => Promise.reject("kaputt"));
    loadSettings(basis());
    einhaengen();
    await warten();
    const pw = q("#wl-pw");
    pw.value = "x";
    pw.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    q("#wl-pw-save").click();
    await warten();
    expect(ziel.textContent).toContain("kaputt");
  });

  it("Konto prüfen: Erfolg", async () => {
    loadSettings(basis({ enabled: true }));
    einhaengen();
    await warten();
    q("#wl-check").click();
    await warten();
    expect(winlinkCheck).toHaveBeenCalledWith("OE2WAO", "telnet");
    expect(q("#wl-check-result").textContent).toContain("Anmeldung erfolgreich");
  });

  it("Konto prüfen: Fehlertext", async () => {
    vi.mocked(winlinkCheck).mockImplementation(() => Promise.reject("Winlink-Anmeldung abgelehnt"));
    loadSettings(basis({ enabled: true }));
    einhaengen();
    await warten();
    q("#wl-check").click();
    await warten();
    expect(q("#wl-check-result").textContent).toContain("Winlink-Anmeldung abgelehnt");
    expect(q("#wl-check-result").className).toContain("wl-err");
  });

  it("Speicherfehler des Backends wird unter dem Schalter angezeigt", async () => {
    vi.mocked(saveSettings).mockImplementationOnce(() => Promise.reject(new Error("Host ungültig")));
    loadSettings(basis());
    einhaengen();
    await warten();
    aendern(q("#wl-host"), "x");
    await warten();
    expect(q("[data-error='winlink']").textContent).toContain("Host ungültig");
    expect(get(settings)?.calls[0].winlink?.host ?? "cms.winlink.org").toBe("cms.winlink.org");
  });

  /** OE2WAO mit Port 1 und 2 in der Unterkonfiguration, Port 3 fremd. */
  const mitPorts = (w?: Partial<NonNullable<Settings["calls"][number]["winlink"]>>): Settings => {
    const s = basis(w);
    s.ports = [
      { id: 1, name: "AXUDP", enabled: true } as never,
      { id: 2, name: "KISS", enabled: false } as never,
      { id: 3, name: "Nebenport", enabled: true } as never,
    ];
    s.calls[0].profiles[0].ports = [1, 2];
    return s;
  };

  describe("Verbindung: Packet", () => {
    it("Abschnitt mit Schalter, Port, Gateway, Pfad, Intervall und bevorzugtem Weg; Vorgaben ohne packet-Abschnitt", async () => {
      loadSettings(basis({ enabled: true }));
      einhaengen();
      await warten();
      expect(ziel.textContent).toContain("Verbindung: Packet");
      expect(q("#wl-packet-on")).not.toBeNull();
      expect(q<HTMLSelectElement>("#wl-packet-port").disabled).toBe(true);
      expect(q("[data-hint='wl-no-port']").textContent).toContain("OE2WAO ist keinem Port zugeordnet");
      expect(q("#wl-packet-gateway").value).toBe("");
      expect(q("#wl-packet-via").value).toBe("");
      expect(q("#wl-packet-interval").value).toBe("0");
      // Bevorzugter Weg nur bei beiden Wegen.
      expect(q("#wl-prefer")).toBeNull();
    });

    it("nur Ports des Rufzeichens; Schalter, Port, Gateway, Pfad und bevorzugter Weg werden gespeichert", async () => {
      loadSettings(mitPorts({ enabled: true }));
      einhaengen();
      await warten();
      const port = q<HTMLSelectElement>("#wl-packet-port");
      expect([...port.options].map((o) => o.textContent)).toEqual(["AXUDP", "KISS"]);
      // Port 0 (nicht gespeichert): keine Auswahl vortäuschen.
      expect(port.selectedIndex).toBe(-1);
      aendern(port, "2");
      await warten();
      expect(gespeichert().calls[0].winlink?.packet?.port).toBe(2);
      aendern(q("#wl-packet-gateway"), " oe2xzr-11 ");
      await warten();
      expect(gespeichert().calls[0].winlink?.packet?.gateway).toBe("OE2XZR-11");
      aendern(q("#wl-packet-via"), " V OE2XGR ");
      await warten();
      expect(gespeichert().calls[0].winlink?.packet?.via).toBe("V OE2XGR");
      q("#wl-packet-on").click();
      await warten();
      expect(gespeichert().calls[0].winlink?.packet?.enabled).toBe(true);
      aendern(q<HTMLSelectElement>("#wl-prefer"), "packet");
      await warten();
      expect(gespeichert().calls[0].winlink?.prefer).toBe("packet");
      // Übrige Winlink-Werte bleiben.
      expect(gespeichert().calls[0].winlink?.enabled).toBe(true);
      expect(gespeichert().calls[0].winlink?.packet?.gateway).toBe("OE2XZR-11");
    });

    it("gespeicherter Port nicht freigegeben: Hinweis, keine Auswahl", async () => {
      loadSettings(mitPorts({ packet: { enabled: false, port: 3, gateway: "", via: "", interval_min: 0 } }));
      einhaengen();
      await warten();
      expect(q<HTMLSelectElement>("#wl-packet-port").selectedIndex).toBe(-1);
      expect(q("[data-hint='wl-port-invalid']").textContent).toContain("OE2WAO");
    });

    it("Intervall: 0 = aus, sonst mindestens 10 (mit Hinweis)", async () => {
      loadSettings(mitPorts());
      einhaengen();
      await warten();
      aendern(q("#wl-packet-interval"), "5");
      await warten();
      expect(gespeichert().calls[0].winlink?.packet?.interval_min).toBe(10);
      expect(q("#wl-packet-interval").value).toBe("10");
      expect(q("[data-hint='wl-packet-interval']").textContent).toContain("Mindestens 10 Minuten");
      aendern(q("#wl-packet-interval"), "0");
      await warten();
      expect(gespeichert().calls[0].winlink?.packet?.interval_min).toBe(0);
      expect(q("[data-hint='wl-packet-interval']")).toBeNull();
      vi.mocked(saveSettings).mockClear();
      aendern(q("#wl-packet-interval"), "-3");
      await warten();
      expect(q("#wl-packet-interval").value).toBe("0");
      expect(saveSettings).not.toHaveBeenCalled();
    });

    it("Weg-Fehler wie bei MAIL → Funk: übersetzt unter „Pfad“, Eingabe bleibt; Gateway-Fehler setzt das Gateway zurück", async () => {
      setLang("en");
      loadSettings(mitPorts({ packet: { enabled: false, port: 1, gateway: "OE2XZR-11", via: "", interval_min: 0 } }));
      einhaengen();
      await warten();
      vi.mocked(saveSettings).mockRejectedValueOnce("Rufzeichen nach V fehlt");
      aendern(q("#wl-packet-via"), "V");
      await warten();
      expect(q("[data-error='wl-via']").textContent).toContain("Callsign after V missing");
      expect(q("#wl-packet-via").value).toBe("V");
      expect(q("#wl-packet-via").getAttribute("aria-invalid")).toBe("true");
      vi.mocked(saveSettings).mockRejectedValueOnce("Gateway-Rufzeichen mit SSID angeben (z. B. OE2XZR-11)");
      aendern(q("#wl-packet-gateway"), "oe2xzr");
      await warten();
      expect(q("[data-error='wl-via']").textContent).toContain("Gateway callsign with SSID");
      expect(q("#wl-packet-gateway").value).toBe("OE2XZR-11");
      // Gültiger Weg: Fehler weg.
      aendern(q("#wl-packet-via"), "V OE2XGR");
      await warten();
      expect(q("[data-error='wl-via']")).toBeNull();
    });

    it("Schalter ohne Gateway auf Englisch: Fehler übersetzt unter dem Schalter", async () => {
      setLang("en");
      vi.mocked(saveSettings).mockRejectedValueOnce("Gateway-Rufzeichen fehlt");
      loadSettings(mitPorts({ enabled: true }));
      einhaengen();
      await warten();
      q("#wl-packet-on").click();
      await warten();
      expect(q("[data-error='wl-packet']").textContent).toBe("Gateway callsign missing");
    });

    it("Schalter ohne Gateway: Fehler des Backends unter dem Schalter", async () => {
      vi.mocked(saveSettings).mockRejectedValueOnce("Gateway-Rufzeichen fehlt");
      loadSettings(mitPorts({ enabled: true }));
      einhaengen();
      await warten();
      q("#wl-packet-on").click();
      await warten();
      expect(q("[data-error='wl-packet']").textContent).toContain("Gateway-Rufzeichen fehlt");
    });

    it("Konto prüfen je Weg; Prüfen über Packet lässt sich abbrechen", async () => {
      let fertig: () => void = () => {};
      vi.mocked(winlinkCheck).mockImplementation((_c, route) => (route === "packet" ? new Promise<void>((r) => (fertig = r)) : Promise.resolve()));
      loadSettings(mitPorts({ enabled: true, packet: { enabled: true, port: 1, gateway: "OE2XZR-11", via: "", interval_min: 0 } }));
      einhaengen();
      await warten();
      expect(q("#wl-packet-abort")).toBeNull();
      q("#wl-packet-check").click();
      await warten();
      expect(winlinkCheck).toHaveBeenLastCalledWith("OE2WAO", "packet");
      expect(q("#wl-packet-check").disabled).toBe(true);
      q("#wl-packet-abort").click();
      await warten();
      expect(winlinkAbort).toHaveBeenCalledWith("OE2WAO");
      fertig();
      await warten();
      expect(q("#wl-packet-check-result").textContent).toContain("Anmeldung erfolgreich");
      expect(q("#wl-packet-abort")).toBeNull();
      q("#wl-check").click();
      await warten();
      expect(winlinkCheck).toHaveBeenLastCalledWith("OE2WAO", "telnet");
    });

    it("aus den Weg-Knöpfen: Rufzeichen und Abschnitt Packet vorgewählt und fokussiert", async () => {
      const s = mitPorts();
      s.calls.push(eintrag("OE2XKL"));
      loadSettings(s);
      mailSettingsCall.set("OE2XKL");
      mailAnchor.set("wl-packet");
      einhaengen();
      await warten();
      expect(q<HTMLSelectElement>("select[data-winlink-call]").value).toBe("OE2XKL");
      expect(document.activeElement?.id).toBe("wl-packet");
      expect(get(mailAnchor)).toBeNull();
      expect(get(mailSettingsCall)).toBeNull();
    });
  });

  describe("Verbindung: Funkmodem", () => {
    const modem = { enabled: false, port: 0, gateway: "", interval_min: 0 };
    const extern = (id: number, name: string) => ({ id, name, enabled: true, kind: { type: "external_modem", modem: "ardop" } }) as never;
    const mitModem = (w: Parameters<typeof basis>[0] = {}) => {
      const s = basis({ enabled: true, modem, ...w });
      s.ports = [{ id: 1, name: "AXUDP", enabled: true, kind: { type: "axudp" } } as never, extern(2, "KW"), extern(3, "Fremd")];
      s.calls[0].profiles[0].ports = [1, 2];
      return s;
    };
    const namen = (sel: string) => [...q<HTMLSelectElement>(sel).options].map((o) => o.textContent);

    it("Port: nur externe Modems des Rufzeichens; Packet ohne Modemports", async () => {
      loadSettings(mitModem());
      einhaengen();
      await warten();
      expect(ziel.textContent).toContain("Verbindung: Funkmodem");
      expect(namen("#wl-modem-port")).toEqual(["KW (ARDOP)"]);
      expect(q<HTMLSelectElement>("#wl-modem-port").selectedIndex).toBe(-1);
      expect(namen("#wl-packet-port")).toEqual(["AXUDP"]);
    });

    it("nur Modemports: Packet meldet, dass kein Packet-Port da ist", async () => {
      const s = mitModem();
      s.calls[0].profiles[0].ports = [2];
      loadSettings(s);
      einhaengen();
      await warten();
      expect(q<HTMLSelectElement>("#wl-packet-port").disabled).toBe(true);
      expect(q("[data-hint='wl-no-port']").textContent).toContain("Kein Packet-Port für OE2WAO");
      expect(q("[data-hint='wl-no-port']").textContent).not.toContain("keinem Port zugeordnet");
    });

    it("ohne passenden Port: Hinweis", async () => {
      loadSettings(basis({ enabled: true }));
      einhaengen();
      await warten();
      expect(q<HTMLSelectElement>("#wl-modem-port").disabled).toBe(true);
      expect(q("[data-hint='wl-modem-no-port']").textContent).toContain("Kein Port der Art Externes Modem für dieses Rufzeichen");
    });

    it("Schalter, Port, Gateway ohne SSID, Intervall und bevorzugter Weg werden gespeichert", async () => {
      loadSettings(mitModem());
      einhaengen();
      await warten();
      expect(q("#wl-prefer")).toBeNull();
      aendern(q("#wl-modem-port"), "2");
      await warten();
      aendern(q("#wl-modem-gateway"), " oe0rms ");
      await warten();
      expect(q("[data-error='wl-modem-gateway']")).toBeNull();
      q("#wl-modem-on").click();
      await warten();
      aendern(q("#wl-modem-interval"), "5");
      await warten();
      aendern(q<HTMLSelectElement>("#wl-prefer"), "modem");
      await warten();
      const w = gespeichert().calls[0].winlink!;
      expect(w.modem).toEqual({ enabled: true, port: 2, gateway: "OE0RMS", interval_min: 10 });
      expect(w.prefer).toBe("modem");
      expect([...q<HTMLSelectElement>("#wl-prefer").options].map((o) => o.textContent)).toContain("Funkmodem");
      expect(q("[data-hint='wl-modem-interval']").textContent).toContain("Mindestens 10 Minuten");
    });

    it("ungültiges Gateway: Fehler, alter Wert bleibt, nichts gespeichert", async () => {
      loadSettings(mitModem({ modem: { ...modem, gateway: "OE0RMS-10" } }));
      einhaengen();
      await warten();
      aendern(q("#wl-modem-gateway"), "oe0 rms");
      await warten();
      expect(q("[data-error='wl-modem-gateway']").textContent).toContain("Ungültiges Rufzeichen");
      expect(q("#wl-modem-gateway").value).toBe("OE0RMS-10");
      expect(saveSettings).not.toHaveBeenCalled();
    });

    it("Konto prüfen über Funkmodem mit Hinweis; lässt sich abbrechen", async () => {
      let fehler: (e: string) => void = () => {};
      vi.mocked(winlinkCheck).mockImplementation(() => new Promise<void>((_r, j) => (fehler = j)));
      vi.mocked(winlinkAbort).mockImplementationOnce(() => Promise.reject("Winlink-Abgleich abgebrochen"));
      loadSettings(mitModem({ modem: { enabled: true, port: 2, gateway: "OE0RMS", interval_min: 0 } }));
      einhaengen();
      await warten();
      expect(q("[data-hint='wl-modem-check']").textContent).toContain("Kontoprüfung über Funk baut eine ganze Verbindung auf");
      q("#wl-modem-check").click();
      await warten();
      expect(winlinkCheck).toHaveBeenLastCalledWith("OE2WAO", "modem");
      q("#wl-modem-abort").click();
      await warten();
      expect(winlinkAbort).toHaveBeenCalledWith("OE2WAO");
      expect(q("#wl-modem-check-result").textContent).toContain("abgebrochen");
      fehler("Winlink über Funkmodem ist aus oder nicht eingerichtet");
      await warten();
      expect(q("#wl-modem-abort")).toBeNull();
    });

    it("aus den Weg-Knöpfen: Abschnitt Funkmodem fokussiert", async () => {
      loadSettings(mitModem());
      mailAnchor.set("wl-modem");
      einhaengen();
      await warten();
      expect(document.activeElement?.id).toBe("wl-modem");
    });

    it("im Testbetrieb kein Block", async () => {
      setWinlinkTestModeForTests(true);
      try {
        loadSettings(mitModem());
        einhaengen();
        await warten();
        expect(q("#wl-modem")).toBeNull();
      } finally {
        setWinlinkTestModeForTests(null);
      }
    });
  });

  describe("Hauptschalter und Wege", () => {
    it("Hauptschalter aus sperrt beide Wege; Einschalten lässt Telnet und Packet unverändert", async () => {
      loadSettings(basis({ enabled: false, telnet_enabled: false, packet: { enabled: true, port: 1, gateway: "OE2XZR-11", via: "", interval_min: 0 } }));
      einhaengen();
      await warten();
      expect(q<HTMLFieldSetElement>("fieldset#wl-telnet-fields").disabled).toBe(true);
      expect(q<HTMLFieldSetElement>("fieldset#wl-packet-fields").disabled).toBe(true);
      expect(q("[data-hint='wl-locked']").textContent).toBe("Winlink ist aus – Telnet, Packet und Funkmodem sind gesperrt, die Einstellungen bleiben erhalten.");
      q("#wl-on").click();
      await warten();
      const w = gespeichert().calls[0].winlink!;
      expect(w.enabled).toBe(true);
      expect(w.telnet_enabled).toBe(false);
      expect(w.packet?.enabled).toBe(true);
      expect(w.packet?.gateway).toBe("OE2XZR-11");
      expect(q<HTMLFieldSetElement>("fieldset#wl-telnet-fields").disabled).toBe(false);
      expect(q("[data-hint='wl-locked']")).toBeNull();
    });

    it("Telnet-Schalter speichert telnet_enabled", async () => {
      loadSettings(basis({ enabled: true, host: "h.example" }));
      einhaengen();
      await warten();
      expect(q("#wl-telnet-on").checked).toBe(true);
      q("#wl-telnet-on").click();
      await warten();
      const w = gespeichert().calls[0].winlink!;
      expect(w.telnet_enabled).toBe(false);
      expect(w.enabled).toBe(true);
      expect(w.host).toBe("h.example");
    });

    it("Bevorzugter Weg nur bei beiden Wegen", async () => {
      loadSettings(basis({ enabled: true }));
      einhaengen();
      await warten();
      expect(q("#wl-prefer")).toBeNull();
      q("#wl-packet-on").click();
      await warten();
      // Packet ohne Gateway wird vom Backend abgelehnt (Mock nimmt an): Store trägt den Wert.
      expect(q("#wl-prefer")).not.toBeNull();
      q("#wl-telnet-on").click();
      await warten();
      expect(q("#wl-prefer")).toBeNull();
    });

    it("Konto prüfen Telnet bei Telnet aus gesperrt, Packet bei Packet aus", async () => {
      loadSettings(basis({ enabled: true, telnet_enabled: false }));
      einhaengen();
      await warten();
      expect(q<HTMLButtonElement>("#wl-check").disabled).toBe(true);
      expect(q<HTMLButtonElement>("#wl-packet-check").disabled).toBe(true);
    });
  });

  describe("Testbetrieb", () => {
    beforeEach(() => setWinlinkTestModeForTests(true));
    afterEach(() => setWinlinkTestModeForTests(null));
    const stored = () => ({
      enabled: true,
      host: "eigen.example",
      port: 9000,
      prefer: "packet" as const,
      packet: { enabled: true, port: 1, gateway: "OE2XZR-11", via: "", interval_min: 0 },
    });

    it("Telnet fest auf den Test-Server, kein Packet, keine Wegwahl, Hinweis", async () => {
      loadSettings(basis(stored()));
      einhaengen();
      await warten();
      expect(q("#wl-host").value).toBe("cms-z.winlink.org");
      expect(q("#wl-host").disabled).toBe(true);
      expect(q("#wl-port").value).toBe("8772");
      expect(q("#wl-port").disabled).toBe(true);
      expect(q("#wl-packet")).toBeNull();
      expect(q("#wl-prefer")).toBeNull();
      expect(ziel.textContent).toContain("Testbetrieb: nur Telnet zum Test-Server cms-z.winlink.org");
    });

    it("Texte ohne Packet und ohne Vorgabe unter dem festen Server", async () => {
      loadSettings(basis({ ...stored(), enabled: false }));
      einhaengen();
      await warten();
      expect(ziel.textContent).not.toContain("Vorgabe: cms.winlink.org");
      expect(ziel.textContent).toContain("Abgleich mit dem Winlink-Test-Server cms-z.winlink.org über Telnet.");
      expect(q('[data-hint="wl-locked"]').textContent).toBe("Winlink ist aus: Telnet ist gesperrt, die Einstellungen bleiben erhalten.");
      expect(ziel.textContent).not.toContain("Mail über das weltweite Winlink-Netz");
    });

    it("ohne Testbetrieb: die bisherigen Texte", async () => {
      setWinlinkTestModeForTests(false);
      loadSettings(basis({ ...stored(), enabled: false }));
      einhaengen();
      await warten();
      expect(ziel.textContent).toContain("Vorgabe: cms.winlink.org");
      expect(ziel.textContent).toContain("Mail über das weltweite Winlink-Netz");
      expect(q('[data-hint="wl-locked"]').textContent).toContain("Telnet, Packet und Funkmodem sind gesperrt");
    });

    it("Speichern lässt gespeicherten Host, Port und Packet unverändert", async () => {
      loadSettings(basis(stored()));
      einhaengen();
      await warten();
      aendern(q("#wl-interval"), "30");
      await warten();
      const w = gespeichert().calls[0].winlink!;
      expect([w.interval_min, w.host, w.port, w.prefer, w.packet.gateway]).toEqual([30, "eigen.example", 9000, "packet", "OE2XZR-11"]);
    });
  });
});
