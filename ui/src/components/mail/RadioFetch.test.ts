import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", async (orig) => ({
  ...(await orig<typeof import("../../lib/api")>()),
  mailRequestFetch: vi.fn(() => Promise.resolve()),
  mailCancelFetch: vi.fn(() => Promise.resolve()),
  mailRadioAbort: vi.fn(() => Promise.resolve()),
  mailRequestGap: vi.fn(() => Promise.resolve()),
  mailGaps: vi.fn(() => Promise.resolve([])),
  mailBoardFull: vi.fn(() => Promise.resolve({ titles: 150, seconds: 720 })),
  mailBoardFullStart: vi.fn(() => Promise.resolve({ titles: 150, seconds: 720 })),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  mailLoadOlder: vi.fn(() => Promise.resolve(3)),
  mailList: vi.fn(() => Promise.resolve([])),
  mailGet: vi.fn(),
  mailGroups: vi.fn(() => Promise.resolve([])),
  mailSubscribe: vi.fn(() => Promise.resolve()),
  mailMarkRead: vi.fn(() => Promise.resolve()),
  mailStatus: vi.fn(() => new Promise(() => {})),
  mailRouteSetEnabled: vi.fn(),
  mailUpdateOutbox: vi.fn(() => Promise.resolve()),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import MailReader from "./MailReader.svelte";
import MailList from "./MailList.svelte";
import MailView from "./MailView.svelte";
import GroupsDialog from "./GroupsDialog.svelte";
import {
  mailBoardFull,
  mailBoardFullStart,
  mailGaps,
  mailGet,
  mailList,
  mailLoadOlder,
  mailCancelFetch,
  mailRadioAbort,
  mailRequestFetch,
  mailRequestGap,
  mailSubscribe,
  mailSyncNow,
  type MailMessage,
  type MailStatus,
  type RouteStatus,
} from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { closeDraft, mailState, MAIL_DEFAULTS, resetMailViewMemory } from "../../lib/mail";
import { get } from "svelte/store";
import { notice, settings, transferRates, transfers, view } from "../../lib/stores";

const msg = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 42,
  own_call: "OE2WAO",
  folder: "board",
  board: "ampr.bbs.oevsv",
  remote_id: "B1",
  article_no: 108,
  from_addr: "oe7zyu@oe7xlr",
  to_addr: "oevsv@oe",
  subject: "Rundspruch",
  date_ms: Date.UTC(2026, 10, 20, 12, 0),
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

const bereit: RouteStatus = { configured: true, enabled: true, state: "active", detail: null };
const aus: RouteStatus = { configured: true, enabled: false, state: "idle", detail: null };

function status(tcp: RouteStatus, radio: RouteStatus = bereit, over: Partial<MailStatus> = {}): MailStatus {
  return {
    running: false,
    last_ok_ms: null,
    last_report: null,
    counts: { inbox_unread: 0, outbox: 0, boards: [["ampr.bbs.oevsv", 0]] },
    enabled: true,
    has_password: true,
    note: null,
    tcp,
    radio,
    ...over,
  } as MailStatus;
}

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}

const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T | null;
const klick = (sel: string) => (q<HTMLButtonElement>(sel) as HTMLButtonElement).click();

function einhaengen<P extends Record<string, unknown>>(comp: never, props: P) {
  const target = document.body.appendChild(document.createElement("div"));
  return mount(comp, { target, props } as never);
}

beforeEach(() => {
  document.body.innerHTML = "";
  vi.clearAllMocks();
  // Ohne eigene Vorgabe: die Mail so, wie die Liste sie zeigt (Datenbank ohne Text).
  vi.mocked(mailGet).mockImplementation(async (id: number) => ((await vi.mocked(mailList).getMockImplementation()?.("OE2WAO", "board", "", "")) ?? []).find((x) => x.id === id) ?? msg({ id }));
  setLang("de");
  closeDraft();
  resetMailViewMemory();
  view.set("mail");
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", mail: { ...MAIL_DEFAULTS, host: "box.example", radio: { ...MAIL_DEFAULTS.radio, enabled: true, box_call: "OE2XZR-8" } }, profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
  } as never);
  mailState.set(status(aus));
});

