// Auswahl „Postfach“ in MAIL: PR-Box und Winlink je Rufzeichen als eigene Einträge; Ordnerspalte je Postfach.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  renderTextPreview: vi.fn(() => Promise.resolve({ text: "", unknown: [] })),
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
  mailFilesInfo: vi.fn(() => Promise.resolve([])),
  winlinkStatus: vi.fn(() => new Promise(() => {})),
  onWinlinkEvent: vi.fn(() => Promise.resolve(() => {})),
  winlinkSyncNow: vi.fn(() => Promise.resolve()),
  winlinkAbort: vi.fn(() => Promise.resolve()),
  winlinkQueue: vi.fn(() => Promise.resolve(9)),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import MailView from "./MailView.svelte";
import { mailList } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { closeDraft, composeRequest, mailCall, mailOverviewStore, mailState, mailStates, mailViewMemory, resetMailViewMemory, winlinkStates } from "../../lib/mail";
import { notice, settings, view } from "../../lib/stores";

const mailSet = (host: string) => ({ host, user: "", pop3_port: 8110, smtp_port: 8025, nntp_port: 8119, home_bbs: "", interval_min: 15, charset: "latin1" });
const wlSet = (enabled: boolean) => ({ enabled, call: "", host: "cms.winlink.org", port: 8772, interval_min: 0 });

type Ruf = { call: string; pr: boolean; wl: boolean | null };

function einstellungen(rufe: Ruf[], emergency = true) {
  settings.set({
    station: { default_profile: 1 },
    calls: rufe.map((r, i) => ({
      call: r.call,
      mail: mailSet(r.pr ? "prbox.oe2xzr.hamnet.radio" : ""),
      ...(r.wl === null ? {} : { winlink: wlSet(r.wl) }),
      profiles: [{ id: i + 1, label: "", ssids: [1], ports: [] }],
    })),
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
    advanced: { emergency: { enabled: emergency, legal_ack_at: 1 } },
  } as never);
}

// Eigene Rufzeichen sind Grundrufzeichen (SSIDs gehören zu Profilen), daher OE2XKL/OE2XYZ statt OE2WAO-1/-2.
const STANDARD: Ruf[] = [
  { call: "OE2WAO", pr: true, wl: true },
  { call: "OE2XKL", pr: true, wl: null },
];

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}

const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T | null;
const klick = (sel: string) => (q<HTMLButtonElement>(sel) as HTMLButtonElement).click();
const werte = () => [...document.querySelectorAll<HTMLOptionElement>("select[data-mailbox] option")].map((o) => o.value);

function postfach(key: string) {
  const sel = q<HTMLSelectElement>("select[data-mailbox]")!;
  sel.value = key;
  sel.dispatchEvent(new Event("change", { bubbles: true }));
}

