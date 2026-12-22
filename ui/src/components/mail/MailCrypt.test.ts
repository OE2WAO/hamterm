// Verschlüsselte Mail (Phase 5c): Schalter im Verfassen mit Sperrgrund,
// Leser entschlüsselt automatisch und markiert.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  // Signatur: leere Vorschau, damit nichts angehängt wird (eigener Test in MailSignature.test.ts).
  renderTextPreview: vi.fn(() => Promise.resolve({ text: "", unknown: [] })),
  mailQueue: vi.fn(() => Promise.resolve(7)),
  mailQueueEncrypted: vi.fn(() => Promise.resolve(8)),
  mailEncryptTarget: vi.fn(),
  mailUpdateOutbox: vi.fn(() => Promise.resolve()),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  mailDecrypt: vi.fn(),
  mailHeaders: vi.fn(() => Promise.resolve("")),
  groupKeys: vi.fn(() => Promise.resolve([])),
  openUrl: vi.fn(() => Promise.resolve()),
  revealFile: vi.fn(() => Promise.resolve()),
  sevenplusCheck: vi.fn(() => Promise.resolve(null)),
  sevenplusCollect: vi.fn(() => Promise.resolve([])),
  stationInfo: vi.fn(() => Promise.reject("x")),
  mailStatus: vi.fn(() => new Promise(() => {})),
}));

import MailCompose from "./MailCompose.svelte";
import MailReader from "./MailReader.svelte";
import { groupKeys, mailDecrypt, mailEncryptTarget, mailQueue, mailQueueEncrypted, type MailMessage } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { settings } from "../../lib/stores";
import { draftSession, emptyDraft, startDraft } from "../../lib/mail";
import { get } from "svelte/store";

const draftSession_current = () => get(draftSession)?.current;

function einstellungen(notfall: boolean) {
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", mail: { host: "box", user: "", pop3_port: 8110, smtp_port: 8025, nntp_port: 8119, home_bbs: "", interval_min: 15, charset: "latin1" }, profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
    advanced: { hamterm_mode: true, emergency: { enabled: notfall, legal_ack_at: notfall ? 1 : null, auto_accept_encryption: false } },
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

const mail = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 5,
  own_call: "OE2WAO",
  folder: "inbox",
  board: "",
  remote_id: "X1",
  article_no: null,
  from_addr: "oe2xzr@oe2xzr",
  to_addr: "oe2wao@oe2xzr",
  subject: "Secure Message 7F3A-91C2",
  date_ms: 1,
  size: 10,
  lines: 1,
  body: "Secure hamterm message from OE2XZR, readable with hamterm\n\n-----BEGIN HAMTERM-----\nAEAQ\n-----END HAMTERM-----\n",
  unread: false,
  delete_pending: false,
  gone: false,
  error: null,
  created_ms: 0,
  held: false,
  has_raw: false,
  encrypted: true,
  ...over,
});

function compose(board = false) {
  const draft = { ...emptyDraft(), ...(board ? { board: "NOTFUNK", dist: "OE" } : {}) };
  return mount(MailCompose, {
    target: document.body,
    props: { draft, seq: 1, homeBbs: "OE2XZR", onqueued: vi.fn(), ondiscard: vi.fn() },
  });
}

