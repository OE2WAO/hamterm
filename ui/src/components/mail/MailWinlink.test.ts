// Winlink-Konto in MAIL: Ordnergruppen, Abgleich, Schreiben über Winlink, Antworten, Leser.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  renderTextPreview: vi.fn(() => Promise.resolve({ text: "Gruß Mike", unknown: [] })),
  mailList: vi.fn(() => Promise.resolve([])),
  mailGet: vi.fn(),
  mailMarkRead: vi.fn(() => Promise.resolve()),
  mailMarkAllRead: vi.fn(() => Promise.resolve(2)),
  mailHeaders: vi.fn(() => Promise.resolve("")),
  mailLastDist: vi.fn(() => Promise.resolve("")),
  mailDelete: vi.fn(() => Promise.resolve()),
  mailQueue: vi.fn(() => Promise.resolve(7)),
  mailUpdateOutbox: vi.fn(() => Promise.resolve()),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  mailStatus: vi.fn(() => new Promise(() => {})),
  mailGaps: vi.fn(() => Promise.resolve([])),
  mailEncryptTarget: vi.fn(() => Promise.resolve({ target: null, blocked: "no_key" })),
  groupKeys: vi.fn(() => Promise.resolve([])),
  sevenplusCheck: vi.fn(() => Promise.resolve(null)),
  stationInfo: vi.fn(() => Promise.reject("x")),
  saveSettings: vi.fn(() => Promise.resolve()),
  mailFilesInfo: vi.fn((paths: string[]) =>
    Promise.resolve(paths.map((p) => ({ path: p, name: p.split("/").pop() ?? p, size: p.includes("gross") ? 200 * 1024 : 2048 }))),
  ),
  winlinkStatus: vi.fn(() => new Promise(() => {})),
  onWinlinkEvent: vi.fn(() => Promise.resolve(() => {})),
  winlinkSyncNow: vi.fn(() => Promise.resolve()),
  winlinkAbort: vi.fn(() => Promise.resolve()),
  winlinkQueue: vi.fn(() => Promise.resolve(9)),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import MailView from "./MailView.svelte";
import { open as dialogOpen } from "@tauri-apps/plugin-dialog";
import { mailEncryptTarget, mailGet, mailList, mailMarkAllRead, mailQueue, mailSyncNow, winlinkAbort, winlinkQueue, winlinkStatus, winlinkSyncNow, type MailMessage, type MailStatus, type RouteStatus, type WinlinkStatus } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { closeDraft, composeRequest, emptyDraft, mailState, startDraft, resetMailViewMemory, setWinlinkState, winlinkStates } from "../../lib/mail";
import { notice, settings, view } from "../../lib/stores";

const mail = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 1,
  own_call: "OE2WAO",
  account: "winlink",
  folder: "inbox",
  board: "",
  remote_id: "ABCDEFGHIJKL",
  article_no: null,
  from_addr: "x.y@example.org",
  to_addr: "OE2WAO",
  subject: "Hallo aus dem Netz",
  date_ms: Date.UTC(2026, 11, 12, 12, 0),
  size: 10,
  lines: 1,
  body: null,
  unread: false,
  delete_pending: false,
  gone: false,
  error: null,
  created_ms: 0,
  held: false,
  has_raw: false,
  ...over,
});

const status = (over: Partial<MailStatus> = {}): MailStatus => ({
  running: false,
  last_ok_ms: null,
  last_report: null,
  counts: { inbox_unread: 2, outbox: 1, boards: [["OEVSV", 4]] },
  enabled: true,
  has_password: true,
  note: null,
  ...over,
});

const wl = (over: Partial<WinlinkStatus> = {}): WinlinkStatus => ({
  account: "winlink",
  call: "OE2WAO",
  running: false,
  enabled: true,
  has_password: true,
  last_ok_ms: null,
  last_report: null,
  counts: { inbox_unread: 3, outbox: 1, boards: [] },
  note: null,
  next_ms: null,
  routes: { telnet: { configured: false, enabled: false, state: "idle" as const, detail: null }, packet: { configured: false, enabled: false, state: "idle" as const, detail: null }, modem: { configured: false, enabled: false, state: "idle" as const, detail: null } },
  packet_session: null,
  packet_gateway: "",
  modem_gateway: "",
  checking: false,
  last_check: null,
  ...over,
});