describe("Leseansicht ohne Text", () => {
  const leser = (m: MailMessage) => einhaengen(MailReader as never, { message: m, onreply: () => {} });

  it("ohne Text und ohne nutzbares TCP: Hinweis und beide Knöpfe", async () => {
    const c = leser(msg());
    await warten();
    expect(q('[data-testid="in-box"]')?.textContent).toContain("Inhalt liegt in der Box");
    expect(q('[data-action="radio-fetch"]')).not.toBeNull();
    expect(q('[data-action="radio-fetch-now"]')).not.toBeNull();
    unmount(c);
  });

  it("mit Text: keine Knöpfe", async () => {
    const c = leser(msg({ body: "Hallo" }));
    await warten();
    expect(q('[data-action="radio-fetch"]')).toBeNull();
    unmount(c);
  });

  it("TCP aktiv: keine Knöpfe (NNTP lädt)", async () => {
    mailState.set(status(bereit));
    const c = leser(msg());
    await warten();
    expect(q('[data-action="radio-fetch"]')).toBeNull();
    unmount(c);
  });

  it("TCP gescheitert: Knöpfe erscheinen", async () => {
    mailState.set(status({ ...bereit, state: "failed", detail: "x" }));
    const c = leser(msg());
    await warten();
    expect(q('[data-action="radio-fetch"]')).not.toBeNull();
    unmount(c);
  });

  it("Über Funk holen: Befehl mit ID, danach vorgemerkt", async () => {
    const c = leser(msg());
    await warten();
    klick('[data-action="radio-fetch"]');
    await warten();
    expect(mailRequestFetch).toHaveBeenCalledWith(42, false);
    expect(q('[data-testid="fetch-pending"]')?.textContent).toContain("vorgemerkt");
    expect(q('[data-action="radio-fetch"]')).toBeNull();
    unmount(c);
  });

  it("Jetzt holen: now = true", async () => {
    const c = leser(msg());
    await warten();
    klick('[data-action="radio-fetch-now"]');
    await warten();
    expect(mailRequestFetch).toHaveBeenCalledWith(42, true);
    unmount(c);
  });

  it("schon vorgemerkt: Kennzeichen statt Vormerken, Jetzt holen bleibt", async () => {
    const c = leser(msg({ fetch_pending: true }));
    await warten();
    expect(q('[data-testid="fetch-pending"]')).not.toBeNull();
    expect(q('[data-action="radio-fetch"]')).toBeNull();
    klick('[data-action="radio-fetch-now"]');
    await warten();
    expect(mailRequestFetch).toHaveBeenCalledWith(42, true);
    unmount(c);
  });

  it("vorgemerkt und Funk läuft: Fortschritt statt Jetzt holen, Abbrechen hebt auf und bricht ab", async () => {
    mailState.set(status(aus, { ...bereit, state: "running" }, { progress: { phase: "radio_fetch", done: 0, total: 2 } }));
    const c = leser(msg({ fetch_pending: true }));
    await warten();
    expect(q('[data-testid="fetch-running"]')?.textContent).toContain("Mail 1 von 2");
    expect(q('[data-action="radio-fetch-now"]')).toBeNull();
    expect(q('[data-testid="fetch-pending"]')).toBeNull();
    klick('[data-action="radio-fetch-abort"]');
    await warten();
    expect(mailCancelFetch).toHaveBeenCalledWith(42);
    expect(mailRadioAbort).toHaveBeenCalled();
    unmount(c);
  });

  it("vorgemerkt, kein Lauf: Vormerkung aufheben ohne Abbruch", async () => {
    const c = leser(msg({ fetch_pending: true }));
    await warten();
    klick('[data-action="radio-fetch-cancel"]');
    await warten();
    expect(mailCancelFetch).toHaveBeenCalledWith(42);
    expect(mailRadioAbort).not.toHaveBeenCalled();
    unmount(c);
  });

  it("Binärmail: nur auf Wunsch mit Rückfrage, dann Fortschritt mit Bytes", async () => {
    const c = leser(msg({ subject: "(BIN) test2" }));
    await warten();
    expect(q('[data-testid="fetch-binary"]')?.textContent).toContain("DIDADIT");
    expect(q('[data-action="radio-fetch"]')).toBeNull();
    expect(q('[data-action="radio-fetch-now"]')).toBeNull();
    klick('[data-action="radio-fetch-bin"]');
    await warten();
    expect(q('[data-testid="fetch-bin-confirm"]')?.textContent).toContain("Minuten");
    expect(mailRequestFetch).not.toHaveBeenCalled();
    klick('[data-action="radio-fetch-bin-ok"]');
    await warten();
    expect(mailRequestFetch).toHaveBeenCalledWith(42, true);
    // Übertragung läuft in der Mail-Sitzung 7.
    transfers.set({ 7: { protocol: "didadit", direction: "rx", name: "a.zip", path: "", size: 57_000, done: 23_000, state: "running", crc_ok: null, message: null, resumable: false } as never });
    transferRates.set({ 7: 80 });
    mailState.set(status(aus, { ...bereit, state: "running" }, { radio_session: 7 }));
    await warten();
    const t = q('[data-testid="fetch-running"]')?.textContent ?? "";
    expect(t).toContain("40 %");
    expect(t).toContain("noch ca. 7 Min.");
    expect(q('[data-action="radio-fetch-abort"]')).not.toBeNull();
    transfers.set({});
    unmount(c);
  });

  it("Fehler beim Vormerken wird gezeigt, Knopf bleibt", async () => {
    vi.mocked(mailRequestFetch).mockRejectedValueOnce("Funkweg ist aus");
    const c = leser(msg());
    await warten();
    klick('[data-action="radio-fetch-now"]');
    await warten();
    expect(q('[role="alert"]')?.textContent).toContain("Funkweg ist aus");
    expect(q('[data-action="radio-fetch"]')).not.toBeNull();
    unmount(c);
  });
});

