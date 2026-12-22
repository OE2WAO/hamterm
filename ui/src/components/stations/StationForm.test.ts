import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveStation: vi.fn(),
  vaultStatus: vi.fn(),
  setStationSecret: vi.fn(),
  revealStationSecret: vi.fn(),
  resetVault: vi.fn(),
  listStations: vi.fn(),
  stationLogins: vi.fn(),
  saveStationLogin: vi.fn(),
  ensurePathContacts: vi.fn(),
}));

import StationForm from "./StationForm.svelte";
import {
  ensurePathContacts,
  resetVault,
  revealStationSecret,
  saveStation,
  saveStationLogin,
  setStationSecret,
  stationLogins,
  vaultStatus,
  type Station,
} from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { applyEvent, notice, resetTerminal, settings, transcripts } from "../../lib/stores";

const st = (call: string, kind: Station["kind"] = "User", extra: Partial<Station> = {}): Station => ({
  call,
  kind,
  name: "",
  qth: "",
  locator: "",
  email: "",
  website: "",
  notes: "",
  preferred_port: null,
  path: "",
  login_user: "",
  login_method: "none",
  login_auto: true,
  ...extra,
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function tippen(el: HTMLInputElement | HTMLTextAreaElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

function waehlen(el: HTMLSelectElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

function abschicken(ziel: HTMLElement) {
  ziel.querySelector("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
}

describe("StationForm: Anmeldung", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | undefined;
  const onsaved = vi.fn();

  async function oeffnen(station: Station | null, extra: Record<string, unknown> = {}) {
    app = mount(StationForm, { target: ziel, props: { station, onsaved, ...extra } });
    await warten();
  }
  const q = <T extends Element>(sel: string) => ziel.querySelector(sel) as T;

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    settings.set({ ports: [], calls: [{ call: "OE2WAO", profiles: [] }] } as never);
    for (const f of [saveStation, vaultStatus, setStationSecret, revealStationSecret, resetVault, stationLogins, saveStationLogin]) vi.mocked(f).mockReset();
    vi.mocked(setStationSecret).mockResolvedValue(undefined);
    vi.mocked(stationLogins).mockResolvedValue([]);
    vi.mocked(saveStationLogin).mockResolvedValue(undefined);
    vi.mocked(vaultStatus).mockResolvedValue({ login: false, sysop: false });
    onsaved.mockReset();
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    app = undefined;
  });

  it("Kontakt: Anmeldung je eigenem Rufzeichen getrennt gespeichert", async () => {
    settings.set({
      ports: [],
      station: { default_profile: 2 },
      calls: [
        { call: "OE2XKL", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] },
        { call: "OE2WAO", profiles: [{ id: 2, label: "", ssids: [0], ports: [] }] },
      ],
    } as never);
    const box = st("OE2XZR-8", "Mailbox");
    vi.mocked(stationLogins).mockResolvedValue([
      { call: "OE2XZR-8", own_call: "OE2WAO", login_user: "wao", login_method: "numbers", login_auto: false },
    ]);
    vi.mocked(vaultStatus).mockImplementation(async (_c, own) => ({ login: own === "OE2WAO", sysop: false }));
    vi.mocked(saveStation).mockResolvedValue(box);
    await oeffnen(box);
    // Eine Zeile je eigenem Rufzeichen, Standard zuerst.
    const zeilen = [...ziel.querySelectorAll<HTMLElement>("[data-login-own]")];
    expect(zeilen.map((z) => z.dataset.loginOwn)).toEqual(["OE2WAO", "OE2XKL"]);
    expect(q<HTMLSelectElement>("#sf-OE2WAO-login-method").value).toBe("numbers");
    expect(q<HTMLInputElement>("#sf-OE2WAO-login-user").value).toBe("wao");
    expect(q("#sf-OE2WAO-login-pw")).toBeNull();
    expect(zeilen[0].querySelector("[data-login-none]")).toBeNull();
    expect(zeilen[1].querySelector("[data-login-none]")?.textContent).toBe("keine Anmeldung");
    expect(vaultStatus).toHaveBeenCalledWith("OE2XZR-8", "OE2XKL");
    waehlen(q("#sf-OE2XKL-login-method"), "password");
    tippen(q("#sf-OE2XKL-login-user"), " xkl ");
    tippen(q("#sf-OE2XKL-login-pw"), "geheim");
    await warten();
    expect(zeilen[1].querySelector("[data-login-none]")).toBeNull();
    abschicken(ziel);
    await warten();
    expect(saveStationLogin).toHaveBeenCalledTimes(1);
    expect(saveStationLogin).toHaveBeenCalledWith({
      call: "OE2XZR-8",
      own_call: "OE2XKL",
      login_user: "xkl",
      login_method: "password",
      login_auto: true,
    });
    expect(setStationSecret).toHaveBeenCalledTimes(1);
    expect(setStationSecret).toHaveBeenCalledWith("OE2XZR-8", "login", "geheim", "OE2XKL");
    // Die Station selbst trägt keine Anmeldedaten mehr.
    expect(vi.mocked(saveStation).mock.calls[0][0]).toMatchObject({ login_user: "", login_method: "none", login_auto: true });
    expect(onsaved).toHaveBeenCalled();
    unmount(app!);
  });

  it("Anmeldeabschnitt nur bei Mailbox oder Digi", async () => {
    await oeffnen(null);
    expect(q("#sf-OE2WAO-login-method")).toBeNull();
    waehlen(q("#sf-kind"), "Mailbox");
    await warten();
    expect(q("#sf-OE2WAO-login-method")).not.toBeNull();
    waehlen(q("#sf-kind"), "Digi");
    await warten();
    expect(q("#sf-OE2WAO-login-method")).not.toBeNull();
    waehlen(q("#sf-kind"), "User");
    await warten();
    expect(q("#sf-OE2WAO-login-method")).toBeNull();
    unmount(app!);
  });

  it("Speichern sendet neues Passwort erst nach der Station", async () => {
    const reihenfolge: string[] = [];
    vi.mocked(saveStation).mockImplementation(async (s) => {
      reihenfolge.push("save");
      return s;
    });
    vi.mocked(setStationSecret).mockImplementation(async (c, k, v) => {
      reihenfolge.push(`secret:${c}:${k}:${v}`);
    });
    await oeffnen(null);
    tippen(q("#sf-call"), "oe2xzr-8");
    waehlen(q("#sf-kind"), "Mailbox");
    await warten();
    waehlen(q("#sf-OE2WAO-login-method"), "numbers");
    tippen(q("#sf-OE2WAO-login-pw"), "geheim");
    abschicken(ziel);
    await warten();
    expect(reihenfolge).toEqual(["save", "secret:OE2XZR-8:login:geheim"]);
    expect(saveStationLogin).toHaveBeenCalledWith({
      call: "OE2XZR-8",
      own_call: "OE2WAO",
      login_user: "",
      login_method: "numbers",
      login_auto: true,
    });
    expect(onsaved).toHaveBeenCalled();
    unmount(app!);
  });

  it("unveränderte Passwörter werden nicht gesendet", async () => {
    const box = st("OE2XZR-8", "Mailbox", { login_method: "numbers" });
    vi.mocked(vaultStatus).mockResolvedValue({ login: true, sysop: true });
    vi.mocked(saveStation).mockResolvedValue(box);
    await oeffnen(box);
    expect(q("#sf-OE2WAO-login-pw")).toBeNull();
    abschicken(ziel);
    await warten();
    expect(saveStation).toHaveBeenCalled();
    expect(setStationSecret).not.toHaveBeenCalled();
    expect(saveStationLogin).not.toHaveBeenCalled();
    unmount(app!);
  });

  it("Entfernen löscht das Passwort beim Speichern", async () => {
    const box = st("OE2XZR-8", "Mailbox", { login_method: "numbers" });
    vi.mocked(vaultStatus).mockResolvedValue({ login: true, sysop: true });
    vi.mocked(saveStation).mockResolvedValue(box);
    await oeffnen(box);
    q<HTMLButtonElement>("#sf-OE2WAO-sysop-remove").click();
    await warten();
    abschicken(ziel);
    await warten();
    expect(setStationSecret).toHaveBeenCalledTimes(1);
    expect(setStationSecret).toHaveBeenCalledWith("OE2XZR-8", "sysop", null, "OE2WAO");
    unmount(app!);
  });

  it("Ändern ersetzt das gespeicherte Passwort", async () => {
    const box = st("OE2XZR-8", "Mailbox", { login_method: "password" });
    vi.mocked(vaultStatus).mockResolvedValue({ login: true, sysop: false });
    vi.mocked(saveStation).mockResolvedValue(box);
    await oeffnen(box);
    q<HTMLButtonElement>("#sf-OE2WAO-login-edit").click();
    await warten();
    tippen(q("#sf-OE2WAO-login-pw"), "neu");
    abschicken(ziel);
    await warten();
    expect(setStationSecret).toHaveBeenCalledWith("OE2XZR-8", "login", "neu", "OE2WAO");
    unmount(app!);
  });

  it("Auge zeigt den gespeicherten Wert", async () => {
    const box = st("OE2XZR-8", "Mailbox", { login_method: "numbers" });
    vi.mocked(vaultStatus).mockResolvedValue({ login: true, sysop: false });
    vi.mocked(revealStationSecret).mockResolvedValue("abc123");
    await oeffnen(box);
    q<HTMLButtonElement>("#sf-OE2WAO-login-eye").click();
    await warten();
    expect(revealStationSecret).toHaveBeenCalledWith("OE2XZR-8", "login", "OE2WAO");
    expect(ziel.textContent).toContain("abc123");
    unmount(app!);
  });

  it("Meldung bei Fehler im Tresor, Eintrag bleibt gespeichert", async () => {
    vi.mocked(saveStation).mockImplementation(async (s) => s);
    vi.mocked(setStationSecret).mockRejectedValue("Tresor kaputt");
    await oeffnen(null);
    tippen(q("#sf-call"), "OE2XZR-8");
    waehlen(q("#sf-kind"), "Mailbox");
    await warten();
    tippen(q("#sf-OE2WAO-login-pw"), "x");
    abschicken(ziel);
    await warten();
    expect(saveStation).toHaveBeenCalledTimes(1);
    expect(ziel.querySelector("[role=alert]")?.textContent).toContain("Tresor kaputt");
    expect(onsaved).not.toHaveBeenCalled();
    unmount(app!);
  });

  it("unlesbarer Tresor zeigt Meldung und Zurücksetzen mit Bestätigung", async () => {
    const box = st("OE2XZR-8", "Mailbox");
    vi.mocked(vaultStatus).mockRejectedValueOnce("Passwortspeicher nicht lesbar");
    vi.mocked(resetVault).mockResolvedValue(undefined);
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(false);
    await oeffnen(box);
    expect(ziel.textContent).toContain("Passwortspeicher nicht lesbar");
    const knopf = q<HTMLButtonElement>("#sf-vault-reset");
    knopf.click();
    await warten();
    expect(resetVault).not.toHaveBeenCalled();
    confirmSpy.mockReturnValue(true);
    q<HTMLButtonElement>("#sf-vault-reset").click();
    await warten();
    expect(resetVault).toHaveBeenCalledTimes(1);
    confirmSpy.mockRestore();
    unmount(app!);
  });

  it("Wechsel von Nutzer zu Mailbox lädt den Speicherstand", async () => {
    const eintrag = st("OE2XZR-8", "User");
    vi.mocked(vaultStatus).mockResolvedValue({ login: true, sysop: false });
    await oeffnen(eintrag);
    expect(vaultStatus).not.toHaveBeenCalled();
    waehlen(q("#sf-kind"), "Mailbox");
    await warten();
    expect(vaultStatus).toHaveBeenCalledWith("OE2XZR-8", "OE2WAO");
    expect(q("#sf-OE2WAO-login-pw")).toBeNull();
    expect(ziel.textContent).toContain("gespeichert");
    // Nur einmal laden.
    waehlen(q("#sf-kind"), "User");
    await warten();
    waehlen(q("#sf-kind"), "Digi");
    await warten();
    expect(vaultStatus).toHaveBeenCalledTimes(1);
    unmount(app!);
  });

  it("Wechsel zu Mailbox zeigt unlesbaren Tresor", async () => {
    vi.mocked(vaultStatus).mockRejectedValueOnce("Passwortspeicher nicht lesbar");
    await oeffnen(st("OE2XZR-8", "User"));
    waehlen(q("#sf-kind"), "Mailbox");
    await warten();
    expect(ziel.textContent).toContain("Passwortspeicher nicht lesbar");
    expect(q("#sf-vault-reset")).not.toBeNull();
    unmount(app!);
  });

  it("spät geladener Speicherstand überschreibt keine Eingabe", async () => {
    let fertig: (v: { login: boolean; sysop: boolean }) => void = () => {};
    vi.mocked(vaultStatus).mockReturnValue(new Promise((r) => (fertig = r)));
    await oeffnen(st("OE2XZR-8", "User"));
    waehlen(q("#sf-kind"), "Mailbox");
    await warten();
    tippen(q("#sf-OE2WAO-login-pw"), "neu");
    fertig({ login: true, sysop: true });
    await warten();
    expect(q<HTMLInputElement>("#sf-OE2WAO-login-pw").value).toBe("neu");
    expect(q("#sf-OE2WAO-sysop-pw")).toBeNull();
    unmount(app!);
  });

  it("vorübergehender Lesefehler bietet kein Zurücksetzen an", async () => {
    vi.mocked(vaultStatus).mockRejectedValueOnce(
      "Passwortspeicher vorübergehend nicht lesbar (Datei gesperrt oder nicht erreichbar). Bitte später erneut versuchen.",
    );
    await oeffnen(st("OE2XZR-8", "Mailbox"));
    expect(ziel.textContent).toContain("vorübergehend");
    expect(q("#sf-vault-reset")).toBeNull();
    unmount(app!);
  });

  it("gesperrter Schlüsselbund bietet kein Zurücksetzen an", async () => {
    vi.mocked(vaultStatus).mockRejectedValueOnce(
      "Schlüsselbund gesperrt oder nicht erreichbar. Bitte entsperren und erneut versuchen.",
    );
    await oeffnen(st("OE2XZR-8", "Mailbox"));
    expect(ziel.textContent).toContain("Schlüsselbund gesperrt");
    expect(q("#sf-vault-reset")).toBeNull();
    unmount(app!);
  });

  it("nur Tresor gescheitert: nächstes Speichern nutzt das neue Rufzeichen", async () => {
    const box = st("OE2XZR-8", "Mailbox", { login_method: "numbers" });
    vi.mocked(saveStation).mockRejectedValueOnce("Eintrag gespeichert, aber Passwörter: Passwortspeicher nicht schreibbar");
    await oeffnen(box);
    tippen(q("#sf-call"), "OE2XZR-9");
    abschicken(ziel);
    await warten();
    expect(ziel.querySelector("[role=alert]")?.textContent).toContain("Passwörter");
    expect(vi.mocked(saveStation).mock.calls[0][1]).toBe("OE2XZR-8");
    vi.mocked(saveStation).mockImplementation(async (s) => s);
    abschicken(ziel);
    await warten();
    expect(vi.mocked(saveStation).mock.calls[1][1]).toBe("OE2XZR-9");
    expect(onsaved).toHaveBeenCalled();
    unmount(app!);
  });

  it("nur Tresor gescheitert: Speicherstand des neuen Rufzeichens wird neu geladen", async () => {
    const box = st("OE2XZR-8", "Mailbox", { login_method: "numbers" });
    vi.mocked(vaultStatus).mockResolvedValueOnce({ login: true, sysop: true });
    vi.mocked(vaultStatus).mockResolvedValueOnce({ login: false, sysop: false });
    vi.mocked(saveStation).mockRejectedValueOnce("Eintrag gespeichert, aber Passwörter: Passwortspeicher nicht schreibbar");
    await oeffnen(box);
    expect(q("#sf-OE2WAO-login-pw")).toBeNull();
    q<HTMLButtonElement>("#sf-OE2WAO-sysop-edit").click();
    await warten();
    tippen(q("#sf-OE2WAO-sysop-pw"), "neu");
    tippen(q("#sf-call"), "OE2XZR-9");
    abschicken(ziel);
    await warten();
    expect(vaultStatus).toHaveBeenLastCalledWith("OE2XZR-9", "OE2WAO");
    // Unter dem neuen Rufzeichen ist nichts gespeichert; die Eingabe bleibt.
    expect(q("#sf-OE2WAO-login-pw")).not.toBeNull();
    expect(q<HTMLInputElement>("#sf-OE2WAO-sysop-pw").value).toBe("neu");
    unmount(app!);
  });

  it("angezeigter Klartext verschwindet nach dem Speichern", async () => {
    const box = st("OE2XZR-8", "Mailbox", { login_method: "numbers" });
    vi.mocked(vaultStatus).mockResolvedValue({ login: true, sysop: true });
    vi.mocked(revealStationSecret).mockResolvedValue("abc123");
    vi.mocked(saveStation).mockResolvedValue(box);
    await oeffnen(box);
    q<HTMLButtonElement>("#sf-OE2WAO-login-eye").click();
    await warten();
    expect(ziel.textContent).toContain("abc123");
    q<HTMLButtonElement>("#sf-OE2WAO-sysop-edit").click();
    await warten();
    tippen(q("#sf-OE2WAO-sysop-pw"), "neu");
    abschicken(ziel);
    await warten();
    expect(setStationSecret).toHaveBeenCalledWith("OE2XZR-8", "sysop", "neu", "OE2WAO");
    expect(ziel.textContent).not.toContain("abc123");
    unmount(app!);
  });

  it("Vorlage übernimmt keine Anmeldedaten", async () => {
    const vorlage = st("OE2XZR", "Digi", { login_method: "password", login_user: "mike" });
    await oeffnen(null, { template: vorlage, initialCall: "OE2XZR-1" });
    expect(vaultStatus).not.toHaveBeenCalled();
    expect(q<HTMLSelectElement>("#sf-OE2WAO-login-method").value).toBe("none");
    expect(q<HTMLInputElement>("#sf-OE2WAO-login-user").value).toBe("");
    unmount(app!);
  });
});

describe("Anmelde-Ereignisse", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
  });

  it("LoginAnswered und LoginFailed ergeben Systemzeilen", () => {
    applyEvent({ type: "SessionOpened", id: 1, local: "OE2WAO-1", remote: "OE2XZR-8", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    applyEvent({ type: "LoginAnswered", id: 1, call: "OE2XZR-8", sysop: false });
    applyEvent({ type: "LoginAnswered", id: 1, call: "OE2XZR-8", sysop: true });
    applyEvent({ type: "LoginFailed", id: 1, call: "OE2XZR-8", sysop: false, reason: "kein Passwort" });
    applyEvent({ type: "LoginFailed", id: 1, call: "OE2XZR-8", sysop: true, reason: "kein Passwort" });
    const sys = get(transcripts)[1].filter((e) => e.k === "sys").slice(-4) as { key: string; vars?: Record<string, string>; warn?: boolean }[];
    expect(sys.map((s) => s.key)).toEqual(["sys_login_ok", "sys_login_sysop_ok", "sys_login_failed", "sys_login_sysop_failed"]);
    expect(sys[0].vars).toEqual({ call: "OE2XZR-8" });
    expect(sys[2].vars).toEqual({ call: "OE2XZR-8", reason: "kein Passwort" });
    expect(sys[2].warn).toBe(true);
    expect(sys[3].warn).toBe(true);
  });
});