describe("MAIL: Auswahl „Postfach“", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    try {
      localStorage.clear();
    } catch {
      // egal
    }
    einstellungen(STANDARD);
    mailCall.set("OE2WAO");
    mailOverviewStore.set([]);
    mailStates.set({});
    mailState.set(null);
    winlinkStates.set({});
    notice.set(null);
    view.set("mail");
    closeDraft();
    resetMailViewMemory();
    composeRequest.set(null);
    vi.clearAllMocks();
    vi.mocked(mailList).mockImplementation(() => Promise.resolve([]));
  });

  const einhaengen = () => mount(MailView, { target: document.body.appendChild(document.createElement("div")) });

  it("Auswahl zeigt Postfächer je Rufzeichen", async () => {
    const c = einhaengen();
    await warten();
    expect(document.querySelectorAll("select[data-mailbox] optgroup").length).toBe(2);
    expect([...document.querySelectorAll("select[data-mailbox] optgroup")].map((g) => g.getAttribute("label"))).toEqual(["OE2WAO", "OE2XKL"]);
    expect(werte()).toEqual(["OE2WAO|prbox", "OE2WAO|winlink", "OE2XKL|prbox"]);
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2WAO|prbox");
    // Texte: Konto und (ohne Zähler) ohne Klammer.
    expect(q('option[value="OE2WAO|prbox"]')?.textContent).toBe("OE2WAO · PR-Box");
    expect(q('option[value="OE2WAO|winlink"]')?.textContent).toBe("OE2WAO · Winlink");
    // Mit Zähler in Klammern.
    mailStates.set({ OE2WAO: { call: "OE2WAO", running: false, last_ok_ms: null, last_report: null, counts: { inbox_unread: 3, outbox: 0, boards: [] }, enabled: true, has_password: true, note: null } as never });
    await warten();
    expect(q('option[value="OE2WAO|prbox"]')?.textContent).toBe("OE2WAO · PR-Box (3 ungelesen)");
    unmount(c);
  });

  it("ein einziges Postfach steht fest da", async () => {
    einstellungen([{ call: "OE2WAO", pr: true, wl: null }]);
    const c = einhaengen();
    await warten();
    expect(q("select[data-mailbox]")).toBeNull();
    expect(q("[data-mailbox-fixed]")?.textContent).toBe("OE2WAO · PR-Box");
    unmount(c);
  });

  it("Winlink gewählt: nur Winlink-Ordner", async () => {
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2WAO|winlink");
    expect(q("[data-wl-folder]")).not.toBeNull();
    expect(q("[data-folder]")).toBeNull();
    expect(q("[data-board]")).toBeNull();
    expect(q('[data-action="send-7plus"]')).toBeNull();
    expect(q('[data-route="telnet"]')).not.toBeNull();
    expect(q('[data-route="tcp"]')).toBeNull();
    expect(mailList).toHaveBeenLastCalledWith("OE2WAO", "inbox", "", "", "winlink");
    unmount(c);
  });

  it("PR-Box gewählt: keine Winlink-Ordner", async () => {
    const c = einhaengen();
    await warten();
    expect(q('[data-folder="inbox"]')).not.toBeNull();
    expect(q("[data-wl-folder]")).toBeNull();
    expect(q('[data-route="tcp"]')).not.toBeNull();
    expect(q('[data-route="telnet"]')).toBeNull();
    // Keine Konto-Überschriften mehr in der Spalte.
    expect(q("[data-account-group]")).toBeNull();
    unmount(c);
  });

  it("Anderes Rufzeichen, Winlink-Postfach", async () => {
    einstellungen([
      { call: "OE2WAO", pr: true, wl: true },
      { call: "OE2XKL", pr: true, wl: true },
    ]);
    const c = einhaengen();
    await warten();
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2WAO|prbox");
    postfach("OE2XKL|winlink");
    await warten();
    expect(get(mailCall)).toBe("OE2XKL");
    expect(mailViewMemory.account).toBe("winlink");
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2XKL|winlink");
    expect(q('[data-wl-folder="inbox"]')?.getAttribute("aria-current")).toBe("true");
    expect(mailList).toHaveBeenLastCalledWith("OE2XKL", "inbox", "", "", "winlink");
    unmount(c);
  });

  it("Winlink-Postfach verschwindet", async () => {
    const c = einhaengen();
    await warten();
    postfach("OE2WAO|winlink");
    await warten();
    expect(q("[data-wl-folder]")).not.toBeNull();
    einstellungen(STANDARD, false);
    await warten();
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2WAO|prbox");
    expect(q('[data-folder="inbox"]')).not.toBeNull();
    expect(q("[data-wl-folder]")).toBeNull();
    unmount(c);
  });

  it("Nicht eingerichtet wählbar", async () => {
    einstellungen([...STANDARD, { call: "OE2XYZ", pr: false, wl: null }]);
    const c = einhaengen();
    await warten();
    expect(werte()).toContain("OE2XYZ|none");
    expect(q('option[value="OE2XYZ|none"]')?.textContent).toBe("OE2XYZ · nicht eingerichtet");
    postfach("OE2XYZ|none");
    await warten();
    expect(get(mailCall)).toBe("OE2XYZ");
    expect(q("[data-mail-not-setup]")).not.toBeNull();
    expect(q('[data-action="setup"]')).not.toBeNull();
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2XYZ|none");
    // Von dort zurück wählbar.
    postfach("OE2WAO|winlink");
    await warten();
    expect(q("[data-mail-not-setup]")).toBeNull();
    expect(q("[data-wl-folder]")).not.toBeNull();
    unmount(c);
  });

  it("Notfall aus: kein Winlink in der Auswahl, auch mit Mails", async () => {
    einstellungen(STANDARD, false);
    winlinkStates.set({
      OE2WAO: { account: "winlink", call: "OE2WAO", running: false, enabled: false, has_password: true, last_ok_ms: 1, last_report: null, counts: { inbox_unread: 4, outbox: 1, boards: [] }, note: null,
        routes: { telnet: { configured: false, enabled: false, state: "idle", detail: null }, packet: { configured: false, enabled: false, state: "idle", detail: null } } } as never,
    });
    mailOverviewStore.set([{ call: "OE2WAO", configured: true, unread: 0, running: false, winlink_visible: true, unread_winlink: 4 } as never]);
    const c = einhaengen();
    await warten();
    expect(werte()).toEqual(["OE2WAO|prbox", "OE2XKL|prbox"]);
    expect(q("[data-wl-folder]")).toBeNull();
    unmount(c);
  });

  it("Veraltete Übersicht „nicht eingerichtet“: PR-Box aus den Einstellungen gilt", async () => {
    mailOverviewStore.set([
      { call: "OE2WAO", configured: false, unread: 0, running: false },
      { call: "OE2XKL", configured: false, unread: 0, running: false },
    ] as never);
    const c = einhaengen();
    await warten();
    expect(q("[data-mail-not-setup]")).toBeNull();
    expect(q('[data-folder="inbox"]')).not.toBeNull();
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2WAO|prbox");
    unmount(c);
  });

  it("Rückfrage abgebrochen: Rufzeichen und Auswahl bleiben", async () => {
    einstellungen([
      { call: "OE2WAO", pr: true, wl: true },
      { call: "OE2XKL", pr: true, wl: true },
    ]);
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    const betreff = q<HTMLInputElement>("#mc-subject")!;
    betreff.value = "Halb fertig";
    betreff.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    postfach("OE2XKL|winlink");
    await warten();
    expect(q('[role="alertdialog"]')).not.toBeNull();
    klick('[data-action="unsaved-no"]');
    await warten();
    expect(get(mailCall)).toBe("OE2WAO");
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2WAO|prbox");
    expect(q('[data-folder="inbox"]')).not.toBeNull();
    expect(q("form.compose")).not.toBeNull();
    // Späterer Wechsel des Rufzeichens auf anderem Weg nimmt das verworfene Wunschkonto nicht mit.
    closeDraft();
    await warten();
    postfach("OE2XKL|prbox");
    await warten();
    expect(get(mailCall)).toBe("OE2XKL");
    expect(mailViewMemory.account).toBe("prbox");
    unmount(c);
  });

  it("Offener geänderter Entwurf: Rückfrage vor Wechsel", async () => {
    const c = einhaengen();
    await warten();
    klick('[data-action="compose"]');
    await warten();
    const betreff = q<HTMLInputElement>("#mc-subject")!;
    betreff.value = "Halb fertig";
    betreff.dispatchEvent(new Event("input", { bubbles: true }));
    await warten();
    // Anderes Postfach desselben Rufzeichens: erst Rückfrage, Auswahl bleibt.
    postfach("OE2WAO|winlink");
    await warten();
    expect(q('[role="alertdialog"]')).not.toBeNull();
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2WAO|prbox");
    expect(q("[data-wl-folder]")).toBeNull();
    klick('[data-action="unsaved-no"]');
    await warten();
    expect(q("form.compose")).not.toBeNull();
    // Anderes Rufzeichen: ebenfalls Rückfrage; erst „Verwerfen“ wechselt.
    postfach("OE2XKL|prbox");
    await warten();
    expect(get(mailCall)).toBe("OE2WAO");
    klick('[data-action="unsaved-yes"]');
    await warten();
    expect(get(mailCall)).toBe("OE2XKL");
    expect(q<HTMLSelectElement>("select[data-mailbox]")?.value).toBe("OE2XKL|prbox");
    expect(q("form.compose")).toBeNull();
    unmount(c);
  });
});