describe("Lücken in der Rubrikliste", () => {
  it("Lückenzeile zeigt hi-lo+1 und ruft mailRequestGap", async () => {
    const onGap = vi.fn();
    const items = [msg({ id: 1, article_no: 30 }), msg({ id: 2, article_no: 5 })];
    const c = einhaengen(MailList as never, {
      items,
      folder: "board",
      selected: null,
      loaded: true,
      onopen: () => {},
      gaps: [{ board: "ampr.bbs.oevsv", lo: 10, hi: 24, want: 0 }],
      ongap: onGap,
    });
    await warten();
    const zeilen = [...document.querySelectorAll(".mitems > *")];
    expect(zeilen[1].getAttribute("data-gap")).toBe("10");
    expect(zeilen[1].textContent).toContain("15 Titel nicht geholt");
    (zeilen[1] as HTMLButtonElement).click();
    expect(onGap).toHaveBeenCalledWith({ board: "ampr.bbs.oevsv", lo: 10, hi: 24, want: 0 });
    unmount(c);
  });

  it("MailView: Klick auf Lücke merkt vor (kein TCP), nur Funk", async () => {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, article_no: 30, body: null })]);
    vi.mocked(mailGaps).mockResolvedValue([{ board: "ampr.bbs.oevsv", lo: 10, hi: 24, want: 0 }]);
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    expect(mailGaps).toHaveBeenLastCalledWith("OE2WAO", "ampr.bbs.oevsv");
    klick("[data-gap]");
    await warten();
    expect(mailRequestGap).toHaveBeenCalledWith("OE2WAO", "ampr.bbs.oevsv", 10, false, false);
    expect(mailSyncNow).not.toHaveBeenCalled();
    unmount(c);
  });

  it("MailView: bei aktivem TCP stößt die Lücke zusätzlich den TCP-Abgleich an", async () => {
    mailState.set(status(bereit));
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, article_no: 30 })]);
    vi.mocked(mailGaps).mockResolvedValue([{ board: "ampr.bbs.oevsv", lo: 10, hi: 24, want: 0 }]);
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick("[data-gap]");
    await warten();
    expect(mailRequestGap).toHaveBeenCalledWith("OE2WAO", "ampr.bbs.oevsv", 10, false, false);
    expect(mailSyncNow).toHaveBeenCalledWith("OE2WAO", "tcp");
    unmount(c);
  });
});