function einstellungen(winlink: boolean | null, host = "prbox.oe2xzr.hamnet.radio", emergency = true) {
  settings.set({
    station: { default_profile: 1 },
    calls: [
      {
        call: "OE2WAO",
        mail: { host, user: "", pop3_port: 8110, smtp_port: 8025, nntp_port: 8119, home_bbs: "", interval_min: 15, charset: "latin1" },
        ...(winlink === null ? {} : { winlink: { enabled: winlink, call: "", host: "cms.winlink.org", port: 8772, interval_min: 0 } }),
        profiles: [{ id: 1, label: "", ssids: [1], ports: [] }],
      },
    ],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
    texts: { mail_signature: { enabled: true, text: "Gruß Mike" } },
    advanced: { emergency: { enabled: emergency, legal_ack_at: 1 } },
  } as never);
}

async function warten() {
  for (let i = 0; i < 8; i++) {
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

const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T | null;
/** Postfach in der Auswahl „Postfach“ wählen (Schlüssel `RUFZEICHEN|konto`). */
const postfach = (key: string) => waehlen(q<HTMLSelectElement>("select[data-mailbox]")!, key);
const optionen = () => [...document.querySelectorAll<HTMLOptionElement>("select[data-mailbox] option")].map((o) => o.value);
const klick = (sel: string) => (q<HTMLButtonElement>(sel) as HTMLButtonElement).click();
const absenden = () => (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));

describe("MAIL: Konto Winlink", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    einstellungen(true);
    mailState.set(status());
    winlinkStates.set({});
    notice.set(null);
    view.set("mail");
    closeDraft();
    resetMailViewMemory();
    composeRequest.set(null);
    vi.clearAllMocks();
    vi.mocked(mailList).mockImplementation(() => Promise.resolve([]));
    vi.mocked(winlinkQueue).mockImplementation(() => Promise.resolve(9));
  });

  function einhaengen() {
    const target = document.body.appendChild(document.createElement("div"));
    return mount(MailView, { target });
  }

  it("Postfächer „PR-Box“ und „Winlink“; Winlink nur, wenn eingerichtet oder Mails da", async () => {
    einstellungen(false);
    let c = einhaengen();
    await warten();
    expect(q("[data-mailbox-fixed]")?.textContent).toContain("PR-Box");
    expect(q("select[data-mailbox]")).toBeNull();
    expect(q("[data-wl-folder]")).toBeNull();
    // Ausgeschaltet, aber Winlink-Mails vorhanden: Postfach bleibt wählbar.
    setWinlinkState(wl({ enabled: false, counts: { inbox_unread: 0, outbox: 1, boards: [] } }));
    await warten();
    expect(optionen()).toEqual(["OE2WAO|prbox", "OE2WAO|winlink"]);
    unmount(c);
    document.body.innerHTML = "";
    winlinkStates.set({});
    einstellungen(true);
    c = einhaengen();
    await warten();
    expect(optionen()).toEqual(["OE2WAO|prbox", "OE2WAO|winlink"]);
    postfach("OE2WAO|winlink");
    await warten();
    expect(document.querySelectorAll("[data-wl-folder]").length).toBe(4);
    setWinlinkState(wl());
    await warten();
    expect(q('[data-wl-folder="inbox"] .badge')?.textContent).toBe("3");
    expect(q('[data-wl-folder="outbox"] .n')?.textContent).toBe("1");
    unmount(c);
  });

  it("Wege-Knöpfe Telnet und Packet im Winlink-Konto; PR-Box behält TCP und Funk", async () => {
    const c = einhaengen();
    await warten();
    const prbox = q(".folders .routes")!;
    expect(prbox.querySelector('[data-route="tcp"]')).not.toBeNull();
    expect(prbox.querySelector('[data-route="radio"]')).not.toBeNull();
    expect(prbox.querySelector('[data-route="telnet"]')).toBeNull();
    postfach("OE2WAO|winlink");
    await warten();
    const wlWege = q(".folders .routes")!;
    expect(wlWege.querySelector('[data-route="telnet"]')).not.toBeNull();
    expect(wlWege.querySelector('[data-route="packet"]')).not.toBeNull();
    expect(wlWege.querySelector('[data-route="tcp"]')).toBeNull();
    (wlWege.querySelector('[data-route="packet"]') as HTMLButtonElement).click();
    await warten();
    expect(q('[role="menuitem"][data-action="settings"]')).not.toBeNull();
    unmount(c);
  });

  it("Telnet im Wege-Menü aus- und wieder einschalten (wie „Telnet nutzen“ in OPTIONEN)", async () => {
    const idle: RouteStatus = { configured: true, enabled: true, state: "idle", detail: null };
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    setWinlinkState(wl({ routes: { telnet: idle, packet: idle, modem: idle } }));
    await warten();
    klick('.folders .routes [data-route="telnet"]');
    await warten();
    const schalter = q('[role="menuitem"][data-action="toggle"]');
    expect(schalter?.textContent).toContain("Ausschalten");
    (schalter as HTMLButtonElement).click();
    await warten();
    const w = () => (get(settings) as unknown as { calls: { winlink: { telnet_enabled?: boolean; enabled: boolean } }[] }).calls[0].winlink;
    expect(w().telnet_enabled).toBe(false);
    expect(w().enabled).toBe(true);
    // Anzeige sofort „aus“, obwohl der letzte Backend-Stand noch „an“ sagt; Stand wird neu geholt.
    expect(q('.folders .routes [data-route="telnet"]')!.className).toContain("route-off");
    expect(winlinkStatus).toHaveBeenLastCalledWith("OE2WAO");
    klick('.folders .routes [data-route="telnet"]');
    await warten();
    expect(q('[role="menuitem"][data-action="toggle"]')?.textContent).toContain("Einschalten");
    klick('[role="menuitem"][data-action="toggle"]');
    await warten();
    expect(w().telnet_enabled).toBe(true);
    expect(q('.folders .routes [data-route="telnet"]')!.className).toContain("route-idle");
    unmount(c);
  });

  it("laufender Abgleich über Packet: Abbrechen in der Abgleichzeile", async () => {
    const lauf: RouteStatus = { configured: true, enabled: true, state: "running", detail: null };
    const idle: RouteStatus = { configured: true, enabled: true, state: "idle", detail: null };
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    expect(q('[data-action="wl-abort"]')).toBeNull();
    setWinlinkState(wl({ running: true, routes: { telnet: idle, packet: lauf, modem: idle }, packet_session: 5, packet_gateway: "OE2XZR-11" }));
    await warten();
    klick('[data-action="wl-abort"]');
    expect(winlinkAbort).toHaveBeenCalledWith("OE2WAO");
    // Über Telnet: kein Abbrechen (nur über Packet wirksam).
    setWinlinkState(wl({ running: true, routes: { telnet: { ...idle, state: "running" }, packet: idle, modem: idle } }));
    await warten();
    expect(q('[data-action="wl-abort"]')).toBeNull();
    // Über das Funkmodem wie über Packet.
    setWinlinkState(wl({ running: true, routes: { telnet: idle, packet: idle, modem: lauf }, packet_session: 5 }));
    await warten();
    expect(q('[data-action="wl-abort"]')).not.toBeNull();
    // In der PR-Box nie.
    setWinlinkState(wl({ running: true, routes: { telnet: idle, packet: lauf, modem: idle }, packet_session: 5 }));
    postfach("OE2WAO|prbox");
    await warten();
    expect(q('[data-action="wl-abort"]')).toBeNull();
    unmount(c);
  });

  it("nur Winlink eingerichtet (keine PR-Box): MAIL zeigt gleich das Winlink-Konto", async () => {
    einstellungen(true, "");
    const c = einhaengen();
    await warten();
    expect(q("[data-mail-not-setup]")).toBeNull();
    expect(q("[data-folder]")).toBeNull();
    expect(q("[data-mailbox-fixed]")?.textContent).toContain("Winlink");
    expect(q('[data-wl-folder="inbox"]')?.getAttribute("aria-current")).toBe("true");
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "inbox", "", "", "winlink");
    unmount(c);
  });

  it("Winlink-Ordner lädt mit account winlink; Abgleich-Knopf und alle gelesen wirken auf Winlink", async () => {
    setWinlinkState(wl({ last_ok_ms: new Date().setHours(21, 5, 0, 0) }));
    const c = einhaengen();
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "inbox", "", "");
    postfach("OE2WAO|winlink");
    await warten();
    klick('[data-wl-folder="sent"]');
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "sent", "", "", "winlink");
    expect(q('[data-wl-folder="sent"]')?.getAttribute("aria-current")).toBe("true");
    expect(q('[data-folder="sent"]')).toBeNull();
    klick('[data-wl-folder="inbox"]');
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "inbox", "", "", "winlink");
    expect(q(".syncbar .txt")?.textContent).toContain("21:05");
    klick('[data-action="sync"]');
    expect(winlinkSyncNow).toHaveBeenCalledWith("OE2WAO");
    expect(mailSyncNow).not.toHaveBeenCalled();
    klick('[data-action="all-read"]');
    await warten();
    expect(mailMarkAllRead).toHaveBeenCalledWith("OE2WAO", "inbox", "", "winlink");
    // Kein 7plus-Senden im Winlink-Konto.
    expect(q('[data-action="send-7plus"]')).toBeNull();
    // Fehler des Winlink-Laufs in der Abgleichzeile.
    setWinlinkState(wl({ last_report: { sent: 0, received: 0, rejected: 0, error: "Winlink-Anmeldung abgelehnt", tx_bytes: 0, rx_bytes: 0, finished_ms: 1, duration_ms: 1 } }));
    await warten();
    expect(q('[data-testid="sync-error"]')?.textContent).toBe("Winlink-Anmeldung abgelehnt");
    // Zurück zur PR-Box: bisheriger Weg.
    postfach("OE2WAO|prbox");
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "inbox", "", "");
    klick('[data-action="sync"]');
    expect(mailSyncNow).toHaveBeenCalledWith("OE2WAO");
    unmount(c);
  });

  it("Schreiben: „Senden über“ vorbelegt mit gewähltem Konto; Winlink → winlinkQueue, kein Verschlüsseln-Schalter, Text-Signatur wie bei PR-Box", async () => {
    einstellungen(true, "prbox.oe2xzr.hamnet.radio", true);
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("prbox");
    expect(q("#mc-encrypt")).not.toBeNull();
    expect(q("#mc-signature")).not.toBeNull();
    klick('[data-action="discard"]');
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick('[data-action="compose"]');
    await warten();
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("winlink");
    expect(q("#mc-encrypt")).toBeNull();
    // Text-Signatur (Optionen → Texte) gilt auch bei Winlink; nur Verschlüsseln fehlt.
    expect(q("#mc-signature")).not.toBeNull();
    tippen(q<HTMLInputElement>("#mc-to")!, " OE1ABC, x.y@example.org ");
    tippen(q<HTMLInputElement>("#mc-subject")!, " Grüße ");
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Hallo\n\n");
    await warten();
    absenden();
    await warten();
    expect(winlinkQueue).toHaveBeenCalledWith("OE2WAO", ["OE1ABC", "x.y@example.org"], [], "Grüße", "Hallo\n\n-- \nGruß Mike", []);
    expect(mailQueue).not.toHaveBeenCalled();
    expect(q("form.compose")).toBeNull();
    expect(get(notice)?.key).toBe("mail_wl_queued");
    unmount(c);
  });

  it("Schreiben: Konto umschalten; PR-Box geht den bisherigen Weg", async () => {
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick('[data-action="compose"]');
    await warten();
    waehlen(q<HTMLSelectElement>("#mc-account")!, "prbox");
    tippen(q<HTMLInputElement>("#mc-to")!, "oe2xzr");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Hallo");
    await warten();
    absenden();
    await warten();
    // PR-Box wie bisher, mit Signatur.
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "oe2xzr", "Hallo", "\n\n-- \nGruß Mike");
    expect(winlinkQueue).not.toHaveBeenCalled();
    unmount(c);
  });

  it("ungültige Winlink-Adresse und zu langer Betreff sperren Senden mit Hinweis", async () => {
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC, x@y");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Test");
    await warten();
    expect(q('[data-hint="wl-addr"]')?.textContent).toContain("x@y");
    expect(q<HTMLButtonElement>('form.compose button[type="submit"]')?.disabled).toBe(true);
    absenden();
    await warten();
    expect(winlinkQueue).not.toHaveBeenCalled();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC");
    tippen(q<HTMLInputElement>("#mc-subject")!, "s".repeat(129));
    await warten();
    expect(q('[data-hint="wl-addr"]')).toBeNull();
    expect(q('[data-hint="wl-subject"]')?.textContent).toContain("128");
    expect(q<HTMLButtonElement>('form.compose button[type="submit"]')?.disabled).toBe(true);
    absenden();
    await warten();
    expect(winlinkQueue).not.toHaveBeenCalled();
    tippen(q<HTMLInputElement>("#mc-subject")!, "s".repeat(128));
    await warten();
    expect(q('[data-hint="wl-subject"]')).toBeNull();
    absenden();
    await warten();
    expect(winlinkQueue).toHaveBeenCalledWith("OE2WAO", ["OE1ABC"], [], "s".repeat(128), "\n\n-- \nGruß Mike", []);
    unmount(c);
  });

  it("Anhang über der Winlink-Grenze: Hinweis, Senden möglich", async () => {
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick('[data-action="compose"]');
    await warten();
    vi.mocked(dialogOpen).mockResolvedValueOnce(["C:/x/gross.zip"]);
    klick('[data-action="attach"]');
    await warten();
    expect(q('[data-hint="wl-att-large"]')).not.toBeNull();
    expect(q('[data-hint="att-large"]')).toBeNull();
    tippen(q<HTMLInputElement>("#mc-to")!, "x@y.at");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Datei");
    await warten();
    expect(q<HTMLButtonElement>('form.compose button[type="submit"]')?.disabled).toBe(false);
    absenden();
    await warten();
    expect(winlinkQueue).toHaveBeenCalledWith("OE2WAO", ["x@y.at"], [], "Datei", "\n\n-- \nGruß Mike", ["C:/x/gross.zip"]);
    unmount(c);
  });

  it("„Inhalt schützen“ gesetzt: Winlink nicht wählbar mit Hinweis; Winlink-Senden lehnt ab", async () => {
    einstellungen(true, "prbox.oe2xzr.hamnet.radio", true);
    vi.mocked(mailEncryptTarget).mockResolvedValue({ target: { call: "OE1XYZ", fingerprint: "a1b2 c3d4", status: "unconfirmed" }, blocked: null });
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    expect(q<HTMLOptionElement>('#mc-account option[value="winlink"]')?.disabled).toBe(false);
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1XYZ");
    await warten();
    q<HTMLInputElement>("#mc-encrypt")!.click();
    await warten();
    expect(q<HTMLOptionElement>('#mc-account option[value="winlink"]')?.disabled).toBe(true);
    expect(q('[data-hint="wl-enc"]')).not.toBeNull();
    // Haken entfernen: Winlink wieder wählbar.
    q<HTMLInputElement>("#mc-encrypt")!.click();
    await warten();
    expect(q<HTMLOptionElement>('#mc-account option[value="winlink"]')?.disabled).toBe(false);
    expect(q('[data-hint="wl-enc"]')).toBeNull();
    // Abwehr in der Tiefe: Entwurf mit Winlink und gesetztem Haken wird nie im Klartext gesendet.
    startDraft({ ...emptyDraft(), account: "winlink", encrypt: true, to: "OE1ABC", subject: "Geheim", body: "x" });
    await warten();
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("winlink");
    expect(q<HTMLInputElement>("#mc-encrypt")?.checked).toBe(true);
    expect(q<HTMLButtonElement>('form.compose button[type="submit"]')?.disabled).toBe(true);
    absenden();
    await warten();
    expect(winlinkQueue).not.toHaveBeenCalled();
    expect(mailQueue).not.toHaveBeenCalled();
    expect(q(".compose .form-error")?.textContent).toContain("Inhalt schützen");
    unmount(c);
  });

  it("Betrefflänge: PR-Box über 80 sperrt mit Hinweis; Zähler und Grenze zählen Zeichen nach dem Trimmen", async () => {
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC");
    tippen(q<HTMLInputElement>("#mc-subject")!, ` ${"😀".repeat(80)} `);
    await warten();
    expect(q(".compose .cnt")?.textContent).toBe("80/80");
    expect(q('[data-hint="subject-long"]')).toBeNull();
    tippen(q<HTMLInputElement>("#mc-subject")!, "s".repeat(81));
    await warten();
    expect(q(".compose .cnt")?.textContent).toBe("81/80");
    expect(q('[data-hint="subject-long"]')?.textContent).toContain("80");
    expect(q<HTMLButtonElement>('form.compose button[type="submit"]')?.disabled).toBe(true);
    absenden();
    await warten();
    expect(mailQueue).not.toHaveBeenCalled();
    // Über Winlink gilt 128.
    waehlen(q<HTMLSelectElement>("#mc-account")!, "winlink");
    await warten();
    expect(q(".compose .cnt")?.textContent).toBe("81/128");
    expect(q('[data-hint="subject-long"]')).toBeNull();
    expect(q<HTMLButtonElement>('form.compose button[type="submit"]')?.disabled).toBe(false);
    unmount(c);
  });

  it("Weiterleiten einer Winlink-Mail: Kopfblock mit unveränderten Adressen wie im Leser", async () => {
    const m = mail({ body: "Hallo Mike" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="forward"]');
    await warten();
    const text = q<HTMLTextAreaElement>("#mc-body")!.value;
    expect(text).toContain("x.y@example.org");
    expect(text).not.toContain("X.Y @ EXAMPLE.ORG");
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("winlink");
    unmount(c);
  });

  it("Antwort auf eine Winlink-Mail setzt Winlink; Leser zeigt das Konto", async () => {
    const m = mail({ body: "Hallo Mike" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick(".mitem");
    await warten();
    expect(q('[data-field="account"]')?.textContent).toBe("Winlink");
    expect(q('[data-field="from"]')?.textContent).toBe("x.y@example.org");
    // Antworten übernimmt das Konto der Ursprungsmail (Winlink) samt unveränderter Adresse.
    klick('[data-action="reply"]');
    await warten();
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("winlink");
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("x.y@example.org");
    absenden();
    await warten();
    expect(winlinkQueue).toHaveBeenCalledWith("OE2WAO", ["x.y@example.org"], [], "Re: Hallo aus dem Netz", "> Hallo Mike\n\n-- \nGruß Mike", []);
    unmount(c);
  });

  it("Winlink ausgeschaltet: Mails lesbar, Option nicht wählbar, Antwort geht nicht über Winlink", async () => {
    einstellungen(false);
    setWinlinkState(wl({ enabled: false, counts: { inbox_unread: 1, outbox: 0, boards: [] } }));
    const m = mail({ body: "Hallo Mike", unread: true });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick(".mitem");
    await warten();
    expect(q(".reader h1")?.textContent).toBe("Hallo aus dem Netz");
    klick('[data-action="reply"]');
    await warten();
    const opt = q<HTMLOptionElement>('#mc-account option[value="winlink"]');
    expect(opt?.disabled).toBe(true);
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("prbox");
    expect(q('[data-hint="wl-off"]')).not.toBeNull();
    unmount(c);
  });

  it.each(["sent", "outbox"] as const)("Winlink %s: Rohfassung ist kein 7plus (kein Etikett, kein Hinweis)", async (folder) => {
    const m = mail({ id: 9, folder, has_raw: true, body: "Hallo", subject: "Ohne Anhang" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick(`[data-wl-folder="${folder}"]`);
    await warten();
    expect(q(".mitem")?.textContent).toContain("Ohne Anhang");
    expect(q(".mitem .sp-tag")).toBeNull();
    klick(".mitem");
    await warten();
    expect(q('[data-hint="raw"]')).toBeNull();
    unmount(c);
  });

  it("Winlink-Postausgang: im Leser, kein Bearbeiten, Löschen möglich, Fehler sichtbar", async () => {
    const m = mail({ folder: "outbox", from_addr: "OE2WAO", to_addr: "OE1ABC", body: "Text", error: "Empfänger unbekannt" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    klick('[data-wl-folder="outbox"]');
    await warten();
    klick(".mitem");
    await warten();
    expect(q("form.compose")).toBeNull();
    expect(q(".reader h1")?.textContent).toBe("Hallo aus dem Netz");
    expect(q('[data-hint="send-error"]')?.textContent).toContain("Empfänger unbekannt");
    expect(q('[data-action="delete"]')).not.toBeNull();
    expect(q('[data-action="reply"]')).toBeNull();
    unmount(c);
  });
});
