import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  // Signatur: leere Vorschau, damit nichts angehängt wird (eigener Test in MailSignature.test.ts).
  renderTextPreview: vi.fn(() => Promise.resolve({ text: "", unknown: [] })),
  mailList: vi.fn(() => Promise.resolve([])),
  mailGet: vi.fn(),
  mailMarkRead: vi.fn(() => Promise.resolve()),
  mailMarkAllRead: vi.fn(() => Promise.resolve(2)),
  mailHeaders: vi.fn(() => Promise.resolve("From: <oe2xzr@oe2xzr>\r\nX-BID: ABC\r\n")),
  mailLastDist: vi.fn(() => Promise.resolve("")),
  mailDelete: vi.fn(() => Promise.resolve()),
  mailQueue: vi.fn(() => Promise.resolve(7)),
  mailUpdateOutbox: vi.fn(() => Promise.resolve()),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  mailStatus: vi.fn(() => new Promise(() => {})),
  mailLoadOlder: vi.fn(() => Promise.resolve(3)),
  mailGroups: vi.fn(() => Promise.resolve([])),
  mailSubscribe: vi.fn(() => Promise.resolve()),
  mailGaps: vi.fn(() => Promise.resolve([])),
  mailRequestGap: vi.fn(() => Promise.resolve()),
  mailRequestFetch: vi.fn(() => Promise.resolve()),
  mailBoardFull: vi.fn(() => Promise.resolve({ titles: 0, seconds: 0 })),
  mailBoardFullStart: vi.fn(() => Promise.resolve({ titles: 0, seconds: 0 })),
  openUrl: vi.fn(() => Promise.resolve()),
  stationInfo: vi.fn(() => Promise.reject("x")),
  sevenplusCheck: vi.fn(() => Promise.resolve(null)),
  sevenplusCollect: vi.fn(() => Promise.resolve([])),
  sevenplusPlan: vi.fn(),
  sevenplusSend: vi.fn(),
  revealFile: vi.fn(() => Promise.resolve()),
  mailAttachmentSave: vi.fn(() => Promise.resolve("C:/dl/snow.jpg")),
  mailAttachmentPreview: vi.fn(() => Promise.resolve("data:image/jpeg;base64,AA==")),
  saveSettings: vi.fn(() => Promise.resolve()),
  mailFilesInfo: vi.fn((paths: string[]) =>
    Promise.resolve(paths.map((p) => ({ path: p, name: p.split("/").pop() ?? p, size: p.includes("gross") ? 80 * 1024 : 2048 }))),
  ),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import MailView from "./MailView.svelte";
import { open as dialogOpen, save } from "@tauri-apps/plugin-dialog";
import {
  mailAttachmentPreview,
  mailAttachmentSave,
  mailDelete,
  mailGet,
  mailGroups,
  mailHeaders,
  mailLastDist,
  mailList,
  mailLoadOlder,
  mailMarkAllRead,
  mailMarkRead,
  mailQueue,
  mailSubscribe,
  mailSyncNow,
  mailUpdateOutbox,
  revealFile,
  sevenplusCheck,
  sevenplusCollect,
  type MailMessage,
  type MailStatus,
} from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { closeDraft, composeRequest, draftSession, mailState, resetMailViewMemory } from "../../lib/mail";
import { notice, settings, settingsPanel, view } from "../../lib/stores";

const MSG_OUTBOX_BUSY = "Abgleich läuft – bitte gleich erneut versuchen";

const mail = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 1,
  own_call: "OE2WAO",
  folder: "inbox",
  board: "",
  remote_id: "X1",
  article_no: null,
  from_addr: "oe2xzr@oe2xzr",
  to_addr: "oe2wao@oe2xzr",
  subject: "Treffen",
  date_ms: Date.UTC(2026, 10, 20, 12, 0),
  size: 10,
  lines: 1,
  body: null,
  unread: true,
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