describe("Verzeichnis vollständig holen", () => {
  async function menue(): Promise<ReturnType<typeof mount>> {
    const c = einhaengen(MailView as never, {});
    await warten();
    q("[data-board]")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    await warten();
    return c;
  }

  it("ohne TCP: Dialog mit Titeln und Schätzung; Holen startet", async () => {
    const c = await menue();
    klick('[data-action="board-full"]');
    await warten();
    expect(mailBoardFull).toHaveBeenCalledWith("OE2WAO", "ampr.bbs.oevsv");
    const d = q('[data-testid="full-dialog"]')!;
    expect(d.textContent).toContain("150 Titel");
    expect(d.textContent).toContain("etwa 12 min Funkzeit bei 1200 Bd");
    expect(mailBoardFullStart).not.toHaveBeenCalled();
    klick('[data-action="full-go"]');
    await warten();
    expect(mailBoardFullStart).toHaveBeenCalledWith("OE2WAO", "ampr.bbs.oevsv");
    expect(q('[data-testid="full-dialog"]')).toBeNull();
    unmount(c);
  });

  it("Abbrechen startet nichts", async () => {
    const c = await menue();
    klick('[data-action="board-full"]');
    await warten();
    klick('[data-action="full-cancel"]');
    await warten();
    expect(mailBoardFullStart).not.toHaveBeenCalled();
    expect(q('[data-testid="full-dialog"]')).toBeNull();
    unmount(c);
  });

  it("über TCP: ohne Dialog, lädt über NNTP", async () => {
    mailState.set(status(bereit));
    vi.mocked(mailLoadOlder).mockReset().mockResolvedValueOnce(5).mockResolvedValueOnce(2).mockResolvedValueOnce(0);
    const c = await menue();
    klick('[data-action="board-full"]');
    await warten();
    expect(q('[data-testid="full-dialog"]')).toBeNull();
    expect(mailBoardFull).not.toHaveBeenCalled();
    expect(mailLoadOlder).toHaveBeenCalledTimes(3);
    expect(mailLoadOlder).toHaveBeenCalledWith("OE2WAO", "ampr.bbs.oevsv");
    expect(get(notice)?.key).toBe("mail_loaded_older");
    unmount(c);
  });
});

describe("Rubrik eintippen", () => {
  it("OEVSV und VEREINE/OEVSV abonnieren die NNTP-Namen", async () => {
    const c = einhaengen(GroupsDialog as never, { onclose: () => {} });
    await warten();
    const feld = q<HTMLInputElement>("#mg-manual")!;
    feld.value = "VEREINE/OEVSV";
    feld.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    klick('[data-action="mg-add"]');
    await warten();
    expect(mailSubscribe).toHaveBeenCalledWith("OE2WAO", "ampr.bbs.vereine.oevsv", true, 30);
    expect(feld.value).toBe("");
    unmount(c);
  });

  it("leere Eingabe: Knopf gesperrt", async () => {
    const c = einhaengen(GroupsDialog as never, { onclose: () => {} });
    await warten();
    expect(q<HTMLButtonElement>('[data-action="mg-add"]')!.disabled).toBe(true);
    unmount(c);
  });
});

