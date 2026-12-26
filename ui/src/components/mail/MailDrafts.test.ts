// Ordner „Entwürfe“ je Konto: speichern, Rückfrage beim Schließen, öffnen, senden, Konto wechseln.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  renderTextPreview: vi.fn(() => Promise.resolve({ text: "", unknown: [] })),
  mailList: vi.fn(() => Promise.resolve([])),
  mailGet: vi.fn(),
  mailMarkRead: vi.fn(() => Promise.resolve()),
  mailMarkAllRead: vi.fn(() => Promise.resolve(0)),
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
  mailFilesInfo: vi.fn(() => Promise.resolve([])),
  winlinkStatus: vi.fn(() => new Promise(() => {})),
  onWinlinkEvent: vi.fn(() => Promise.resolve(() => {})),
  winlinkSyncNow: vi.fn(() => Promise.resolve()),
  winlinkQueue: vi.fn(() => Promise.resolve(9)),
  mailDraftSave: vi.fn(() => Promise.resolve(42)),
  mailDraftGet: vi.fn(),
  mailDraftDelete: vi.fn(() => Promise.resolve()),
  mailDraftMove: vi.fn(() => Promise.resolve(true)),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import MailView from "./MailView.svelte";
import {
  mailDraftDelete,
  mailDraftGet,
  mailDraftSave,
  mailGet,
  mailList,
  mailQueue,
  winlinkQueue,
  type DraftData,
  type MailDraft,
  type MailMessage,
  type MailStatus,
  type WinlinkStatus,
} from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { closeDraft, composeRequest, draftSession, mailState, resetMailViewMemory, setWinlinkState, startDraft, winlinkStates } from "../../lib/mail";
import { notice, settings, view } from "../../lib/stores";

const mail = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 42,
  own_call: "OE2WAO",
  account: "prbox",
  folder: "drafts",
  board: "",
  remote_id: "draft-1",
  article_no: null,
  from_addr: "",
  to_addr: "OE1ABC",
  subject: "Alt",
  date_ms: Date.UTC(2026, 11, 12, 12, 0),
  size: 4,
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
  counts: { inbox_unread: 0, outbox: 0, drafts: 2, boards: [] },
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
  counts: { inbox_unread: 0, outbox: 0, drafts: 1, boards: [] },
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

const data = (over: Partial<DraftData> = {}): DraftData => ({
  to: "OE1ABC",
  cc: "",
  subject: "Alt",
  body: "Text",
  files: [],
  reply_to: null,
  encrypt: false,
  signature: true,
  board: null,
  dist: null,
  ...over,
});

const saved = (over: Partial<MailDraft> = {}, d: Partial<DraftData> = {}): MailDraft => ({
  id: 42,
  call: "OE2WAO",
  account: "prbox",
  draft: data(d),
  files: [],
  missing: [],
  ...over,
});