describe("StationForm: Pfad", () => {
  let ziel: HTMLElement;
  const onsaved = vi.fn();

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    settings.set({ ports: [], calls: [{ call: "OE2WAO", profiles: [] }] } as never);
    for (const f of [saveStation, vaultStatus, stationLogins, ensurePathContacts]) vi.mocked(f).mockReset();
    vi.mocked(stationLogins).mockResolvedValue([]);
    vi.mocked(vaultStatus).mockResolvedValue({ login: false, sysop: false });
    notice.set(null);
    onsaved.mockReset();
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("zeigt den gespeicherten Pfad, speichert ihn und legt Knoten an", async () => {
    const box = st("OE2XZR-8", "Mailbox", { path: "OE2XGR" });
    vi.mocked(saveStation).mockImplementation(async (s) => ({ ...s, path: "V DB0ABC, OE2XGR, OE2XZR" }));
    vi.mocked(ensurePathContacts).mockResolvedValue([{ call: "OE2XZR", kind: "Mailbox" }]);
    const app = mount(StationForm, { target: ziel, props: { station: box, onsaved } });
    await warten();
    const feld = ziel.querySelector("#sf-path") as HTMLInputElement;
    expect(feld.value).toBe("OE2XGR");
    expect(ziel.textContent).toContain("Pfad");
    expect(ziel.textContent).toContain("V vor einem Rufzeichen = Digipeater");
    tippen(feld, " v db0abc oe2xgr oe2xzr ");
    abschicken(ziel);
    await warten();
    expect(vi.mocked(saveStation).mock.calls[0][0].path).toBe("v db0abc oe2xgr oe2xzr");
    expect(ensurePathContacts).toHaveBeenCalledWith("OE2XZR-8", "V DB0ABC, OE2XGR, OE2XZR");
    expect(get(notice)).toEqual({ key: "sf_path_note", vars: { calls: "OE2XZR" } });
    expect(onsaved).toHaveBeenCalled();
    unmount(app);
  });

  it("ungültiger Pfad: Fehlermeldung, nichts angelegt", async () => {
    vi.mocked(saveStation).mockRejectedValue("Rufzeichen nach V fehlt");
    const app = mount(StationForm, { target: ziel, props: { station: st("OE2XZR-8", "Mailbox"), onsaved } });
    await warten();
    tippen(ziel.querySelector("#sf-path") as HTMLInputElement, "OE2XGR, V");
    abschicken(ziel);
    await warten();
    expect(ziel.querySelector("[role=alert]")?.textContent).toBe("Rufzeichen nach V fehlt");
    expect(ensurePathContacts).not.toHaveBeenCalled();
    expect(onsaved).not.toHaveBeenCalled();
    unmount(app);
  });

  it("ohne Pfad: keine Knoten anlegen", async () => {
    vi.mocked(saveStation).mockImplementation(async (s) => s);
    const app = mount(StationForm, { target: ziel, props: { station: st("OE5DXL"), onsaved } });
    await warten();
    abschicken(ziel);
    await warten();
    expect(ensurePathContacts).not.toHaveBeenCalled();
    expect(onsaved).toHaveBeenCalled();
    unmount(app);
  });
});