describe("Postausgang: wartet auf TCP", () => {
  it("Mail mit Anhang im Postausgang ohne nutzbares TCP trägt das Kennzeichen", async () => {
    const items = [msg({ id: 1, folder: "outbox", has_attachment: true }), msg({ id: 2, folder: "outbox", has_attachment: false })];
    const c = einhaengen(MailList as never, { items, folder: "outbox", selected: null, loaded: true, onopen: () => {} });
    await warten();
    expect(document.querySelectorAll('[data-tag="wait-tcp"]').length).toBe(1);
    unmount(c);
  });

  it("mit nutzbarem TCP: kein Kennzeichen", async () => {
    mailState.set(status(bereit));
    const items = [msg({ id: 1, folder: "outbox", has_attachment: true })];
    const c = einhaengen(MailList as never, { items, folder: "outbox", selected: null, loaded: true, onopen: () => {} });
    await warten();
    expect(q('[data-tag="wait-tcp"]')).toBeNull();
    unmount(c);
  });
});

describe("Rückmeldungen und Warten auf den Text", () => {
  async function artikelOeffnen() {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1 })]);
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick("[data-mail='1']");
    await warten();
    // Öffnen liest nur die Datenbank (kein NNTP ohne TCP).
    expect(mailGet).toHaveBeenCalledWith(1, false);
    vi.mocked(mailGet).mockClear();
    return c;
  }

  it("Lauf hebt die Vormerkung auf (z. B. Binärmail): Leser zeigt den neuen Stand, Auswahl bleibt", async () => {
    const c = await artikelOeffnen();
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, fetch_pending: true })]);
    klick('[data-action="radio-fetch-now"]');
    await warten();
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, fetch_pending: false, subject: "(BIN) Bild" })]);
    vi.mocked(mailGet).mockResolvedValue(msg({ id: 1, subject: "(BIN) Bild" }));
    mailState.set(status(aus, bereit, { last_ok_ms: 9 }));
    await warten();
    expect(q('[data-testid="fetch-binary"]')).not.toBeNull();
    expect(q('[data-testid="fetch-pending"]')).toBeNull();
    expect(q("[data-mail='1']")?.getAttribute("aria-current")).toBe("true");
    unmount(c);
  });

  it("Jetzt holen: Lauf endet ohne je gesehenes „vorgemerkt“ -> Text wird einmal nachgeladen", async () => {
    const c = await artikelOeffnen();
    klick('[data-action="radio-fetch-now"]');
    await warten();
    expect(mailGet).not.toHaveBeenCalled();
    vi.mocked(mailGet).mockResolvedValue(msg({ id: 1, body: "Geholter Text" }));
    mailState.set(status(aus, bereit, { running: true }));
    await warten();
    expect(mailGet).not.toHaveBeenCalled();
    mailState.set(status(aus, bereit, { running: false }));
    await warten();
    expect(mailGet).toHaveBeenCalledTimes(1);
    expect(mailGet).toHaveBeenCalledWith(1);
    expect(q(".mbody")?.textContent).toContain("Geholter Text");
    mailState.set(status(aus, bereit, { running: false }));
    await warten();
    expect(mailGet).toHaveBeenCalledTimes(1);
    unmount(c);
  });

  it("Liste zeigt „vorgemerkt“ und dann nicht mehr -> Text wird nachgeladen", async () => {
    const c = await artikelOeffnen();
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, fetch_pending: true })]);
    klick('[data-action="radio-fetch"]');
    await warten();
    expect(mailGet).not.toHaveBeenCalled();
    vi.mocked(mailGet).mockResolvedValue(msg({ id: 1, body: "Text da" }));
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, fetch_pending: false })]);
    mailState.set(status(aus, bereit, { last_ok_ms: 5 }));
    await warten();
    expect(mailGet).toHaveBeenCalledTimes(1);
    expect(q(".mbody")?.textContent).toContain("Text da");
    unmount(c);
  });

  const geholt = (over: Partial<MailMessage> = {}) =>
    msg({
      id: 1,
      subject: "Bild",
      body: "Text zur Datei",
      attachments: [{ index: 0, name: "bild.jpg", mime: "image/jpeg", size: 10528, image: null }],
      ...over,
    });
  const lauf = (mail_id: number | null) =>
    status(aus, { ...bereit, state: "running" }, { radio_session: 7, progress: { phase: "radio_fetch", done: 0, total: 1, mail_id } });

  it("Binärmail fertig geholt: Text und Anhang statt „Beim nächsten Abgleich holen“", async () => {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, subject: "(BIN) Bild" })]);
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick("[data-mail='1']");
    await warten();
    klick('[data-action="radio-fetch-bin"]');
    await warten();
    klick('[data-action="radio-fetch-bin-ok"]');
    await warten();
    // Übertragung läuft: Vormerkung schon aufgehoben, Text noch nicht da.
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, subject: "(BIN) Bild" })]);
    vi.mocked(mailGet).mockResolvedValue(msg({ id: 1, subject: "(BIN) Bild" }));
    mailState.set(lauf(1));
    await warten();
    expect(q('[data-testid="fetch-running"]')).not.toBeNull();
    // Mail gespeichert (Betreff ohne „(BIN)“), der Lauf meldet sich noch ab.
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, subject: "Bild" })]);
    vi.mocked(mailGet).mockResolvedValue(geholt());
    mailState.set(lauf(null));
    await warten();
    expect(q(".mbody")?.textContent).toContain("Text zur Datei");
    expect(q('[data-action="radio-fetch"]')).toBeNull();
    expect(document.body.textContent).toContain("bild.jpg");
    mailState.set(status(aus, bereit, { last_ok_ms: 9 }));
    await warten();
    expect(q(".mbody")?.textContent).toContain("Text zur Datei");
    unmount(c);
  });

  it("Ansicht gewechselt während die Binärmail kommt: Fortschritt statt Knopf, danach der Text", async () => {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, subject: "(BIN) Bild" })]);
    let c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick("[data-mail='1']");
    await warten();
    klick('[data-action="radio-fetch-bin"]');
    await warten();
    klick('[data-action="radio-fetch-bin-ok"]');
    await warten();
    unmount(c);
    // Zurück in Mail, die Übertragung dieser Mail läuft (Vormerkung längst aufgehoben).
    mailState.set(lauf(1));
    c = einhaengen(MailView as never, {});
    await warten();
    expect(q('[data-testid="fetch-running"]')).not.toBeNull();
    expect(q('[data-action="radio-fetch-bin"]')).toBeNull();
    vi.mocked(mailGet).mockResolvedValue(geholt());
    mailState.set(status(aus, bereit, { last_ok_ms: 9 }));
    await warten();
    expect(q(".mbody")?.textContent).toContain("Text zur Datei");
    unmount(c);
  });

  it("Fehler beim Nachladen und bei mailGaps erscheinen im Fehlerbereich", async () => {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1 })]);
    vi.mocked(mailGaps).mockRejectedValueOnce("Lücken kaputt");
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    expect(q('[role="alert"]')?.textContent).toContain("Lücken kaputt");
    klick("[data-mail='1']");
    await warten();
    vi.mocked(mailGet).mockRejectedValue("Nachladen kaputt");
    klick('[data-action="radio-fetch-now"]');
    await warten();
    mailState.set(status(aus, bereit, { running: true }));
    await warten();
    mailState.set(status(aus, bereit, { running: false }));
    await warten();
    expect(q('[role="alert"]')?.textContent).toContain("Nachladen kaputt");
    unmount(c);
  });

  it("Lücke ohne TCP: sofortige Meldung „vorgemerkt“", async () => {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1, article_no: 30 })]);
    vi.mocked(mailGaps).mockResolvedValue([{ board: "ampr.bbs.oevsv", lo: 10, hi: 24, want: 0 }]);
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick("[data-gap]");
    await warten();
    expect(get(notice)?.key).toBe("mail_gap_queued");
    unmount(c);
  });
});