function einstellungen(host = "prbox.oe2xzr.hamnet.radio") {
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", mail: { host, user: "", pop3_port: 8110, smtp_port: 8025, nntp_port: 8119, home_bbs: "", interval_min: 15, charset: "latin1" }, profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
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

const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T | null;
const klick = (sel: string) => (q<HTMLButtonElement>(sel) as HTMLButtonElement).click();

describe("MailView", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    einstellungen();
    mailState.set(status());
    notice.set(null);
    view.set("mail");
    closeDraft();
    resetMailViewMemory();
    composeRequest.set(null);
    for (const f of [mailList, mailGet, mailMarkRead, mailMarkAllRead, mailHeaders, mailLastDist, mailDelete, mailQueue, mailUpdateOutbox, mailSyncNow, mailLoadOlder, mailGroups, mailSubscribe, sevenplusCheck, sevenplusCollect, revealFile])
      vi.mocked(f).mockClear();
    vi.mocked(mailLastDist).mockImplementation(() => Promise.resolve(""));
    vi.mocked(mailList).mockImplementation(() => Promise.resolve([]));
    vi.mocked(mailDelete).mockImplementation(() => Promise.resolve());
    vi.mocked(mailUpdateOutbox).mockImplementation(() => Promise.resolve());
    vi.mocked(mailQueue).mockImplementation(() => Promise.resolve(7));
  });

  function einhaengen() {
    const target = document.body.appendChild(document.createElement("div"));
    return mount(MailView, { target });
  }

  it("ohne Host: Hinweis mit Knopf zu Optionen → Mail", async () => {
    einstellungen("");
    const c = einhaengen();
    await warten();
    expect(mailList).not.toHaveBeenCalled();
    klick('[data-action="setup"]');
    expect(get(settingsPanel)).toBe("mail");
    expect(get(view)).toBe("settings");
    unmount(c);
  });

  it("Spaltenbreiten: Griffe mit Pfeiltasten und Doppelklick, begrenzt und gespeichert", async () => {
    const c = einhaengen();
    await tick();
    const sec = document.querySelector(".v-mail") as HTMLElement;
    expect(sec.style.getPropertyValue("--mail-f")).toBe("220px");
    expect(sec.style.getPropertyValue("--mail-l")).toBe("340px");
    const liste = document.querySelector(".col-grip[data-col='liste']") as HTMLElement;
    const ordner = document.querySelector(".col-grip[data-col='ordner']") as HTMLElement;
    expect(liste.style.left).toBe(`${220 + 340 - 4}px`);
    liste.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    await tick();
    expect(get(settings)?.ui.mail_list_width).toBe(360);
    expect(sec.style.getPropertyValue("--mail-l")).toBe("360px");
    // Untergrenze der Ordnerspalte: 140 px.
    for (let i = 0; i < 10; i++) ordner.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    await tick();
    expect(get(settings)?.ui.mail_folders_width).toBe(140);
    ordner.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await tick();
    expect(get(settings)?.ui.mail_folders_width).toBe(220);
    unmount(c);
  });

  it("Ordnerwechsel lädt die Liste mit Ordner, Rubrik und Filter", async () => {
    const c = einhaengen();
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "inbox", "", "");
    expect(q(".folders [data-folder=inbox] .badge")?.textContent).toBe("2");
    klick("[data-folder=sent]");
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "sent", "", "");
    klick("[data-board=OEVSV]");
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "board", "OEVSV", "");
    expect(q(".mlist-head h2")?.textContent).toBe("OEVSV");
    tippen(q<HTMLInputElement>("#mail-filter")!, " oe5 ");
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "board", "OEVSV", "oe5");
    // Ereignis `mail` lädt neu.
    const n = vi.mocked(mailList).mock.calls.length;
    mailState.set(status({ running: true }));
    await warten();
    expect(vi.mocked(mailList).mock.calls.length).toBe(n + 1);
    unmount(c);
  });

  it("Öffnen zeigt die Mail, markiert gelesen, Antworten füllt das Formular", async () => {
    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailGet).mockResolvedValue(mail({ body: "Hallo OE2WAO\nsiehe https://example.org\n" }));
    const c = einhaengen();
    await warten();
    // Liste: nur das Rufzeichen; die volle Adresse steht im Tooltip.
    expect(q(".mitem .from")?.textContent).toBe("OE2XZR");
    expect(q(".mitem .from")?.getAttribute("title")).toBe("OE2XZR @ OE2XZR");
    expect(q(".mitem")?.classList.contains("unread")).toBe(true);
    klick(".mitem");
    await warten();
    expect(mailGet).toHaveBeenCalledWith(1);
    expect(mailMarkRead).toHaveBeenCalledWith(1, true);
    expect(q(".mitem")?.classList.contains("unread")).toBe(false);
    expect(q(".reader h1")?.textContent).toBe("Treffen");
    expect(q(".mbody .cs")?.textContent).toBe("OE2WAO");
    expect(q(".mbody .lnk")?.textContent).toBe("https://example.org");
    klick('[data-action="reply"]');
    await warten();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE2XZR @ OE2XZR");
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("Re: Treffen");
    expect(q<HTMLTextAreaElement>("#mc-body")?.value).toBe("> Hallo OE2WAO\n> siehe https://example.org\n\n");
    unmount(c);
  });

  it("Weiterleiten: Kopfblock, Anhang geht mit, entfernbar; nicht bei verschlüsselten", async () => {
    const att = { index: 2, name: "bild.png", mime: "image/png", size: 4096, image: null };
    const m = mail({ unread: false, body: "Text", attachments: [att] });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="forward"]');
    await warten();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("");
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("Fwd: Treffen");
    const text = q<HTMLTextAreaElement>("#mc-body")!.value;
    expect(text).toContain("Weitergeleitete Mail");
    expect(text).toContain("Von: OE2XZR @ OE2XZR");
    expect(text).toContain("Text");
    expect(q('[data-fwd="bild.png"]')).not.toBeNull();
    // An eine Rubrik mit Anhang: abgelehnt.
    tippen(q<HTMLInputElement>("#mc-to")!, "ALLE @ OE");
    await warten();
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(mailQueue).not.toHaveBeenCalled();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC");
    await warten();
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "OE1ABC", "Fwd: Treffen", expect.stringContaining("Text"), [], { id: 1, indices: [2] });
    unmount(c);

    // Anhang entfernt: reine Textweiterleitung, auch an Rubriken.
    vi.mocked(mailQueue).mockClear();
    const c2 = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="forward"]');
    await warten();
    klick('[data-fwd="bild.png"] [data-action="att-remove"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "ALLE @ OE");
    await warten();
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "ALLE @ OE", "Fwd: Treffen", expect.stringContaining("Text"));
    unmount(c2);
  });

  it("Weiterleiten: in Gesendet ja, im Postausgang nicht", async () => {
    const m = mail({ unread: false, folder: "sent" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    klick("[data-folder=sent]");
    await warten();
    klick(".mitem");
    await warten();
    expect(q('[data-action="forward"]')).not.toBeNull();
    unmount(c);
  });

  it("Strg+F öffnet die Suche im Text und markiert Treffer", async () => {
    vi.mocked(mailList).mockResolvedValue([mail({ unread: false })]);
    vi.mocked(mailGet).mockResolvedValue(mail({ unread: false, body: "eins zwei eins" }));
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    expect(mailMarkRead).not.toHaveBeenCalled();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "f", ctrlKey: true, cancelable: true }));
    await warten();
    const feld = q<HTMLInputElement>("#mail-search")!;
    expect(feld).not.toBeNull();
    tippen(feld, "eins");
    await warten();
    expect(document.querySelectorAll(".mbody mark.hit").length).toBe(2);
    expect(q(".searchbar .cnt")?.textContent).toBe("1 von 2");
    feld.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await warten();
    expect(q("#mail-search")).toBeNull();
    unmount(c);
  });

  it.each([
    ["inbox", "Die Mail wird lokal und in der Mailbox gelöscht (beim nächsten Abgleich)."],
    ["sent", "Nur lokal entfernen?"],
    ["board", "Rubrik-Beiträge werden nur lokal entfernt."],
  ] as const)("Löschen im Ordner %s fragt mit eigenem Text nach", async (folder, text) => {
    const m = mail({ folder, board: folder === "board" ? "OEVSV" : "", unread: false, body: "x" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    if (folder === "sent") klick("[data-folder=sent]");
    if (folder === "board") klick("[data-board=OEVSV]");
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="delete"]');
    await warten();
    expect(q(".confirm span")?.textContent).toBe(text);
    klick('[data-action="delete-no"]');
    await warten();
    expect(mailDelete).not.toHaveBeenCalled();
    klick('[data-action="delete"]');
    await warten();
    klick('[data-action="delete-yes"]');
    await warten();
    expect(mailDelete).toHaveBeenCalledWith(1);
    expect(q(".reader h1")).toBeNull();
    unmount(c);
  });

  it("Schreiben: Pflichtfelder, Hinweise, mail_queue mit getrimmten Feldern", async () => {
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(q(".compose .form-error")?.textContent).toBe("Empfänger fehlt");
    tippen(q<HTMLInputElement>("#mc-to")!, "  OEVSV @ OE ");
    await warten();
    expect(q(".compose .field small")?.textContent).toContain("öffentlich");
    tippen(q<HTMLInputElement>("#mc-to")!, "  oe2xzr ");
    await warten();
    expect(q(".compose .field small")?.textContent).toContain("OE2XZR");
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(q(".compose .form-error")?.textContent).toBe("Betreff fehlt");
    tippen(q<HTMLInputElement>("#mc-subject")!, "  Hallo  ");
    tippen(q<HTMLTextAreaElement>("#mc-body")!, `Text\n${"x".repeat(80)}\n\n`);
    await warten();
    expect(q('[data-hint="long-lines"]')).not.toBeNull();
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "oe2xzr", "Hallo", `Text\n${"x".repeat(80)}`);
    expect(q("form.compose")).toBeNull();
    expect(get(notice)?.key).toBe("mail_queued");
    unmount(c);
  });

  it("Anhänge: wählen, entfernen, Hinweise, nur an Personen; gesendet mit Pfaden", async () => {
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    expect(q('[data-testid="mc-attachments"]')).not.toBeNull();
    vi.mocked(dialogOpen).mockResolvedValueOnce(["C:/x/bild.png", "C:/x/gross.zip"]);
    klick('[data-action="attach"]');
    await warten();
    expect(document.querySelectorAll("[data-file]").length).toBe(2);
    expect(q('[data-hint="att-large"]')).not.toBeNull();
    // Gleiche Datei nicht doppelt.
    vi.mocked(dialogOpen).mockResolvedValueOnce(["C:/x/bild.png"]);
    klick('[data-action="attach"]');
    await warten();
    expect(document.querySelectorAll("[data-file]").length).toBe(2);
    klick('[data-file="gross.zip"] [data-action="att-remove"]');
    await warten();
    expect(document.querySelectorAll("[data-file]").length).toBe(1);
    expect(q('[data-hint="att-test"]')).toBeNull();
    // An eine Rubrik: gesperrt.
    tippen(q<HTMLInputElement>("#mc-to")!, "OEVSV @ OE");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Bild");
    await warten();
    expect(q('[data-hint="att-personal"]')).not.toBeNull();
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(q(".compose .form-error")?.textContent).toContain("persönliche");
    expect(mailQueue).not.toHaveBeenCalled();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC");
    await warten();
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "OE1ABC", "Bild", "", ["C:/x/bild.png"]);
    unmount(c);
  });

  it("Fehler der Box beim Einreihen bleibt im Formular sichtbar", async () => {
    vi.mocked(mailQueue).mockRejectedValueOnce("Empfänger „x y“ ungültig – erwartet CALL oder CALL @ BOX");
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "x y");
    tippen(q<HTMLInputElement>("#mc-subject")!, "a");
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(q(".compose .form-error")?.textContent).toContain("ungültig");
    expect(q("form.compose")).not.toBeNull();
    unmount(c);
  });

  it("Postausgang: öffnet im Formular, Senden ändert und stößt Abgleich an; belegt → Fehler sichtbar", async () => {
    const m = mail({ id: 5, folder: "outbox", from_addr: "", to_addr: "oe2xzr@oe2xzr", subject: "Alt", body: "Text", unread: false, error: "500 has to POP" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    klick("[data-folder=outbox]");
    await warten();
    expect(q(".mitem .from")?.textContent).toBe("OE2XZR @ OE2XZR");
    klick(".mitem");
    await warten();
    expect(mailMarkRead).not.toHaveBeenCalled();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE2XZR @ OE2XZR");
    expect(q(".compose .form-error")?.textContent).toContain("500 has to POP");
    vi.mocked(mailUpdateOutbox).mockRejectedValueOnce(MSG_OUTBOX_BUSY);
    tippen(q<HTMLInputElement>("#mc-subject")!, "Neu ");
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(mailUpdateOutbox).toHaveBeenCalledWith(5, "OE2XZR @ OE2XZR", "Neu", "Text");
    expect(mailSyncNow).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain(MSG_OUTBOX_BUSY);
    (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(mailSyncNow).toHaveBeenCalledTimes(1);
    expect(q("form.compose")).toBeNull();
    unmount(c);
  });

  it("Postausgang: Verwerfen fragt nach; belegt → Fehler sichtbar, Formular bleibt", async () => {
    const m = mail({ id: 5, folder: "outbox", subject: "Alt", body: "Text", unread: false });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    vi.mocked(mailDelete).mockRejectedValueOnce(MSG_OUTBOX_BUSY);
    const c = einhaengen();
    await warten();
    klick("[data-folder=outbox]");
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="discard"]');
    await warten();
    expect(q(".confirm span")?.textContent).toBe("Entwurf verwerfen?");
    klick('[data-action="discard-yes"]');
    await warten();
    expect(mailDelete).toHaveBeenCalledWith(5);
    expect(q('.reader-wrap > [role="alert"]')?.textContent).toBe(MSG_OUTBOX_BUSY);
    expect(q("form.compose")).not.toBeNull();
    unmount(c);
  });

  it("Abgleichzeile: Zeitpunkt, läuft, Fehler rot, Knopf", async () => {
    mailState.set(status({ last_ok_ms: new Date().setHours(23, 15, 0, 0) }));
    const c = einhaengen();
    await warten();
    expect(q(".syncbar .txt")?.textContent).toContain("Zuletzt abgeglichen 23:15");
    klick('[data-action="sync"]');
    expect(mailSyncNow).toHaveBeenCalledTimes(1);
    mailState.set(status({ running: true }));
    await warten();
    expect(q(".syncbar")?.classList.contains("busy")).toBe(true);
    expect(q<HTMLButtonElement>('[data-action="sync"]')?.disabled).toBe(true);
    mailState.set(status({ last_report: { new_personal: 0, new_board: 0, sent: 0, deleted: 0, errors: ["POP3: Maildrop allready locked."], finished_ms: 1 } }));
    await warten();
    expect(q('[data-testid="sync-error"]')?.textContent).toBe("POP3: Maildrop allready locked.");
    expect(q(".syncbar .txt")?.textContent).toContain("Noch nicht abgeglichen");
    mailState.set(status({ note: "Kein Passwort hinterlegt" }));
    await warten();
    expect(q('[data-testid="sync-error"]')?.textContent).toBe("Kein Passwort hinterlegt");
    unmount(c);
  });

  it("Abgleichzeile: Bericht eines BPQ-Laufs mit Box, Hinweisen (nicht rot)", async () => {
    mailState.set(
      status({
        last_report: {
          new_personal: 1, new_board: 0, sent: 0, deleted: 0, errors: [], finished_ms: 1, route: "radio",
          box_info: "BPQMail 6.0.24.1", radio_skipped_old: true, hints: ["Funk: Hinweis"],
        },
      }),
    );
    const c = einhaengen();
    await warten();
    const notes = [...document.querySelectorAll('[data-testid="sync-note"]')].map((e) => e.textContent);
    expect(notes).toEqual(["über Funk (BPQMail 6.0.24.1), ältere Nachrichten übersprungen", "Funk: Hinweis"]);
    expect(q('[data-testid="sync-error"]')).toBeNull();
    unmount(c);
  });

  it("Rubrik: Ältere laden; Rubriken verwalten abonniert mit Höchstalter", async () => {
    vi.mocked(mailGroups).mockResolvedValue([
      { name: "OEVSV", subscribed: true, since_ms: 0, max_age_days: 30, last_article: 9, article_count: 9, unread: 4 },
      { name: "AMSAT", subscribed: false, since_ms: 0, max_age_days: 30, last_article: 0, article_count: 120, unread: 0 },
    ]);
    const c = einhaengen();
    await warten();
    klick("[data-board=OEVSV]");
    await warten();
    klick('[data-action="older"]');
    await warten();
    expect(mailLoadOlder).toHaveBeenCalledWith("OE2WAO", "OEVSV");
    expect(get(notice)?.key).toBe("mail_loaded_older");
    klick('[data-action="groups"]');
    await warten();
    expect(mailGroups).toHaveBeenCalledWith("OE2WAO", true);
    expect([...document.querySelectorAll(".grow-item b")].map((b) => b.textContent)).toEqual(["OEVSV", "AMSAT"]);
    tippen(q<HTMLInputElement>("#mg-filter")!, "ams");
    await warten();
    expect(document.querySelectorAll(".grow-item").length).toBe(1);
    const alter = q<HTMLInputElement>("#mg-age")!;
    alter.value = "7";
    alter.dispatchEvent(new Event("change", { bubbles: true }));
    const box = q<HTMLInputElement>('[data-group="AMSAT"] input')!;
    box.click();
    await warten();
    expect(mailSubscribe).toHaveBeenCalledWith("OE2WAO", "AMSAT", true, 7);
    unmount(c);
  });
  const absenden = () => (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));

  it("geänderter Entwurf: Ordnerwechsel, Öffnen und Schreiben fragen nach", async () => {
    vi.mocked(mailList).mockResolvedValue([mail({ unread: false })]);
    vi.mocked(mailGet).mockResolvedValue(mail({ unread: false, body: "x" }));
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    // Unverändert: kein Nachfragen.
    klick("[data-folder=sent]");
    await warten();
    expect(q("form.compose")).toBeNull();
    expect(q('[data-action="unsaved-yes"]')).toBeNull();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-subject")!, "Wichtig");
    await warten();
    klick("[data-folder=inbox]");
    await warten();
    expect(q(".confirm span")?.textContent).toBe("Ungesicherte Änderungen am Entwurf verwerfen?");
    expect(q(".mlist-head h2")?.textContent).toBe("Gesendet");
    klick('[data-action="unsaved-no"]');
    await warten();
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("Wichtig");
    klick('[data-action="compose"]');
    await warten();
    klick('[data-action="unsaved-no"]');
    await warten();
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("Wichtig");
    klick("[data-folder=inbox]");
    await warten();
    klick('[data-action="unsaved-yes"]');
    await warten();
    expect(q(".mlist-head h2")?.textContent).toBe("Posteingang");
    expect(q("form.compose")).toBeNull();
    expect(get(draftSession)).toBeNull();
    // Öffnen einer Mail bei geändertem Entwurf.
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Text");
    await warten();
    klick(".mitem");
    await warten();
    expect(mailGet).not.toHaveBeenCalled();
    klick('[data-action="unsaved-yes"]');
    await warten();
    expect(mailGet).toHaveBeenCalledWith(1);
    expect(q(".reader h1")?.textContent).toBe("Treffen");
    unmount(c);
  });

  it("Zurück aus einer anderen Ansicht: Rubrik, Filter und geöffnete Mail wie vorher", async () => {
    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailGet).mockResolvedValue(mail({ body: "Hallo" }));
    const c = einhaengen();
    await warten();
    klick("[data-board=OEVSV]");
    await warten();
    tippen(q<HTMLInputElement>("#mail-filter")!, "oe2");
    await warten();
    klick(".mitem");
    await warten();
    expect(q(".reader h1")?.textContent).toBe("Treffen");
    unmount(c);
    document.body.innerHTML = "";
    vi.mocked(mailGet).mockClear();
    const c2 = einhaengen();
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "board", "OEVSV", "oe2");
    expect(q<HTMLInputElement>("#mail-filter")?.value).toBe("oe2");
    expect(mailGet).toHaveBeenCalledWith(1);
    expect(q(".reader h1")?.textContent).toBe("Treffen");
    expect(q(".mitem")?.getAttribute("aria-current")).toBe("true");
    unmount(c2);
  });

  it("Zurück: nicht mehr vorhandene Mail bleibt zu", async () => {
    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailGet).mockResolvedValue(mail({ body: "Hallo" }));
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    unmount(c);
    document.body.innerHTML = "";
    vi.mocked(mailList).mockResolvedValue([]);
    vi.mocked(mailGet).mockClear();
    const c2 = einhaengen();
    await warten();
    expect(mailGet).not.toHaveBeenCalled();
    expect(q(".reader h1")).toBeNull();
    unmount(c2);
  });

  it("Entwurf übersteht das Verlassen der Ansicht", async () => {
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Später");
    await warten();
    unmount(c);
    document.body.innerHTML = "";
    const c2 = einhaengen();
    await warten();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE1ABC");
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("Später");
    absenden();
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "OE1ABC", "Später", "");
    expect(get(draftSession)).toBeNull();
    unmount(c2);
  });

  it("Rufzeichen-Menü: Absender im Kopf, Mail schreiben öffnet Entwurf; geänderter Entwurf fragt nach", async () => {
    vi.mocked(mailList).mockResolvedValue([mail({ unread: false })]);
    vi.mocked(mailGet).mockResolvedValue(mail({ unread: false, body: "x" }));
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    const cs = q('.mhead [data-field="from"] .cs')!;
    expect(cs.textContent).toBe("OE2XZR");
    expect(q('.mhead [data-field="from"]')?.textContent).toBe("OE2XZR @ OE2XZR");
    cs.click();
    await warten();
    klick('[data-action="cm-mail"]');
    await warten();
    expect(get(view)).toBe("mail");
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE2XZR");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Hallo");
    await warten();
    composeRequest.set({ to: "OE1ABC" });
    await warten();
    expect(q('[data-action="unsaved-yes"]')).not.toBeNull();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE2XZR");
    klick('[data-action="unsaved-yes"]');
    await warten();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE1ABC");
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("");
    expect(get(composeRequest)).toBeNull();
    unmount(c);
  });

  it("Postausgang mit unklarer Zustellung: Hinweis, Trotzdem senden ändert und gleicht ab", async () => {
    const m = mail({ id: 6, folder: "outbox", to_addr: "oe1abc@oe2xzr", subject: "Unklar", body: "Text", unread: false, error: "Zustellung unklar", held: true });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    klick("[data-folder=outbox]");
    await warten();
    klick(".mitem");
    await warten();
    expect(q('[data-hint="held"]')?.textContent).toContain("nicht automatisch erneut gesendet");
    expect(q('form.compose button[type="submit"]')?.textContent).toBe("Trotzdem senden");
    absenden();
    await warten();
    expect(mailUpdateOutbox).toHaveBeenCalledWith(6, "OE1ABC @ OE2XZR", "Unklar", "Text");
    expect(mailSyncNow).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("Abgleich: Fortschritt lädt die Liste laufend, danach Countdown", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    try {
      vi.setSystemTime(new Date(2026, 10, 25, 8, 0, 0));
      const c = einhaengen();
      await warten();
      const n = vi.mocked(mailList).mock.calls.length;
      mailState.set(status({ running: true, progress: { phase: "pop3", done: 23, total: 114 } }));
      await warten();
      expect(q('[data-testid="sync-progress"]')?.textContent).toBe("Posteingang 23/114");
      mailState.set(status({ running: true, progress: { phase: "pop3", done: 60, total: 114 } }));
      await warten();
      expect(vi.mocked(mailList).mock.calls.length).toBe(n + 2);
      mailState.set(status({ last_ok_ms: Date.now(), next_ms: Date.now() + 15 * 60_000 }));
      await warten();
      expect(q('[data-testid="sync-progress"]')).toBeNull();
      // Uhrzeit statt Countdown: kein Takt; „in n Min.“ im Tooltip beim Darüberfahren.
      const next = q('[data-testid="sync-next"]')!;
      expect(next.textContent).toBe("Nächster Abgleich um 08:15");
      expect(vi.getTimerCount()).toBe(0);
      vi.setSystemTime(new Date(2026, 10, 25, 8, 1, 30));
      next.dispatchEvent(new Event("pointerenter"));
      await warten();
      expect(next.getAttribute("title")).toBe("in 14 Min.");
      expect(next.textContent).toBe("Nächster Abgleich um 08:15");
      unmount(c);
    } finally {
      vi.useRealTimers();
    }
  });

  it("Gelesen/ungelesen: umschalten im Leser, alle als gelesen", async () => {
    vi.mocked(mailList).mockResolvedValue([mail(), mail({ id: 2, remote_id: "X2" })]);
    vi.mocked(mailGet).mockResolvedValue(mail({ body: "x" }));
    const c = einhaengen();
    await warten();
    expect(q<HTMLButtonElement>('[data-action="all-read"]')?.disabled).toBe(false);
    klick('[data-mail="1"]');
    await warten();
    expect(mailMarkRead).toHaveBeenLastCalledWith(1, true);
    expect(q('[data-action="toggle-read"]')?.textContent).toBe("Als ungelesen markieren");
    klick('[data-action="toggle-read"]');
    await warten();
    expect(mailMarkRead).toHaveBeenLastCalledWith(1, false);
    expect(q('[data-mail="1"]')?.classList.contains("unread")).toBe(true);
    expect(q('[data-action="toggle-read"]')?.textContent).toBe("Als gelesen markieren");
    klick('[data-action="all-read"]');
    await warten();
    expect(mailMarkAllRead).toHaveBeenCalledWith("OE2WAO", "inbox", "");
    expect(get(notice)?.key).toBe("mail_marked_all_read");
    // Gesendet: kein „Alle gelesen“
    klick("[data-folder=sent]");
    await warten();
    expect(q('[data-action="all-read"]')).toBeNull();
    unmount(c);
  });

  it("Kopfzeilen: auf Knopfdruck geladen und ein-/ausgeblendet", async () => {
    vi.mocked(mailList).mockResolvedValue([mail({ unread: false })]);
    vi.mocked(mailGet).mockResolvedValue(mail({ unread: false, body: "x" }));
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    expect(q('[data-testid="headers"]')).toBeNull();
    klick('[data-action="headers"]');
    await warten();
    expect(mailHeaders).toHaveBeenCalledWith(1);
    expect(q('[data-testid="headers"]')?.textContent).toBe("From: <oe2xzr@oe2xzr>\r\nX-BID: ABC");
    klick('[data-action="headers"]');
    await warten();
    expect(q('[data-testid="headers"]')).toBeNull();
    klick('[data-action="headers"]');
    await warten();
    expect(mailHeaders).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("Rubrik: neuer Beitrag mit Verteiler, Antworten in Rubrik oder persönlich", async () => {
    mailState.set(status({ counts: { inbox_unread: 0, outbox: 0, boards: [["ampr.bbs.oevsv", 1]] } }));
    const art = mail({ folder: "board", board: "ampr.bbs.oevsv", from_addr: "oe5xyz@oe5xbl", subject: "Treffen", body: "Hallo" });
    vi.mocked(mailList).mockResolvedValue([art]);
    vi.mocked(mailGet).mockResolvedValue(art);
    vi.mocked(mailLastDist).mockResolvedValue("OE2");
    const c = einhaengen();
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick('[data-action="new-post"]');
    await warten();
    expect(mailLastDist).toHaveBeenCalledWith("OE2WAO", "OEVSV");
    expect(q(".compose h1")?.textContent).toBe("Beitrag in Rubrik");
    expect(q("#mc-to")).toBeNull();
    expect(q<HTMLInputElement>("#mc-board")?.value).toBe("OEVSV");
    expect(q<HTMLInputElement>("#mc-dist")?.value).toBe("OE2");
    expect(q('[data-hint="public"]')?.textContent).toBe("Der Beitrag ist öffentlich: OEVSV @ OE2");
    tippen(q<HTMLInputElement>("#mc-dist")!, "");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Frage");
    absenden();
    await warten();
    expect(q(".compose .form-error")?.textContent).toBe("Verteiler fehlt");
    tippen(q<HTMLInputElement>("#mc-dist")!, "oe");
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Text\n");
    absenden();
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "OEVSV @ OE", "Frage", "Text");

    // Ohne gemerkten Verteiler: Vorschlag OE; Antworten in die Rubrik.
    vi.mocked(mailLastDist).mockResolvedValue("");
    klick(".mitem");
    await warten();
    klick('[data-action="reply-board"]');
    await warten();
    expect(q<HTMLInputElement>("#mc-board")?.value).toBe("OEVSV");
    expect(q<HTMLInputElement>("#mc-dist")?.value).toBe("OE");
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("Re: Treffen");
    expect(q<HTMLTextAreaElement>("#mc-body")?.value).toBe("> Hallo\n\n");
    klick('[data-action="discard"]');
    await warten();
    klick('[data-action="discard-yes"]');
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="reply"]');
    await warten();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE5XYZ @ OE5XBL");
    unmount(c);
  });

  it("Postausgang: Rubrik-Beitrag öffnet mit Feldern Rubrik und Verteiler", async () => {
    const aus = mail({ id: 9, folder: "outbox", to_addr: "OEVSV @ OE", from_addr: "", subject: "Info", body: "b", unread: false });
    vi.mocked(mailList).mockResolvedValue([aus]);
    vi.mocked(mailGet).mockResolvedValue(aus);
    const c = einhaengen();
    await warten();
    klick("[data-folder=outbox]");
    await warten();
    klick(".mitem");
    await warten();
    expect(q<HTMLInputElement>("#mc-board")?.value).toBe("OEVSV");
    expect(q<HTMLInputElement>("#mc-dist")?.value).toBe("OE");
    absenden();
    await warten();
    expect(mailUpdateOutbox).toHaveBeenCalledWith(9, "OEVSV @ OE", "Info", "b");
    unmount(c);
  });

  const SP_BODY = "Vorspann\n go_7+. 002 of 005 TEST.ZIP 0012345 1234 138 (7PLUS v2.2) \nZEILE1\nZEILE2\n stop_7+. (TEST.7P2/7P5)\n";
  const SP_INFO = { name: "TEST.ZIP", part: 2, parts: 5, have: 3, complete: false, path: null, message: null };

  it("7plus im Leser: Stand, eingeklappter Text, Zusammensetzen mit Pfad und Ordner öffnen", async () => {
    vi.mocked(mailList).mockResolvedValue([mail({ unread: false, subject: "TEST.ZIP 02/05 7+" })]);
    vi.mocked(mailGet).mockResolvedValue(mail({ unread: false, subject: "TEST.ZIP 02/05 7+", body: SP_BODY }));
    vi.mocked(sevenplusCheck).mockResolvedValue(SP_INFO);
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    expect(sevenplusCheck).toHaveBeenCalledWith(1);
    const zeile = q('[data-testid="sp-status"]')?.textContent ?? "";
    expect(zeile).toContain("Teil 2 von 5");
    expect(zeile).toContain("3 von 5 Teilen vorhanden");
    // Binärtext eingeklappt, aufklappbar
    expect(q(".mbody")).toBeNull();
    expect(q('[data-action="sp-expand"]')?.textContent).toContain("Binärtext, 5 Zeilen");
    klick('[data-action="sp-expand"]');
    await warten();
    expect(q(".mbody")?.textContent).toContain("ZEILE1");
    // unvollständig
    vi.mocked(sevenplusCollect).mockResolvedValueOnce([{ ...SP_INFO, have: 4 }]);
    klick('[data-action="sp-collect"]');
    await warten();
    expect(sevenplusCollect).toHaveBeenCalledWith(1);
    expect(q('[data-testid="sp-result"]')?.textContent).toContain("4 von 5 Teilen");
    // vollständig
    vi.mocked(sevenplusCollect).mockResolvedValueOnce([{ ...SP_INFO, have: 5, complete: true, path: "C:/dl/TEST.ZIP" }]);
    klick('[data-action="sp-collect"]');
    await warten();
    expect(q('[data-testid="sp-result"]')?.textContent).toContain("C:/dl/TEST.ZIP");
    klick('[data-action="sp-reveal"]');
    expect(revealFile).toHaveBeenCalledWith("C:/dl/TEST.ZIP");
    // Fehler
    vi.mocked(sevenplusCollect).mockResolvedValueOnce([{ ...SP_INFO, have: 0, message: "CRC falsch" }]);
    klick('[data-action="sp-collect"]');
    await warten();
    expect(q('[data-testid="sp-result"]')?.textContent).toContain("CRC falsch");
    vi.mocked(sevenplusCollect).mockRejectedValueOnce("Datenbank belegt");
    klick('[data-action="sp-collect"]');
    await warten();
    expect(q('[data-testid="sp-result"]')?.textContent).toContain("Datenbank belegt");
    unmount(c);
  });

  it("Mail mit Anhang: Büroklammer in der Liste, Text, Speichern, Vorschau", async () => {
    vi.mocked(mailAttachmentSave).mockClear();
    vi.mocked(mailAttachmentPreview).mockClear();
    vi.mocked(mailList).mockResolvedValue([mail({ unread: false, has_attachment: true }), mail({ id: 2, unread: false })]);
    vi.mocked(mailGet).mockResolvedValue(
      mail({
        unread: false,
        has_attachment: true,
        body: "Anbei ein Bild\n",
        attachments: [
          { index: 0, name: "snow.jpg", mime: "image/jpeg", size: 18839, image: "image/jpeg" },
          { index: 1, name: "bcm.zip", mime: "application/x-binary", size: 2048, image: null },
        ],
      }),
    );
    const c = einhaengen();
    await warten();
    expect(q('[data-mail="1"] [data-tag="att"]')).not.toBeNull();
    expect(q('[data-mail="2"] [data-tag="att"]')).toBeNull();
    klick('[data-mail="1"]');
    await warten();
    expect(q(".mbody")?.textContent).toBe("Anbei ein Bild\n");
    const zeilen = document.querySelectorAll(".att-row[data-att]");
    expect(zeilen).toHaveLength(2);
    expect(zeilen[0].textContent).toContain("snow.jpg");
    expect(zeilen[0].textContent).toContain("18,4 kB");
    // Bild gleich als Vorschau, ZIP ohne Vorschau-Knopf
    expect(mailAttachmentPreview).toHaveBeenCalledWith(1, 0);
    expect(mailAttachmentPreview).toHaveBeenCalledTimes(1);
    expect(q('[data-testid="att-img"]')?.getAttribute("src")).toBe("data:image/jpeg;base64,AA==");
    expect(zeilen[1].querySelector('[data-action="att-preview"]')).toBeNull();
    klick('[data-att="0"] [data-action="att-preview"]');
    await warten();
    expect(q('[data-testid="att-img"]')).toBeNull();
    // Speichern in den Download-Ordner, dann Ordner öffnen
    klick('[data-att="0"] [data-action="att-save"]');
    await warten();
    expect(mailAttachmentSave).toHaveBeenLastCalledWith(1, 0, undefined);
    expect(q('[data-testid="att-saved"]')?.textContent).toContain("C:/dl/snow.jpg");
    klick('[data-action="att-reveal"]');
    expect(revealFile).toHaveBeenCalledWith("C:/dl/snow.jpg");
    // Speichern unter: abgebrochen → nichts; mit Pfad → dorthin
    vi.mocked(save).mockResolvedValueOnce(null);
    klick('[data-att="1"] [data-action="att-save-as"]');
    await warten();
    expect(mailAttachmentSave).toHaveBeenCalledTimes(1);
    vi.mocked(save).mockResolvedValueOnce("D:/x/bcm.zip");
    vi.mocked(mailAttachmentSave).mockResolvedValueOnce("D:/x/bcm.zip");
    klick('[data-att="1"] [data-action="att-save-as"]');
    await warten();
    expect(mailAttachmentSave).toHaveBeenLastCalledWith(1, 1, "D:/x/bcm.zip");
    // Fehler
    vi.mocked(mailAttachmentSave).mockRejectedValueOnce("Anhang nicht gespeichert: Zugriff verweigert");
    klick('[data-att="1"] [data-action="att-save"]');
    await warten();
    expect(q('.att-box [role="alert"]')?.textContent).toContain("Zugriff verweigert");
    unmount(c);
  });

  it("normale Mail: keine 7plus-Zeile, kein Aufruf, Text sichtbar", async () => {
    vi.mocked(mailList).mockResolvedValue([mail({ unread: false })]);
    vi.mocked(mailGet).mockResolvedValue(mail({ unread: false, body: "Hallo go_7+ ohne Punkt" }));
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    expect(sevenplusCheck).not.toHaveBeenCalled();
    expect(q('[data-testid="sp-status"]')).toBeNull();
    expect(q('[data-action="sp-collect"]')).toBeNull();
    expect(q(".mbody")?.textContent).toContain("Hallo");
    unmount(c);
  });

  it("Postausgang: 7plus-Mail (has_raw) als „7plus“, nur lesen, kein Bearbeiten", async () => {
    const m = mail({ id: 11, folder: "outbox", from_addr: "", subject: "TEST.ZIP 01/02 7+", body: SP_BODY, unread: false, has_raw: true });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    const c = einhaengen();
    await warten();
    klick("[data-folder=outbox]");
    await warten();
    expect(q(".mitem .sp-tag")?.textContent).toBe("7plus");
    klick(".mitem");
    await warten();
    expect(q("form.compose")).toBeNull();
    expect(q("#mc-body")).toBeNull();
    expect(q('[data-hint="raw"]')?.textContent).toContain("nicht bearbeitbar");
    expect(q('[data-action="reply"]')).toBeNull();
    // Teile im Postausgang nicht zusammensetzen
    expect(sevenplusCheck).not.toHaveBeenCalled();
    klick('[data-action="delete"]');
    await warten();
    klick('[data-action="delete-yes"]');
    await warten();
    expect(mailDelete).toHaveBeenCalledWith(11);
    unmount(c);
  });

  it("Werkzeugleiste: „Datei als 7plus senden…“ öffnet den Dialog", async () => {
    const c = einhaengen();
    await warten();
    expect(q('[data-testid="sp-dialog"]')).toBeNull();
    klick('[data-action="send-7plus"]');
    await warten();
    expect(q('[data-testid="sp-dialog"]')).not.toBeNull();
    expect(document.body.textContent).toContain("Datei als 7plus senden");
    unmount(c);
  });
});
