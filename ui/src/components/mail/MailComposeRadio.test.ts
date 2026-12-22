// Mail mit Anhang über Funk: nur auf Wunsch mit Rückfrage (Funkzeit), mehrere Dateien als eine ZIP-Datei.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  renderTextPreview: vi.fn(() => Promise.resolve({ text: "", unknown: [] })),
  mailQueue: vi.fn(() => Promise.resolve(7)),
  mailQueueEncrypted: vi.fn(() => Promise.resolve(8)),
  mailEncryptTarget: vi.fn(() => Promise.resolve(null)),
  mailUpdateOutbox: vi.fn(() => Promise.resolve()),
  mailRequestFetch: vi.fn(() => Promise.resolve()),
  mailCancelFetch: vi.fn(() => Promise.resolve()),
  mailRadioAbort: vi.fn(() => Promise.resolve()),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  mailFilesInfo: vi.fn(),
  groupKeys: vi.fn(() => Promise.resolve([])),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import MailCompose from "./MailCompose.svelte";
import { mailCancelFetch, mailRadioAbort, mailRequestFetch, mailUpdateOutbox, type MailStatus, type RouteStatus } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { settings } from "../../lib/stores";
import { emptyDraft, mailState, type Draft } from "../../lib/mail";

const aus: RouteStatus = { configured: true, enabled: false, state: "idle", detail: null };
const bereit: RouteStatus = { configured: true, enabled: true, state: "active", detail: null };
const status = (tcp: RouteStatus): MailStatus => ({ tcp, radio: bereit, radio_session: null, radio_box: "OE2XZR" }) as unknown as MailStatus;

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}
const q = (sel: string) => document.querySelector(sel) as HTMLElement | null;
const klick = (sel: string) => (q(sel) as HTMLButtonElement).click();

function compose(d: Partial<Draft>, onqueued = vi.fn(), onradio?: (id: number) => void) {
  return mount(MailCompose, {
    target: document.body,
    props: { draft: { ...emptyDraft(), ...d }, seq: 1, homeBbs: "OE2XZR", onqueued, ondiscard: vi.fn(), onradio },
  });
}

const ausgang = (over: Partial<Draft> = {}): Partial<Draft> => ({
  id: 12,
  to: "OE1ABC",
  subject: "Bild",
  body: "Hallo",
  kept: ["bild.jpg"],
  keptBytes: 10_528,
  ...over,
});

beforeEach(() => {
  setLang("de");
  document.body.innerHTML = "";
  vi.clearAllMocks();
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
    texts: {},
    advanced: { hamterm_mode: true, emergency: { enabled: false, legal_ack_at: null, auto_accept_encryption: false } },
  } as never);
  mailState.set(status(aus));
});