describe("Rubrik ohne TCP öffnen", () => {
  it("Artikel ohne Text: nur die Datenbank (kein NNTP), Leser zeigt den Hinweis", async () => {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1 })]);
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick("[data-mail='1']");
    await warten();
    expect(mailGet).toHaveBeenCalledWith(1, false);
    expect(q('[data-action="radio-fetch"]')).not.toBeNull();
    unmount(c);
  });

  it("über Funk geholter Beitrag: beim erneuten Öffnen steht der Text da (aus der Datenbank)", async () => {
    vi.mocked(mailList).mockResolvedValue([msg({ id: 1 }), msg({ id: 2, subject: "Anderer" })]);
    vi.mocked(mailGet).mockImplementation(async (id: number) => (id === 1 ? msg({ id: 1, body: "Text aus der Box" }) : msg({ id: 2, subject: "Anderer" })));
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-board="ampr.bbs.oevsv"]');
    await warten();
    klick("[data-mail='1']");
    await warten();
    expect(q(".mbody")?.textContent).toContain("Text aus der Box");
    klick("[data-mail='2']");
    await warten();
    klick("[data-mail='1']");
    await warten();
    expect(q(".mbody")?.textContent).toContain("Text aus der Box");
    expect(q('[data-action="radio-fetch"]')).toBeNull();
    unmount(c);
  });
});