function einstellungen(winlink: boolean) {
  settings.set({
    station: { default_profile: 1 },
    calls: [
      {
        call: "OE2WAO",
        mail: { host: "prbox.oe2xzr.hamnet.radio", user: "", pop3_port: 8110, smtp_port: 8025, nntp_port: 8119, home_bbs: "", interval_min: 15, charset: "latin1" },
        winlink: { enabled: winlink, call: "", host: "cms.winlink.org", port: 8772, interval_min: 0 },
        profiles: [{ id: 1, label: "", ssids: [1], ports: [] }],
      },
    ],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
    texts: {},
    advanced: { emergency: { enabled: true, legal_ack_at: 1 } },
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
const klick = (sel: string) => (q<HTMLButtonElement>(sel) as HTMLButtonElement).click();
const absenden = () => (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));

describe("MAIL: Entwürfe je Konto", () => {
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
    vi.mocked(mailDraftSave).mockImplementation(() => Promise.resolve(42));
  });

  function einhaengen() {
    const target = document.body.appendChild(document.createElement("div"));
    return mount(MailView, { target });
  }

  it("Ordner „Entwürfe“ in beiden Postfächern mit Zähler; lädt je Konto", async () => {
    setWinlinkState(wl());
    const c = einhaengen();
    await warten();
    expect(q('[data-folder="drafts"]')?.textContent).toContain("Entwürfe");
    expect(q('[data-folder="drafts"] .n')?.textContent).toBe("2");
    klick('[data-folder="drafts"]');
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "drafts", "", "");
    expect(q(".mlist-head h2")?.textContent).toBe("Entwürfe");
    postfach("OE2WAO|winlink");
    await warten();
    expect(q('[data-wl-folder="drafts"] .n')?.textContent).toBe("1");
    klick('[data-wl-folder="drafts"]');
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "drafts", "", "", "winlink");
    unmount(c);
  });

  it("„Als Entwurf speichern“ legt an, dann aktualisiert es denselben Entwurf; Fenster bleibt offen", async () => {
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Hallo");
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Text");
    await warten();
    klick('[data-action="save-draft"]');
    await warten();
    expect(mailDraftSave).toHaveBeenCalledWith("OE2WAO", "prbox", null, data({ subject: "Hallo" }));
    expect(get(notice)?.key).toBe("mail_draft_saved");
    expect(q("form.compose")).not.toBeNull();
    tippen(q<HTMLInputElement>("#mc-subject")!, "Hallo 2");
    await warten();
    klick('[data-action="save-draft"]');
    await warten();
    expect(mailDraftSave).toHaveBeenLastCalledWith("OE2WAO", "prbox", 42, data({ subject: "Hallo 2" }));
    // Gespeichert: Ordnerwechsel ohne Rückfrage.
    klick('[data-folder="sent"]');
    await warten();
    expect(q('[data-action="unsaved-yes"]')).toBeNull();
    expect(q("form.compose")).toBeNull();
    unmount(c);
  });

  it("Schließen eines geänderten Schreibfensters bietet „Als Entwurf speichern“ (Ordnerwechsel und Verwerfen)", async () => {
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-subject")!, "Wichtig");
    await warten();
    klick('[data-folder="sent"]');
    await warten();
    expect(q('[data-action="unsaved-save"]')?.textContent).toContain("Als Entwurf speichern");
    klick('[data-action="unsaved-save"]');
    await warten();
    expect(mailDraftSave).toHaveBeenCalledWith("OE2WAO", "prbox", null, data({ to: "", subject: "Wichtig", body: "" }));
    expect(q(".mlist-head h2")?.textContent).toBe("Gesendet");
    expect(q("form.compose")).toBeNull();
    // Verwerfen im Schreibfenster: Rückfrage mit Speichern.
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-subject")!, "Noch was");
    await warten();
    klick('[data-action="discard"]');
    await warten();
    klick('[data-action="discard-save"]');
    await warten();
    expect(mailDraftSave).toHaveBeenLastCalledWith("OE2WAO", "prbox", null, data({ to: "", subject: "Noch was", body: "" }));
    expect(q("form.compose")).toBeNull();
    expect(mailDraftDelete).not.toHaveBeenCalled();
    unmount(c);
  });

  it("Signatur abgewählt: bleibt im gespeicherten Entwurf abgewählt und beim Öffnen aus", async () => {
    settings.update((s) => (s ? ({ ...s, texts: { mail_signature: { enabled: true, text: "Gruß Mike" } } } as never) : s));
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1ABC");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Hallo");
    const sig = q<HTMLInputElement>("#mc-signature")!;
    expect(sig.checked).toBe(true);
    sig.click();
    await warten();
    klick('[data-action="save-draft"]');
    await warten();
    expect(vi.mocked(mailDraftSave).mock.lastCall?.[3]).toMatchObject({ signature: false });
    closeDraft();
    unmount(c);

    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailDraftGet).mockResolvedValue(saved({}, { signature: false }));
    const c2 = einhaengen();
    await warten();
    klick('[data-folder="drafts"]');
    await warten();
    klick(".mitem");
    await warten();
    expect(q<HTMLInputElement>("#mc-signature")?.checked).toBe(false);
    // Unverändert geöffnet: keine Rückfrage beim Wechsel.
    klick('[data-folder="inbox"]');
    await warten();
    expect(q('[data-action="unsaved-yes"]')).toBeNull();
    unmount(c2);
  });

  it("Öffnen eines Entwurfs füllt das Schreibfenster; fehlender Anhang → Hinweis, Rest bleibt", async () => {
    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailDraftGet).mockResolvedValue(
      saved({ files: [{ path: "C:/x/da.txt", name: "da.txt", size: 10 }], missing: ["C:/x/weg.txt"] }, { files: ["C:/x/da.txt", "C:/x/weg.txt"] }),
    );
    const c = einhaengen();
    await warten();
    klick('[data-folder="drafts"]');
    await warten();
    klick(".mitem");
    await warten();
    expect(mailDraftGet).toHaveBeenCalledWith(42);
    expect(mailGet).not.toHaveBeenCalled();
    expect(q<HTMLInputElement>("#mc-to")?.value).toBe("OE1ABC");
    expect(q<HTMLInputElement>("#mc-subject")?.value).toBe("Alt");
    expect(q<HTMLTextAreaElement>("#mc-body")?.value).toBe("Text");
    expect(q('[data-file="da.txt"]')).not.toBeNull();
    expect(q('[data-hint="draft-missing"]')?.textContent).toContain("C:/x/weg.txt");
    // Unverändert geöffnet: Wechsel ohne Rückfrage.
    klick('[data-folder="inbox"]');
    await warten();
    expect(q('[data-action="unsaved-yes"]')).toBeNull();
    unmount(c);
  });

  it("„Senden“ legt in den Postausgang und löscht den Entwurf (PR-Box und Winlink)", async () => {
    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailDraftGet).mockResolvedValue(saved({ files: [{ path: "C:/x/da.txt", name: "da.txt", size: 10 }] }, { files: ["C:/x/da.txt"] }));
    const c = einhaengen();
    await warten();
    klick('[data-folder="drafts"]');
    await warten();
    klick(".mitem");
    await warten();
    absenden();
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "OE1ABC", "Alt", "Text", ["C:/x/da.txt"]);
    expect(mailDraftDelete).toHaveBeenCalledWith(42);
    expect(q("form.compose")).toBeNull();
    // Winlink-Entwurf.
    vi.mocked(mailList).mockResolvedValue([mail({ id: 43, account: "winlink" })]);
    vi.mocked(mailDraftGet).mockResolvedValue(saved({ id: 43, account: "winlink" }, { to: "x@y.at" }));
    postfach("OE2WAO|winlink");
    await warten();
    klick('[data-wl-folder="drafts"]');
    await warten();
    klick(".mitem");
    await warten();
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("winlink");
    absenden();
    await warten();
    expect(winlinkQueue).toHaveBeenCalledWith("OE2WAO", ["x@y.at"], [], "Alt", "Text", []);
    expect(mailDraftDelete).toHaveBeenLastCalledWith(43);
    unmount(c);
  });

  it("Wechsel von „Senden über“ verschiebt den Entwurf beim Speichern ins andere Konto", async () => {
    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailDraftGet).mockResolvedValue(saved());
    const c = einhaengen();
    await warten();
    klick('[data-folder="drafts"]');
    await warten();
    klick(".mitem");
    await warten();
    waehlen(q<HTMLSelectElement>("#mc-account")!, "winlink");
    await warten();
    klick('[data-action="save-draft"]');
    await warten();
    expect(mailDraftSave).toHaveBeenCalledWith("OE2WAO", "winlink", 42, data());
    expect(get(draftSession)?.current.account).toBe("winlink");
    unmount(c);
  });

  it("geöffneten Entwurf verwerfen: Rückfrage „Entwurf löschen?“ löscht ihn", async () => {
    vi.mocked(mailList).mockResolvedValue([mail()]);
    vi.mocked(mailDraftGet).mockResolvedValue(saved());
    const c = einhaengen();
    await warten();
    klick('[data-folder="drafts"]');
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="discard"]');
    await warten();
    expect(q(".compose .confirm span")?.textContent).toBe("Entwurf löschen?");
    klick('[data-action="discard-yes"]');
    await warten();
    expect(mailDraftDelete).toHaveBeenCalledWith(42);
    expect(q("form.compose")).toBeNull();
    unmount(c);
  });

  it("Antwort auf Winlink-Mail bei ausgeschaltetem Winlink: Rückfrage speichert über das angezeigte Konto (PR-Box), auch nach Knopf-Speichern", async () => {
    einstellungen(false);
    startDraft({ id: null, call: "OE2WAO", account: "winlink", to: "x@y.at", subject: "Re: Hallo", body: "", replyTo: 5 });
    const c = einhaengen();
    await warten();
    expect(q<HTMLSelectElement>("#mc-account")?.value).toBe("prbox");
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Antwort");
    await warten();
    klick('[data-folder="sent"]');
    await warten();
    klick('[data-action="unsaved-save"]');
    await warten();
    expect(mailDraftSave).toHaveBeenCalledWith("OE2WAO", "prbox", null, data({ to: "x@y.at", subject: "Re: Hallo", body: "Antwort", reply_to: 5 }));
    // Gleiche Meldung wie beim Knopf.
    expect(get(notice)?.key).toBe("mail_draft_saved");
    // Knopf-Speichern, dann weiter tippen und über die Rückfrage speichern: bleibt PR-Box.
    vi.mocked(mailDraftSave).mockClear();
    startDraft({ id: null, call: "OE2WAO", account: "winlink", to: "x@y.at", subject: "Re: Hallo", body: "", replyTo: 5 });
    await warten();
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Eins");
    await warten();
    klick('[data-action="save-draft"]');
    await warten();
    expect(mailDraftSave).toHaveBeenLastCalledWith("OE2WAO", "prbox", null, data({ to: "x@y.at", subject: "Re: Hallo", body: "Eins", reply_to: 5 }));
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Zwei");
    await warten();
    klick('[data-folder="inbox"]');
    await warten();
    klick('[data-action="unsaved-save"]');
    await warten();
    expect(mailDraftSave).toHaveBeenLastCalledWith("OE2WAO", "prbox", 42, data({ to: "x@y.at", subject: "Re: Hallo", body: "Zwei", reply_to: 5 }));
    unmount(c);
  });

  it("Rubrik-Beitrag als Entwurf: öffnen mit Rubrik und Verteiler, speichern behält beides", async () => {
    vi.mocked(mailList).mockResolvedValue([mail({ to_addr: "OEVSV @ OE" })]);
    vi.mocked(mailDraftGet).mockResolvedValue(saved({}, { to: "OEVSV @ OE", subject: "Treffen", board: "OEVSV", dist: "OE" }));
    const c = einhaengen();
    await warten();
    klick('[data-folder="drafts"]');
    await warten();
    klick(".mitem");
    await warten();
    expect(q<HTMLInputElement>("#mc-board")?.value).toBe("OEVSV");
    expect(q<HTMLInputElement>("#mc-dist")?.value).toBe("OE");
    expect(q("#mc-to")).toBeNull();
    tippen(q<HTMLInputElement>("#mc-subject")!, "Treffen neu");
    await warten();
    klick('[data-action="save-draft"]');
    await warten();
    expect(mailDraftSave).toHaveBeenCalledWith("OE2WAO", "prbox", 42, data({ to: "OEVSV @ OE", subject: "Treffen neu", board: "OEVSV", dist: "OE" }));
    unmount(c);
  });
});
