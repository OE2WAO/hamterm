import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  vaultStatus: vi.fn(() => Promise.resolve({ login: false, sysop: false, mail: false })),
  setStationSecret: vi.fn(() => Promise.resolve()),
  revealStationSecret: vi.fn(() => Promise.resolve("geheim")),
  resetVault: vi.fn(() => Promise.resolve()),
  mailCheckLogin: vi.fn(() => Promise.resolve(114)),
  stationLogins: vi.fn(() => Promise.resolve([])),
  onMailHints: vi.fn(() => Promise.resolve(() => {})),
}));

import MailPanel from "./MailPanel.svelte";
import { stationLogins, mailCheckLogin, onMailHints, revealStationSecret, saveSettings, setStationSecret, vaultStatus, type Settings } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { MAIL_DEFAULTS, mailAnchor, mailCall, mailSettingsCall, mailState } from "../../lib/mail";
import { loadSettings, settings } from "../../lib/stores";

const basis = (mail?: Partial<NonNullable<NonNullable<Settings["calls"][number]["mail"]>>>): Settings => ({
  station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }],
    ...(mail
      ? { mail: { tcp_enabled: false, host: "", user: "", pop3_port: 8110, smtp_port: 8025, nntp_port: 8119, home_bbs: "", interval_min: 15, charset: "latin1" as const, radio: { enabled: false, port: 0, box_call: "", via: "", box_type: "openbcm" as const, interval_min: 30, board_titles: 30 }, ...mail } }
      : {}) }],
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

const q = <T extends Element = HTMLInputElement>(sel: string, root: ParentNode = document) => root.querySelector(sel) as T;