describe("Anhang über Funk senden", () => {
  it("Rückfrage mit Funkzeit, dann Text speichern, freigeben und gleich senden", async () => {
    const fertig = vi.fn();
    const c = compose(ausgang(), fertig);
    await warten();
    expect(q('[data-action="radio-send-ok"]')).toBeNull();
    klick('[data-action="radio-send"]');
    await warten();
    // 10 528 Byte bei 80 Byte/s: gut 2 min, aufgerundet 3 min.
    expect(q('[data-testid="radio-send-confirm"]')?.textContent).toContain("Etwa 3 min Funkzeit");
    expect(q('[data-testid="radio-send-confirm"]')?.textContent).not.toContain("ZIP");
    klick('[data-action="radio-send-ok"]');
    await warten();
    expect(mailUpdateOutbox).toHaveBeenCalledWith(12, "OE1ABC", "Bild", "Hallo");
    expect(mailRequestFetch).toHaveBeenCalledWith(12, true);
    expect(fertig).toHaveBeenCalled();
    unmount(c);
  });

  it("mehrere Anhänge: Hinweis auf die ZIP-Datei schon im Formular und in der Rückfrage", async () => {
    const c = compose(ausgang({ kept: ["a.jpg", "b.jpg"] }));
    await warten();
    expect(q('[data-hint="att-zip"]')?.textContent).toContain("anhang.zip");
    klick('[data-action="radio-send"]');
    await warten();
    expect(q('[data-testid="radio-send-confirm"]')?.textContent).toContain("Die 2 Dateien gehen als eine ZIP-Datei");
    unmount(c);
  });

  it("Abbrechen sendet nichts", async () => {
    const c = compose(ausgang());
    await warten();
    klick('[data-action="radio-send"]');
    await warten();
    klick('[data-action="radio-send-no"]');
    await warten();
    expect(mailRequestFetch).not.toHaveBeenCalled();
    expect(q('[data-action="radio-send"]')).not.toBeNull();
    unmount(c);
  });

  it("TCP nutzbar: kein Funk-Knopf (Anhänge gehen über TCP)", async () => {
    mailState.set(status(bereit));
    const c = compose(ausgang());
    await warten();
    expect(q('[data-testid="radio-send"]')).toBeNull();
    unmount(c);
  });

  it("Knopf steht neben „Senden“", async () => {
    const c = compose(ausgang());
    await warten();
    expect(q('[data-action="radio-send"]')?.parentElement).toBe(q('button[type="submit"]')?.parentElement);
    unmount(c);
  });

  it("mit Rückruf: Formular bleibt (Auswahl), Rückruf mit der Nummer", async () => {
    const fertig = vi.fn();
    const neu = vi.fn();
    const c = compose(ausgang(), fertig, neu);
    await warten();
    klick('[data-action="radio-send"]');
    await warten();
    klick('[data-action="radio-send-ok"]');
    await warten();
    expect(neu).toHaveBeenCalledWith(12);
    expect(fertig).not.toHaveBeenCalled();
    unmount(c);
  });

  it("schon freigegeben: Hinweis und „Freigabe aufheben“ statt Knopf", async () => {
    const neu = vi.fn();
    const c = compose(ausgang({ radioRelease: true }), vi.fn(), neu);
    await warten();
    expect(q('[data-hint="radio-released"]')).not.toBeNull();
    expect(q('[data-action="radio-send"]')).toBeNull();
    klick('[data-action="radio-send-cancel"]');
    await warten();
    expect(mailCancelFetch).toHaveBeenCalledWith(12);
    expect(mailRadioAbort).not.toHaveBeenCalled();
    expect(neu).toHaveBeenCalledWith(12);
    unmount(c);
  });

  it("wird gerade gesendet: Fortschritt, „Abbrechen“ hebt auf und bricht ab", async () => {
    mailState.set({
      ...status(aus),
      radio: { ...bereit, state: "running" },
      progress: { phase: "radio_send", done: 0, total: 1, mail_id: 12 },
    } as MailStatus);
    const c = compose(ausgang({ radioRelease: true }), vi.fn(), vi.fn());
    await warten();
    expect(q('[data-testid="radio-sending"]')?.textContent).toContain("Wird über Funk gesendet");
    expect(q('[data-action="radio-send"]')).toBeNull();
    klick('[data-action="radio-send-abort"]');
    await warten();
    expect(mailCancelFetch).toHaveBeenCalledWith(12);
    expect(mailRadioAbort).toHaveBeenCalled();
    unmount(c);
  });

  it("anderer Mail im Lauf: kein Fortschritt für diese", async () => {
    mailState.set({
      ...status(aus),
      radio: { ...bereit, state: "running" },
      progress: { phase: "radio_send", done: 0, total: 2, mail_id: 99 },
    } as MailStatus);
    const c = compose(ausgang({ radioRelease: true }));
    await warten();
    expect(q('[data-testid="radio-sending"]')).toBeNull();
    expect(q('[data-hint="radio-released"]')).not.toBeNull();
    unmount(c);
  });

  it("ein Anhang: kein ZIP-Hinweis", async () => {
    const c = compose(ausgang());
    await warten();
    expect(q('[data-hint="att-zip"]')).toBeNull();
    unmount(c);
  });
});
