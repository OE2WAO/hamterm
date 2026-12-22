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
import Rail from "../Rail.svelte";
import { mailList, mailGet, mailQueue, mailSyncNow, type MailMessage, type MailStatus } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { closeDraft, mailCall, mailOverviewStore, mailSettingsCall, mailStates, resetMailViewMemory } from "../../lib/mail";
import { notice, settings, settingsPanel, view } from "../../lib/stores";

const mailSet = (host: string, tcp = true) => ({
  host, tcp_enabled: tcp, user: "", pop3_port: 8110, smtp_port: 8025, nntp_port: 8119, home_bbs: "", interval_min: 15, charset: "latin1",
  radio: { enabled: false, port: 0, box_call: "", via: "", box_type: "openbcm", interval_min: 30, board_titles: 30 },
});

function zweiRufzeichen(xklHost = "box.example", xklTcp = true) {
  settings.set({
    station: { default_profile: 1 },
    calls: [
      { call: "OE2WAO", mail: mailSet("box.example"), profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] },
      { call: "OE2XKL", mail: mailSet(xklHost, xklTcp), profiles: [{ id: 2, label: "", ssids: [1], ports: [] }] },
    ],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
  } as never);
}

const msg = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 1, own_call: "OE2WAO", folder: "inbox", board: "", remote_id: "X1", article_no: null, from_addr: "oe2xzr@oe2xzr", to_addr: "oe2wao@oe2xzr",
  subject: "Treffen", date_ms: 0, size: 10, lines: 1, body: "Hallo", unread: false, delete_pending: false, gone: false, error: null, created_ms: 0,
  held: false, has_raw: false, ...over,
});

const stat = (call: string, unread: number): MailStatus => ({
  call, running: false, last_ok_ms: null, last_report: null, counts: { inbox_unread: unread, outbox: 0, boards: [] }, enabled: true, has_password: true, note: null,
}) as MailStatus;

const warten = async () => {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
};
const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T | null;
const klick = (sel: string) => (q<HTMLButtonElement>(sel) as HTMLButtonElement).click();

/** Postfach wählen (Schlüssel `RUFZEICHEN|konto`). */
function waehlen(key: string) {
  const sel = q<HTMLSelectElement>("[data-mailbox]")!;
  sel.value = key;
  sel.dispatchEvent(new Event("change", { bubbles: true }));
}