describe("verschlüsselte Mail", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    vi.clearAllMocks();
  });

  it("ohne Notfallfunktionen kein Schalter, normaler Versand", async () => {
    einstellungen(false);
    const c = compose();
    await warten();
    expect(q("#mc-encrypt")).toBeNull();
    expect(mailEncryptTarget).not.toHaveBeenCalled();
    unmount(c);
  });

  it("an Person: Schalter gesperrt mit Grund, frei mit bekanntem Schlüssel", async () => {
    einstellungen(true);
    vi.mocked(mailEncryptTarget).mockResolvedValue({ target: null, blocked: "no_key" });
    const c = compose();
    await warten();
    const sw = q<HTMLInputElement>("#mc-encrypt")!;
    expect(sw.disabled).toBe(true);
    expect(q('[data-hint="enc-blocked"]')!.textContent).toContain("Zuerst den Empfänger");
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1XYZ @ OE1XAB");
    await warten();
    expect(mailEncryptTarget).toHaveBeenLastCalledWith("OE2WAO", "OE1XYZ @ OE1XAB");
    expect(sw.disabled).toBe(true);
    expect(q('[data-hint="enc-blocked"]')!.textContent).toContain("Kein Schlüssel dieser Station");
    // strittig
    vi.mocked(mailEncryptTarget).mockResolvedValue({ target: null, blocked: "disputed" });
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1XYZ");
    await warten();
    expect(q('[data-hint="enc-blocked"]')!.textContent).toContain("strittig");
    // bekannt
    vi.mocked(mailEncryptTarget).mockResolvedValue({ target: { call: "OE1XYZ", fingerprint: "a1b2 c3d4 e5f6 0718", status: "unconfirmed" }, blocked: null });
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1XYZ @ OE1XAB");
    await warten();
    expect(sw.disabled).toBe(false);
    expect(q('[data-hint="enc-blocked"]')).toBeNull();
    expect(q('[data-hint="enc-key"]')!.textContent).toContain("a1b2 c3d4 e5f6 0718");
    expect(q('[data-hint="enc-key"]')!.textContent).toContain("unbestätigt");
    sw.click();
    await warten();
    tippen(q<HTMLInputElement>("#mc-subject")!, "Lage");
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Strom aus");
    await warten();
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(mailQueueEncrypted).toHaveBeenCalledWith("OE2WAO", "OE1XYZ @ OE1XAB", "Lage", "Strom aus", null);
    expect(mailQueue).not.toHaveBeenCalled();
    unmount(c);
  });

  it("Haken bleibt bei Empfängerwechsel, Senden ohne möglichen Schlüssel bricht ab (nie Klartext)", async () => {
    einstellungen(true);
    vi.mocked(mailEncryptTarget).mockResolvedValue({ target: { call: "OE1XYZ", fingerprint: "a1b2 c3d4 e5f6 0718", status: "confirmed" }, blocked: null });
    startDraft(emptyDraft());
    const c = mount(MailCompose, {
      target: document.body,
      props: { draft: emptyDraft(), seq: get(draftSession)!.seq, homeBbs: "", onqueued: vi.fn(), ondiscard: vi.fn() },
    });
    await warten();
    tippen(q<HTMLInputElement>("#mc-to")!, "OE1XYZ");
    tippen(q<HTMLInputElement>("#mc-subject")!, "Lage");
    await warten();
    const sw = q<HTMLInputElement>("#mc-encrypt")!;
    sw.click();
    await warten();
    expect(sw.checked).toBe(true);
    expect(draftSession_current()?.encrypt).toBe(true);
    // Neuer Empfänger: Antwort kommt erst später – inzwischen kein alter Fingerabdruck.
    let loesen: (v: { target: null; blocked: "no_key" }) => void = () => {};
    vi.mocked(mailEncryptTarget).mockReturnValue(new Promise((r) => (loesen = r)) as never);
    tippen(q<HTMLInputElement>("#mc-to")!, "OE9NOK");
    await warten();
    expect(q('[data-hint="enc-key"]')).toBeNull();
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(mailQueue).not.toHaveBeenCalled();
    expect(mailQueueEncrypted).not.toHaveBeenCalled();
    expect(q('[role="alert"]')!.textContent).toContain("Inhaltsschutz nicht möglich");
    loesen({ target: null, blocked: "no_key" });
    await warten();
    expect(sw.checked).toBe(true);
    // Haken bleibt abwählbar, solange er gesetzt ist.
    expect(sw.disabled).toBe(false);
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(mailQueue).not.toHaveBeenCalled();
    expect(mailQueueEncrypted).not.toHaveBeenCalled();
    const meldung = q('[role="alert"]')!.textContent!;
    expect(meldung).toContain("Inhaltsschutz nicht möglich: Kein Schlüssel dieser Station");
    expect(meldung).toContain("Haken entfernen, um im Klartext zu senden");
    // Erst bewusst abwählen, dann Klartext.
    sw.click();
    await warten();
    expect(sw.disabled).toBe(true);
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "OE9NOK", "Lage", "");
    unmount(c);
  });

  it("Entwurf behält den Haken (Wiederöffnen)", async () => {
    einstellungen(true);
    vi.mocked(mailEncryptTarget).mockResolvedValue({ target: null, blocked: "no_key" });
    const c = mount(MailCompose, {
      target: document.body,
      props: { draft: { ...emptyDraft(), to: "OE9NOK", subject: "Lage", encrypt: true }, seq: 1, homeBbs: "", onqueued: vi.fn(), ondiscard: vi.fn() },
    });
    await warten();
    const sw = q<HTMLInputElement>("#mc-encrypt")!;
    expect(sw.checked).toBe(true);
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(mailQueue).not.toHaveBeenCalled();
    expect(q('[role="alert"]')!.textContent).toContain("Inhaltsschutz nicht möglich");
    unmount(c);
  });

  it("an Rubrik: nur mit gewähltem Gruppenschlüssel", async () => {
    einstellungen(true);
    vi.mocked(groupKeys).mockResolvedValue([]);
    let c = compose(true);
    await warten();
    expect(q<HTMLInputElement>("#mc-encrypt")!.disabled).toBe(true);
    expect(q('[data-hint="enc-blocked"]')!.textContent).toContain("Keine lesbaren Gruppenschlüssel");
    expect(mailEncryptTarget).not.toHaveBeenCalled();
    unmount(c);
    document.body.innerHTML = "";
    vi.mocked(groupKeys).mockResolvedValue([
      { id: "01020304", name: "Notfunk", created_ms: 1, file_name: "x", readable: true },
      { id: "0a0b0c0d", name: "Fremd", created_ms: 1, file_name: "y", readable: false },
    ]);
    c = compose(true);
    await warten();
    const sw = q<HTMLInputElement>("#mc-encrypt")!;
    expect(sw.disabled).toBe(false);
    const sel = q<HTMLSelectElement>("#mc-group")!;
    expect([...sel.options].map((o) => o.textContent)).toEqual(["– wählen –", "Notfunk"]);
    sw.click();
    tippen(q<HTMLInputElement>("#mc-subject")!, "Lage");
    await warten();
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(q('[role="alert"]')!.textContent).toContain("Bitte einen Gruppenschlüssel wählen");
    expect(mailQueueEncrypted).not.toHaveBeenCalled();
    sel.value = "01020304";
    sel.dispatchEvent(new Event("change", { bubbles: true }));
    await warten();
    q<HTMLFormElement>("form.compose")!.requestSubmit();
    await warten();
    expect(mailQueueEncrypted).toHaveBeenCalledWith("OE2WAO", "NOTFUNK @ OE", "Lage", "", "01020304");
    unmount(c);
  });

  it("Leser entschlüsselt automatisch und markiert mit Absender-Status", async () => {
    einstellungen(true);
    vi.mocked(mailDecrypt).mockResolvedValue({
      mail: {
        kind: "person",
        group_id: null,
        group_name: null,
        subject: "Lagebericht",
        text: "Strom aus in Salzburg",
        sender_call: "OE2XZR",
        sender_fingerprint: "a1b2 c3d4 e5f6 0718",
        trust: "confirmed",
        address: "OE2WAO",
        timestamp_ms: Date.UTC(2026, 10, 28, 10, 0),
        hints: [{ kind: "from_mismatch", from: "OE9BAD" }],
      },
      error: null,
    });
    const r = mount(MailReader, { target: document.body, props: { message: mail(), onreply: vi.fn(), ondelete: vi.fn() } });
    await warten();
    expect(mailDecrypt).toHaveBeenCalledWith(5);
    const box = q('[data-testid="enc-box"]')!;
    expect(box.classList.contains("ok")).toBe(true);
    expect(box.textContent).toContain("geschützt (Stationsschlüssel)");
    expect(box.textContent).toContain("von OE2XZR, Schlüssel bestätigt");
    expect(box.textContent).toContain("a1b2 c3d4 e5f6 0718");
    expect(box.textContent).toContain("Absender der Box (OE9BAD)");
    expect(q("h1")!.textContent).toBe("Lagebericht");
    expect(q(".mbody")!.textContent).toBe("Strom aus in Salzburg");
    expect(q(".mbody")!.classList.contains("enc")).toBe(true);
    unmount(r);
  });

  it("Leser: strittiger Absender rot, Gruppe mit Namen, Fehler klar", async () => {
    einstellungen(true);
    vi.mocked(mailDecrypt).mockResolvedValue({
      mail: {
        kind: "group",
        group_id: "01020304",
        group_name: "Notfunk",
        subject: "S",
        text: "T",
        sender_call: "OE2XZR",
        sender_fingerprint: "ffff",
        trust: "disputed",
        address: "NOTFUNK",
        timestamp_ms: 0,
        hints: [],
      },
      error: null,
    });
    let r = mount(MailReader, { target: document.body, props: { message: mail({ folder: "board", board: "NOTFUNK" }), onreply: vi.fn(), ondelete: vi.fn() } });
    await warten();
    let box = q('[data-testid="enc-box"]')!;
    expect(box.textContent).toContain("geschützt (Gruppe Notfunk)");
    expect(box.textContent).toContain("Schlüssel strittig");
    expect(q('[data-hint="enc-disputed"]')).not.toBeNull();
    unmount(r);
    document.body.innerHTML = "";
    vi.mocked(mailDecrypt).mockResolvedValue({ mail: null, error: "not_for_this_key" });
    r = mount(MailReader, { target: document.body, props: { message: mail(), onreply: vi.fn(), ondelete: vi.fn() } });
    await warten();
    box = q('[data-testid="enc-box"]')!;
    expect(box.classList.contains("err")).toBe(true);
    expect(box.textContent).toContain("Nicht für diesen Schlüssel");
    // Rohfassung bleibt sichtbar, nie als „verschlüsselt“ markierter Klartext.
    expect(q(".mbody")!.textContent).toContain("-----BEGIN HAMTERM-----");
    expect(q(".mbody")!.classList.contains("enc")).toBe(false);
    unmount(r);
  });

  it("Gesendet: eigener Klartext mit Hinweis, kein Entschlüsseln", async () => {
    einstellungen(true);
    const r = mount(MailReader, {
      target: document.body,
      props: { message: mail({ folder: "sent", subject: "Lage", body: "Strom aus", has_raw: true }), onreply: vi.fn(), onforward: vi.fn(), ondelete: vi.fn() },
    });
    await warten();
    expect(mailDecrypt).not.toHaveBeenCalled();
    // Verschlüsselt: kein Weiterleiten (Klartext ginge unverschlüsselt hinaus).
    expect(q('[data-action="forward"]')).toBeNull();
    expect(q('[data-hint="enc-sent"]')).not.toBeNull();
    expect(q('[data-hint="raw"]')).toBeNull();
    expect(q(".mbody")!.textContent).toBe("Strom aus");
    unmount(r);
  });
});