describe("Postausgang: Anhang über Funk", () => {
  const ausgang = (over: Partial<MailMessage> = {}) =>
    msg({
      id: 5,
      folder: "outbox",
      board: "",
      to_addr: "OE1ABC",
      subject: "Bild",
      body: "Hallo",
      has_attachment: true,
      attachments: [{ index: 0, name: "bild.jpg", mime: "image/jpeg", size: 10528, image: null }],
      ...over,
    });

  it("Freigabe hält die Auswahl, zeigt den Fortschritt; gesendet: Formular zu", async () => {
    vi.mocked(mailList).mockResolvedValue([ausgang()]);
    vi.mocked(mailGet).mockResolvedValue(ausgang());
    const c = einhaengen(MailView as never, {});
    await warten();
    klick('[data-folder="outbox"]');
    await warten();
    klick("[data-mail='5']");
    await warten();
    klick('[data-action="radio-send"]');
    await warten();
    vi.mocked(mailList).mockResolvedValue([ausgang({ fetch_pending: true })]);
    vi.mocked(mailGet).mockResolvedValue(ausgang({ fetch_pending: true }));
    klick('[data-action="radio-send-ok"]');
    await warten();
    expect(mailRequestFetch).toHaveBeenCalledWith(5, true);
    expect(q("[data-mail='5']")?.getAttribute("aria-current")).toBe("true");
    expect(q('[data-hint="radio-released"]')).not.toBeNull();
    // Lauf sendet diese Mail
    mailState.set(status(aus, { ...bereit, state: "running" }, { radio_session: 7, progress: { phase: "radio_send", done: 0, total: 1, mail_id: 5 } }));
    await warten();
    expect(q('[data-testid="radio-sending"]')).not.toBeNull();
    // gesendet: nicht mehr im Postausgang, Formular weg
    vi.mocked(mailList).mockResolvedValue([]);
    mailState.set(status(aus, bereit, { last_ok_ms: 9 }));
    await warten();
    expect(q("form.compose")).toBeNull();
    expect(q('[data-testid="radio-sending"]')).toBeNull();
    unmount(c);
  });
});