describe("Mail je Rufzeichen (Oberfläche)", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    try {
      localStorage.clear();
    } catch {
      // egal
    }
    zweiRufzeichen();
    mailCall.set("");
    mailStates.set({});
    mailOverviewStore.set([
      { call: "OE2WAO", configured: true, unread: 3, running: false },
      { call: "OE2XKL", configured: true, unread: 2, running: false },
    ]);
    mailSettingsCall.set(null);
    notice.set(null);
    view.set("mail");
    closeDraft();
    resetMailViewMemory();
    for (const f of [mailList, mailGet, mailQueue, mailSyncNow]) vi.mocked(f).mockClear();
    vi.mocked(mailList).mockImplementation(() => Promise.resolve([]));
    vi.mocked(mailQueue).mockImplementation(() => Promise.resolve(7));
  });
  const einhaengen = () => mount(MailView, { target: document.body.appendChild(document.createElement("div")) });

  it("Auswahl zeigt Postfächer mit Zählern, nicht eingerichtet mit Link", async () => {
    zweiRufzeichen("");
    mailOverviewStore.set([
      { call: "OE2WAO", configured: true, unread: 3, running: false },
      { call: "OE2XKL", configured: false, unread: 0, running: false },
    ]);
    const c = einhaengen();
    await warten();
    const opts = [...document.querySelectorAll("[data-mailbox] option")].map((o) => o.textContent);
    expect(opts).toEqual(["OE2WAO · PR-Box (3 ungelesen)", "OE2XKL · nicht eingerichtet"]);
    waehlen("OE2XKL|none");
    await warten();
    expect(q("[data-mail-not-setup]")).not.toBeNull();
    klick('[data-action="setup"]');
    expect(get(mailSettingsCall)).toBe("OE2XKL");
    expect(get(settingsPanel)).toBe("mail");
    expect(get(view)).toBe("settings");
    unmount(c);
  });

  it("ein einziges Postfach steht fest da", async () => {
    mailOverviewStore.set([{ call: "OE2WAO", configured: true, unread: 3, running: false }]);
    settings.update((s) => ({ ...s!, calls: [s!.calls[0]] }));
    const c = einhaengen();
    await warten();
    expect(q("select[data-mailbox]")).toBeNull();
    expect(q("[data-mailbox-fixed]")?.textContent).toBe("OE2WAO · PR-Box (3 ungelesen)");
    unmount(c);
  });

  it("Wechsel des Rufzeichens lädt Liste mit call, Abgleichen nur für das gewählte", async () => {
    const c = einhaengen();
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "inbox", "", "");
    waehlen("OE2XKL|prbox");
    await warten();
    expect(mailList).toHaveBeenLastCalledWith("OE2XKL", "inbox", "", "");
    expect(get(mailCall)).toBe("OE2XKL");
    klick('[data-action="sync"]');
    expect(mailSyncNow).toHaveBeenCalledTimes(1);
    expect(mailSyncNow).toHaveBeenCalledWith("OE2XKL");
    unmount(c);
  });

  it("reply_queues_for_mail_call_without_route", async () => {
    zweiRufzeichen("box.example", false);
    const m = msg({ own_call: "OE2XKL" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    mailCall.set("OE2XKL");
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="reply"]');
    await warten();
    expect(q("[data-mail-from]")?.textContent).toBe("Von: OE2XKL");
    (q<HTMLTextAreaElement>("#mc-body") as HTMLTextAreaElement).value = "ok";
    q("#mc-body")!.dispatchEvent(new Event("input", { bubbles: true }));
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(vi.mocked(mailQueue).mock.calls[0][0]).toBe("OE2XKL");
    expect(get(notice)?.key).toBe("ml_queued_no_route");
    unmount(c);
  });

  it("Antwort geht vom Rufzeichen der Mail, auch wenn ein anderes gewählt ist", async () => {
    const m = msg({ own_call: "OE2XKL" });
    vi.mocked(mailList).mockResolvedValue([m]);
    vi.mocked(mailGet).mockResolvedValue(m);
    mailCall.set("OE2WAO");
    const c = einhaengen();
    await warten();
    klick(".mitem");
    await warten();
    klick('[data-action="reply"]');
    await warten();
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    // Betreff/Empfänger gefüllt, Text leer ist erlaubt: eingereiht mit dem Rufzeichen der Mail
    const call = vi.mocked(mailQueue).mock.calls[0]?.[0];
    expect(call).toBe("OE2XKL");
    unmount(c);
  });

  it("Seitenleiste summiert über alle Rufzeichen", async () => {
    const target = document.createElement("div");
    const c = mount(Rail, { target });
    await tick();
    expect(target.querySelector('[data-testid="mail-badge"]')?.textContent).toBe("5");
    mailStates.set({ OE2WAO: stat("OE2WAO", 1) });
    await tick();
    expect(target.querySelector('[data-testid="mail-badge"]')?.textContent).toBe("3");
    unmount(c);
  });
});

describe("gemerkte Auswahl", () => {
  beforeEach(() => {
    zweiRufzeichen();
    try {
      localStorage.clear();
    } catch {
      // egal
    }
  });

  it("gewählt wird gemerkt, ungültig fällt auf das Standard-Rufzeichen", async () => {
    mailCall.set("oe2xkl");
    expect(get(mailCall)).toBe("OE2XKL");
    expect(localStorage.getItem("hamterm.mail.call")).toBe("OE2XKL");
    const cfg = get(settings);
    for (const [gemerkt, erwartet] of [["OE2XKL", "OE2XKL"], ["DL1ABC", "OE2WAO"]] as const) {
      localStorage.setItem("hamterm.mail.call", gemerkt);
      vi.resetModules();
      const m = await import("../../lib/mail");
      const st = await import("../../lib/stores");
      st.settings.set(cfg);
      expect(get(m.mailCall)).toBe(erwartet);
    }
  });
});