describe("MailPanel", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    for (const f of [saveSettings, vaultStatus, setStationSecret, revealStationSecret, mailCheckLogin, stationLogins, onMailHints]) vi.mocked(f).mockClear();
    vi.mocked(saveSettings).mockImplementation(() => Promise.resolve());
    mailAnchor.set(null);
    mailSettingsCall.set(null);
    mailCall.set("");
    vi.mocked(vaultStatus).mockImplementation(() => Promise.resolve({ login: false, sysop: false, mail: false }));
    mailState.set(null);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  /** Zwei Rufzeichen: OE2WAO (Standard, ohne Port) und OE2XKL (Port 1 und 2 freigegeben, eigene Mail-Daten). */
  const zwei = (xkl: Partial<NonNullable<Settings["calls"][number]["mail"]>> = {}): Settings => {
    const s = basis({ host: "wao.example.org" });
    s.ports = [
      { id: 1, name: "AXUDP", enabled: true } as never,
      { id: 2, name: "KISS", enabled: false } as never,
      { id: 3, name: "Nebenport", enabled: true } as never,
    ];
    s.calls.push({
      call: "OE2XKL", name: "", locator: "", qth: "", email: "", website: "", note: "",
      profiles: [{ id: 2, label: "", ssids: [0], ports: [1, 2] }],
      mail: { ...basis({ host: "xkl.example.org", user: "klub" }).calls[0].mail!, ...xkl },
    });
    return s;
  };

  it("Rufzeichen-Auswahl: Vorgabe Standard, aus dem Mail-Link vorgewählt (einmal verbraucht), sonst Auswahl der Mail-Ansicht", async () => {
    loadSettings(zwei());
    mailSettingsCall.set("OE2XKL");
    const c = mount(MailPanel, { target: ziel });
    await warten();
    const sel = q<HTMLSelectElement>("select[data-mailset-call]");
    expect([...sel.options].map((o) => o.value)).toEqual(["OE2WAO", "OE2XKL"]);
    expect(sel.value).toBe("OE2XKL");
    expect(get(mailSettingsCall)).toBeNull();
    expect(q("#ml-host").value).toBe("xkl.example.org");
    aendern(sel, "OE2WAO");
    await warten();
    expect(q("#ml-host").value).toBe("wao.example.org");
    unmount(c);
    // ohne Link: das in der Mail-Ansicht gewählte Rufzeichen
    mailCall.set("OE2XKL");
    const c2 = mount(MailPanel, { target: ziel });
    await warten();
    expect(q<HTMLSelectElement>("select[data-mailset-call]").value).toBe("OE2XKL");
    unmount(c2);
  });

  it("ein einziges Rufzeichen steht als fester Text da", async () => {
    loadSettings(basis());
    const c = mount(MailPanel, { target: ziel });
    await warten();
    const el = q<HTMLElement>("[data-mailset-call]");
    expect(el.tagName).not.toBe("SELECT");
    expect(el.textContent).toContain("OE2WAO");
    unmount(c);
  });

  it("Speichern schreibt nur die Mail-Daten des gewählten Rufzeichens", async () => {
    loadSettings(zwei());
    mailSettingsCall.set("OE2XKL");
    const c = mount(MailPanel, { target: ziel });
    await warten();
    aendern(q("#ml-host"), "neu.example.org");
    await warten();
    const gespeichert = vi.mocked(saveSettings).mock.calls.at(-1)?.[0] as Settings;
    expect(gespeichert.calls[1].mail?.host).toBe("neu.example.org");
    expect(gespeichert.calls[0].mail?.host).toBe("wao.example.org");
    unmount(c);
  });

  it("Mail-Passwort und Status unter dem Benutzer des gewählten Rufzeichens; Prüfen für dieses Rufzeichen", async () => {
    loadSettings(zwei());
    mailSettingsCall.set("OE2XKL");
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(vaultStatus).toHaveBeenCalledWith("KLUB");
    const pw = q("#ml-pw");
    pw.value = "pw";
    pw.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    q<HTMLButtonElement>("#ml-pw-save").click();
    await warten();
    expect(setStationSecret).toHaveBeenCalledWith("KLUB", "mail", "pw");
    q<HTMLButtonElement>("#ml-check").click();
    await warten();
    expect(mailCheckLogin).toHaveBeenCalledWith("OE2XKL");
    unmount(c);
  });

  it("Port-Auswahl nur mit Ports der Unterkonfigurationen des Rufzeichens; ohne Port Hinweis und gesperrt", async () => {
    loadSettings(zwei());
    mailSettingsCall.set("OE2XKL");
    const c = mount(MailPanel, { target: ziel });
    await warten();
    const sel = q<HTMLSelectElement>("#ml-radio-port");
    expect([...sel.options].map((o) => o.textContent)).toEqual(["AXUDP", "KISS"]);
    expect(sel.disabled).toBe(false);
    expect(q('[data-hint="no-port"]')).toBeNull();
    aendern(q<HTMLSelectElement>("select[data-mailset-call]"), "OE2WAO");
    await warten();
    expect(q<HTMLSelectElement>("#ml-radio-port").disabled).toBe(true);
    expect(q('[data-hint="no-port"]').textContent).toBe("OE2WAO ist keinem Port zugeordnet (Optionen › Station › Rufzeichen).");
    unmount(c);
  });

  it("Gespeicherter Port, der für das Rufzeichen nicht freigegeben ist: keine Auswahl, Hinweis", async () => {
    const s = zwei();
    s.calls[1].mail!.radio.port = 3;
    loadSettings(s);
    mailSettingsCall.set("OE2XKL");
    const c = mount(MailPanel, { target: ziel });
    await warten();
    const sel = q<HTMLSelectElement>("#ml-radio-port");
    expect(sel.selectedIndex).toBe(-1);
    expect(q('[data-hint="port-invalid"]').textContent).toBe("Der gespeicherte Port ist für OE2XKL nicht freigegeben – bitte neu wählen.");
    aendern(sel, "2");
    await warten();
    expect(get(settings)?.calls[1].mail?.radio.port).toBe(2);
    expect(q<HTMLSelectElement>("#ml-radio-port").value).toBe("2");
    expect(q('[data-hint="port-invalid"]')).toBeNull();
    unmount(c);
  });

  it("Wechsel des Rufzeichens: kein Hinweis auf das Passwort eines anderen Rufzeichens", async () => {
    // OE2WAO hat ein gespeichertes Passwort, OE2XKL (Benutzer KLUB) keins.
    vi.mocked(vaultStatus).mockImplementation((user: string) => Promise.resolve({ login: false, sysop: false, mail: user === "OE2WAO" }));
    loadSettings(zwei());
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(q<HTMLSelectElement>("select[data-mailset-call]").value).toBe("OE2WAO");
    aendern(q<HTMLSelectElement>("select[data-mailset-call]"), "OE2XKL");
    await warten();
    expect(vaultStatus).toHaveBeenLastCalledWith("KLUB");
    expect(q('[data-hint="old-user"]')).toBeNull();
    // Innerhalb desselben Rufzeichens gilt der Hinweis weiter.
    aendern(q<HTMLSelectElement>("select[data-mailset-call]"), "OE2WAO");
    await warten();
    aendern(q("#ml-user"), "dl1abc");
    await warten();
    expect(q('[data-hint="old-user"]')?.textContent).toContain("OE2WAO");
    unmount(c);
  });

  it("Beim Wechsel des Rufzeichens bleibt kein getipptes Box-Passwort stehen", async () => {
    loadSettings(zwei({ radio: { enabled: false, port: 1, box_call: "OE2XZR-8", via: "", box_type: "openbcm", interval_min: 30, board_titles: 30 } }));
    mailSettingsCall.set("OE2XKL");
    const c = mount(MailPanel, { target: ziel });
    await warten();
    const pw = q("#ml-radio-pw");
    pw.value = "altes";
    pw.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    aendern(q<HTMLSelectElement>("select[data-mailset-call]"), "OE2WAO");
    await warten();
    expect(q("#ml-radio-pw").value).toBe("");
    q<HTMLButtonElement>("#ml-radio-pw-save").click();
    await warten();
    expect(setStationSecret).not.toHaveBeenCalled();
    unmount(c);
  });

  it("Box-Anmeldung gilt dem gewählten Rufzeichen", async () => {
    loadSettings(zwei({ radio: { enabled: false, port: 1, box_call: "OE2XZR-8", via: "", box_type: "openbcm", interval_min: 30, board_titles: 30 } }));
    mailSettingsCall.set("OE2XKL");
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(vaultStatus).toHaveBeenCalledWith("OE2XZR-8", "OE2XKL");
    aendern(q<HTMLSelectElement>("#ml-radio-method"), "numbers");
    await warten();
    expect(vi.mocked(saveSettings).mock.calls.at(-1)?.[1]).toEqual({ login_method: "numbers", login_user: "", own_call: "OE2XKL" });
    const pw = q("#ml-radio-pw");
    pw.value = "g";
    pw.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    q<HTMLButtonElement>("#ml-radio-pw-save").click();
    await warten();
    expect(setStationSecret).toHaveBeenCalledWith("OE2XZR-8", "login", "g", "OE2XKL");
    unmount(c);
  });

  it("ohne Abschnitt mail: Voreinstellungen; Host speichern, Heimat-Box als Platzhalter", async () => {
    loadSettings(basis());
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(q("#ml-pop3").value).toBe("8110");
    expect(q("#ml-interval").value).toBe("15");
    expect(q("#ml-user").placeholder).toBe("OE2WAO");
    expect(q<HTMLButtonElement>("#ml-check").disabled).toBe(true);
    aendern(q("#ml-host"), "  prbox.oe2xzr.hamnet.radio ");
    await warten();
    expect(get(settings)?.calls[0].mail?.host).toBe("prbox.oe2xzr.hamnet.radio");
    expect(vi.mocked(saveSettings).mock.calls.at(-1)?.[0].calls[0].mail).toEqual({
      tcp_enabled: false,
      host: "prbox.oe2xzr.hamnet.radio",
      user: "",
      pop3_port: 8110,
      smtp_port: 8025,
      nntp_port: 8119,
      home_bbs: "",
      interval_min: 15,
      charset: "latin1",
      radio: { enabled: false, port: 0, box_call: "", via: "", box_type: "auto", interval_min: 30, board_titles: 30 },
    });
    expect(q("#ml-home").placeholder).toBe("OE2XZR");
    expect(q<HTMLButtonElement>("#ml-check").disabled).toBe(false);
    unmount(c);
  });

  it("TCP-Schalter setzt tcp_enabled, der Host schaltet nichts mehr", async () => {
    loadSettings(basis({ host: "h" }));
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(q("#tcp #ml-host")).not.toBeNull();
    expect(q("#tcp h3, #tcp h2").textContent).toBe("TCP (HAMNET)");
    q("#ml-tcp-on").click();
    await warten();
    expect(get(settings)?.calls[0].mail?.tcp_enabled).toBe(true);
    aendern(q("#ml-host"), "anders");
    await warten();
    expect(get(settings)?.calls[0].mail?.tcp_enabled).toBe(true);
    unmount(c);
  });

  it("Intervall begrenzt, Ports geprüft, Zeichensatz und Benutzer gespeichert", async () => {
    loadSettings(basis({ host: "box.example.org" }));
    const c = mount(MailPanel, { target: ziel });
    await warten();
    const iv = q("#ml-interval");
    aendern(iv, "2");
    await warten();
    expect(get(settings)?.calls[0].mail?.interval_min).toBe(5);
    expect(iv.value).toBe("5");
    aendern(iv, "5000");
    await warten();
    expect(get(settings)?.calls[0].mail?.interval_min).toBe(1440);
    aendern(iv, "0");
    await warten();
    expect(get(settings)?.calls[0].mail?.interval_min).toBe(0);
    aendern(iv, "abc");
    await warten();
    expect(iv.value).toBe("0");
    aendern(q("#ml-smtp"), "99999");
    await warten();
    expect(get(settings)?.calls[0].mail?.smtp_port).toBe(8025);
    expect(q("#ml-smtp").value).toBe("8025");
    aendern(q("#ml-nntp"), "119");
    await warten();
    expect(get(settings)?.calls[0].mail?.nntp_port).toBe(119);
    aendern(q<HTMLSelectElement>("#ml-charset"), "cp437");
    await warten();
    expect(get(settings)?.calls[0].mail?.charset).toBe("cp437");
    aendern(q("#ml-user"), " oe2abc ");
    await warten();
    expect(get(settings)?.calls[0].mail?.user).toBe("OE2ABC");
    expect(vaultStatus).toHaveBeenLastCalledWith("OE2ABC");
    expect(q("#ml-home").placeholder).toBe("BOX");
    unmount(c);
  });

  it("Passwort setzen, anzeigen, entfernen unter dem effektiven Benutzer", async () => {
    loadSettings(basis({ host: "h" }));
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(vaultStatus).toHaveBeenCalledWith("OE2WAO");
    const pw = q("#ml-pw");
    pw.value = "ttypw";
    pw.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    q<HTMLButtonElement>("#ml-pw-save").click();
    await warten();
    expect(setStationSecret).toHaveBeenCalledWith("OE2WAO", "mail", "ttypw");
    expect(document.body.textContent).toContain("gespeichert");
    q<HTMLButtonElement>("#ml-pw-eye").click();
    await warten();
    expect(revealStationSecret).toHaveBeenCalledWith("OE2WAO", "mail");
    expect(q("code").textContent).toBe("geheim");
    q<HTMLButtonElement>("#ml-pw-remove").click();
    await warten();
    expect(setStationSecret).toHaveBeenLastCalledWith("OE2WAO", "mail", null);
    expect(q("#ml-pw")).not.toBeNull();
    unmount(c);
  });

  it("anderer Benutzer ohne Passwort: Hinweis auf den bisherigen", async () => {
    vi.mocked(vaultStatus).mockImplementation((user: string) => Promise.resolve({ login: false, sysop: false, mail: user === "OE2WAO" }));
    loadSettings(basis({ host: "h" }));
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(q('[data-hint="old-user"]')).toBeNull();
    aendern(q("#ml-user"), "dl1abc");
    await warten();
    expect(vaultStatus).toHaveBeenLastCalledWith("DL1ABC");
    expect(q('[data-hint="old-user"]')?.textContent).toContain("OE2WAO");
    aendern(q("#ml-user"), "");
    await warten();
    expect(q('[data-hint="old-user"]')).toBeNull();
    unmount(c);
  });

  it("gespeichertes Passwort aus dem Tresor; gesperrter Schlüsselbund ohne Zurücksetzen", async () => {
    vi.mocked(vaultStatus).mockResolvedValueOnce({ login: false, sysop: false, mail: true });
    loadSettings(basis({ host: "h" }));
    const c = mount(MailPanel, { target: ziel });
    await warten();
    expect(q("#ml-pw")).toBeNull();
    expect(q("#ml-pw-remove")).not.toBeNull();
    unmount(c);
    vi.mocked(vaultStatus).mockRejectedValueOnce("Schlüsselbund gesperrt – bitte entsperren");
    const c2 = mount(MailPanel, { target: ziel });
    await warten();
    expect(document.body.textContent).toContain("Schlüsselbund gesperrt");
    expect(q("#ml-vault-reset")).toBeNull();
    unmount(c2);
  });

  it("Verbindung prüfen zeigt Ergebnis oder Fehler", async () => {
    loadSettings(basis({ host: "h" }));
    const c = mount(MailPanel, { target: ziel });
    await warten();
    q<HTMLButtonElement>("#ml-check").click();
    await warten();
    expect(q("#ml-check-result").textContent).toBe("Anmeldung ok, 114 Mails im Postfach.");
    vi.mocked(mailCheckLogin).mockRejectedValueOnce("POP3: -ERR Login failed");
    q<HTMLButtonElement>("#ml-check").click();
    await warten();
    expect(q("#ml-check-result").textContent).toBe("POP3: -ERR Login failed");
    expect(q("#ml-check-result").className).toContain("ml-err");
    unmount(c);
  });

  describe("Funk", () => {
    const funk = (r: Partial<NonNullable<NonNullable<Settings["calls"][number]["mail"]>["radio"]>> = {}) =>
      basis({ radio: { enabled: false, port: 0, box_call: "", via: "", box_type: "openbcm", interval_min: 30, board_titles: 30, ...r } });

    it("Abschnitt Funk mit Schalter; Schalter setzt radio.enabled", async () => {
      loadSettings(funk({ box_call: "OE2XZR-8" }));
      const c = mount(MailPanel, { target: ziel });
      await warten();
      expect(q("#radio")).not.toBeNull();
      expect(q("#radio h3, #radio h2").textContent).toBe("Funk");
      q("#ml-radio-on").click();
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.enabled).toBe(true);
      unmount(c);
    });

    it("Verbinden mit wird groß geschrieben und gespeichert", async () => {
      loadSettings(funk());
      const c = mount(MailPanel, { target: ziel });
      await warten();
      aendern(q("#ml-radio-box"), " oe2xzr-8 ");
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.box_call).toBe("OE2XZR-8");
      unmount(c);
    });

    it("Pfad-Fehler der Prüfung erscheint unter Pfad", async () => {
      loadSettings(funk({ box_call: "OE2XZR-8" }));
      vi.mocked(saveSettings).mockRejectedValueOnce("Rufzeichen nach V fehlt");
      const c = mount(MailPanel, { target: ziel });
      await warten();
      aendern(q("#ml-radio-via"), "OE2XZR, V");
      await warten();
      expect(q('[data-error="via"]').textContent).toContain("Rufzeichen nach V fehlt");
      expect(q("#ml-radio-via").value).toBe("OE2XZR, V");
      // nächste erfolgreiche Eingabe löscht den Fehler
      aendern(q("#ml-radio-via"), "V OE2XGR, OE2XZR");
      await warten();
      expect(q('[data-error="via"]')).toBeNull();
      expect(get(settings)?.calls[0].mail?.radio.via).toBe("V OE2XGR, OE2XZR");
      unmount(c);
    });

    it("Hinweise aus mail_hints stehen unter dem Feld", async () => {
      let cb: (h: string[]) => void = () => {};
      vi.mocked(onMailHints).mockImplementation((f) => {
        cb = f;
        return Promise.resolve(() => {});
      });
      loadSettings(funk({ box_call: "OE2XZR-8" }));
      const c = mount(MailPanel, { target: ziel });
      await warten();
      cb(["OE2XZR ist kein Digi-Kontakt"]);
      await warten();
      expect(q('[data-hint="via"]').textContent).toContain("OE2XZR ist kein Digi-Kontakt");
      unmount(c);
    });

    it("Intervall unter 10 wird 10 mit Hinweis; 0 bleibt", async () => {
      loadSettings(funk());
      const c = mount(MailPanel, { target: ziel });
      await warten();
      aendern(q("#ml-radio-interval"), "5");
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.interval_min).toBe(10);
      expect(q("#ml-radio-interval").value).toBe("10");
      expect(q('[data-hint="radio-interval"]').textContent).toContain("10");
      aendern(q("#ml-radio-interval"), "0");
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.interval_min).toBe(0);
      expect(q('[data-hint="radio-interval"]')).toBeNull();
      unmount(c);
    });

    it("Titel je Rubrik begrenzt auf 10 bis 200", async () => {
      loadSettings(funk());
      const c = mount(MailPanel, { target: ziel });
      await warten();
      aendern(q("#ml-radio-titles"), "3");
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.board_titles).toBe(10);
      aendern(q("#ml-radio-titles"), "999");
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.board_titles).toBe(200);
      unmount(c);
    });

    it("Boxtyp: vier Einträge, keiner gesperrt; Wahl bpq wird gespeichert", async () => {
      loadSettings(funk());
      const c = mount(MailPanel, { target: ziel });
      await warten();
      const sel = q<HTMLSelectElement>("#ml-radio-type");
      const opts = [...sel.options];
      expect(opts.map((o) => o.value)).toEqual(["auto", "openbcm", "bpq", "fbb"]);
      expect(opts.map((o) => o.textContent)).toEqual(["Automatisch", "OpenBCM", "BPQMail", "FBB"]);
      expect(opts.some((o) => o.disabled)).toBe(false);
      aendern(sel, "bpq");
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.box_type).toBe("bpq");
      unmount(c);
    });

    it("Neue Einrichtung belegt den Boxtyp mit auto", () => {
      expect(MAIL_DEFAULTS.radio.box_type).toBe("auto");
    });

    it("Port aus den Einstellungen wählbar", async () => {
      const s = funk();
      s.ports = [
        { id: 1, name: "AXUDP", enabled: true } as never,
        { id: 2, name: "KISS", enabled: true } as never,
      ];
      s.calls[0].profiles[0].ports = [1, 2];
      loadSettings(s);
      const c = mount(MailPanel, { target: ziel });
      await warten();
      const sel = q<HTMLSelectElement>("#ml-radio-port");
      expect([...sel.options].map((o) => o.textContent)).toEqual(["AXUDP", "KISS"]);
      aendern(sel, "2");
      await warten();
      expect(get(settings)?.calls[0].mail?.radio.port).toBe(2);
      unmount(c);
    });

    it("Passwort ruft set_station_secret mit Box-Rufzeichen und Art login", async () => {
      loadSettings(funk({ box_call: "OE2XZR-8" }));
      const c = mount(MailPanel, { target: ziel });
      await warten();
      const pw = q("#ml-radio-pw");
      pw.value = "geheim";
      pw.dispatchEvent(new Event("input", { bubbles: true }));
      await warten();
      q<HTMLButtonElement>("#ml-radio-pw-save").click();
      await warten();
      expect(setStationSecret).toHaveBeenCalledWith("OE2XZR-8", "login", "geheim", "OE2WAO");
      unmount(c);
    });

    it("Anmeldung: Verfahren und Benutzer gehen als radioLogin mit dem Speichern", async () => {
      loadSettings(funk({ box_call: "OE2XZR-8" }));
      const c = mount(MailPanel, { target: ziel });
      await warten();
      expect(stationLogins).toHaveBeenCalledWith("OE2XZR-8");
      expect(vaultStatus).toHaveBeenCalledWith("OE2XZR-8", "OE2WAO");
      aendern(q<HTMLSelectElement>("#ml-radio-method"), "numbers");
      await warten();
      expect(vi.mocked(saveSettings).mock.calls.at(-1)?.[1]).toEqual({ login_method: "numbers", login_user: "", own_call: "OE2WAO" });
      aendern(q("#ml-radio-user"), " oe2wao ");
      await warten();
      expect(vi.mocked(saveSettings).mock.calls.at(-1)?.[1]).toEqual({ login_method: "numbers", login_user: "oe2wao", own_call: "OE2WAO" });
      unmount(c);
    });

    it("Anmeldefelder aus dem Box-Kontakt für das Mail-Rufzeichen; ohne Box-Rufzeichen gesperrt", async () => {
      vi.mocked(stationLogins).mockResolvedValueOnce([
        { call: "OE2XZR-8", own_call: "OE2XKL", login_method: "numbers", login_user: "xkl", login_auto: true },
        { call: "OE2XZR-8", own_call: "OE2WAO", login_method: "password", login_user: "OE2WAO", login_auto: true },
      ]);
      loadSettings(funk({ box_call: "OE2XZR-8" }));
      const c = mount(MailPanel, { target: ziel });
      await warten();
      expect(q<HTMLSelectElement>("#ml-radio-method").value).toBe("password");
      expect(q("#ml-radio-user").value).toBe("OE2WAO");
      unmount(c);
      loadSettings(funk());
      const c2 = mount(MailPanel, { target: ziel });
      await warten();
      expect(q<HTMLSelectElement>("#ml-radio-method").disabled).toBe(true);
      expect(q<HTMLInputElement>("#ml-radio-pw").disabled).toBe(true);
      unmount(c2);
    });

    it("Anmeldefelder bleiben gesperrt, bis das Box-Rufzeichen gespeichert ist", async () => {
      loadSettings(funk());
      let fertig!: () => void;
      vi.mocked(saveSettings).mockImplementationOnce(() => new Promise<void>((res) => (fertig = res)));
      const c = mount(MailPanel, { target: ziel });
      await warten();
      expect(q<HTMLSelectElement>("#ml-radio-method").disabled).toBe(true);
      aendern(q("#ml-radio-box"), "oe2xzr-8");
      await warten();
      expect(q<HTMLSelectElement>("#ml-radio-method").disabled).toBe(true);
      expect(q<HTMLInputElement>("#ml-radio-pw").disabled).toBe(true);
      fertig();
      await warten();
      expect(q<HTMLSelectElement>("#ml-radio-method").disabled).toBe(false);
      unmount(c);
    });

    it("Fehler bei Box-Rufzeichen: Text unter Via, Eingabe zurückgesetzt, Felder bleiben gesperrt", async () => {
      loadSettings(funk());
      vi.mocked(saveSettings).mockRejectedValueOnce("Box ungültig");
      const c = mount(MailPanel, { target: ziel });
      await warten();
      aendern(q("#ml-radio-box"), "xx");
      await warten();
      expect(q('[data-error="via"]').textContent).toContain("Box ungültig");
      expect(q("#ml-radio-box").value).toBe("");
      expect(q<HTMLSelectElement>("#ml-radio-method").disabled).toBe(true);
      unmount(c);
    });

    it("anderer Fehler (Intervall) steht beim Schalter, nicht unter Via; Eingabe zurück; Hinweis weg", async () => {
      loadSettings(funk({ interval_min: 30 }));
      vi.mocked(saveSettings).mockRejectedValueOnce("Speichern nicht möglich");
      const c = mount(MailPanel, { target: ziel });
      await warten();
      aendern(q("#ml-radio-interval"), "5");
      await warten();
      expect(q('[data-error="radio"]').textContent).toContain("Speichern nicht möglich");
      expect(q('[data-error="via"]')).toBeNull();
      expect(q("#ml-radio-interval").value).toBe("30");
      expect(q('[data-hint="radio-interval"]')).toBeNull();
      aendern(q("#ml-radio-interval"), "5");
      await warten();
      expect(q('[data-hint="radio-interval"]')).not.toBeNull();
      aendern(q("#ml-radio-titles"), "50");
      await warten();
      expect(q('[data-hint="radio-interval"]')).toBeNull();
      expect(q('[data-error="radio"]')).toBeNull();
      unmount(c);
    });

    it("Titel-Fehler stellt die Anzeige zurück", async () => {
      loadSettings(funk());
      vi.mocked(saveSettings).mockRejectedValueOnce("x");
      const c = mount(MailPanel, { target: ziel });
      await warten();
      aendern(q("#ml-radio-titles"), "100");
      await warten();
      expect(q("#ml-radio-titles").value).toBe("30");
      unmount(c);
    });

    it("Anker: Abschnitt wird fokussiert und der Anker gelöscht", async () => {
      loadSettings(funk());
      mailAnchor.set("radio");
      const c = mount(MailPanel, { target: ziel });
      await warten();
      expect(document.activeElement).toBe(q("#radio"));
      expect(get(mailAnchor)).toBeNull();
      mailAnchor.set("tcp");
      await warten();
      expect(document.activeElement).toBe(q("#tcp"));
      expect(get(mailAnchor)).toBeNull();
      unmount(c);
    });
  });
});
