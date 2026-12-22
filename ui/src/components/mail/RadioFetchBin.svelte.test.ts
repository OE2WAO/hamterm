import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", async (orig) => ({
  ...(await orig<typeof import("../../lib/api")>()),
  mailRequestFetch: vi.fn(() => Promise.resolve()),
  mailCancelFetch: vi.fn(() => Promise.resolve()),
  mailRadioAbort: vi.fn(() => Promise.resolve()),
  mailStatus: vi.fn(() => new Promise(() => {})),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import MailReader from "./MailReader.svelte";
import { mailRequestFetch, type MailMessage, type MailStatus, type RouteStatus } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { mailState, MAIL_DEFAULTS } from "../../lib/mail";
import { settings } from "../../lib/stores";

const msg = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 116,
  own_call: "OE2WAO",
  folder: "inbox",
  board: "",
  remote_id: "R116",
  article_no: 116,
  from_addr: "oe2wao@oe2xzr",
  to_addr: "oe2wao@oe2xzr",
  subject: "(BIN) Test 5",
  date_ms: Date.UTC(2026, 11, 5, 14, 34),
  size: 0,
  lines: 0,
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

const aus: RouteStatus = { configured: true, enabled: false, state: "idle", detail: null };
const funk = (state: RouteStatus["state"]): MailStatus =>
  ({
    running: state === "running",
    last_ok_ms: null,
    last_report: null,
    counts: { inbox_unread: 0, outbox: 0, boards: [] },
    enabled: true,
    has_password: true,
    note: null,
    tcp: aus,
    radio: { configured: true, enabled: true, state, detail: null },
  }) as MailStatus;

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}
const q = (sel: string) => document.querySelector(sel) as HTMLElement | null;
const klick = (sel: string) => (q(sel) as HTMLButtonElement).click();

beforeEach(() => {
  document.body.innerHTML = "";
  vi.clearAllMocks();
  setLang("de");
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", mail: { ...MAIL_DEFAULTS, host: "box.example", radio: { ...MAIL_DEFAULTS.radio, enabled: true, box_call: "OE2XZR-8" } }, profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
  } as never);
  mailState.set(funk("active"));
});

describe("Binärmail über Funk holen", () => {
  it("Fortschritt ab dem Klick, auch wenn die Liste die Mail mitten im Lauf ersetzt", async () => {
    const props = $state({ message: msg(), onreply: () => {}, ondelete: () => {} });
    const c = mount(MailReader, { target: document.body.appendChild(document.createElement("div")), props });
    await warten();
    klick('[data-action="radio-fetch-bin"]');
    await warten();
    klick('[data-action="radio-fetch-bin-ok"]');
    await warten();
    expect(mailRequestFetch).toHaveBeenCalledWith(116, true);
    // Lauf noch nicht gestartet: schon Fortschritt, kein „Über Funk holen …“.
    expect(q('[data-testid="fetch-running"]')).not.toBeNull();
    expect(q('[data-action="radio-fetch-bin"]')).toBeNull();
    // Liste meldet die Vormerkung, der Lauf startet.
    props.message = msg({ fetch_pending: true });
    mailState.set(funk("running"));
    await warten();
    expect(q('[data-testid="fetch-running"]')).not.toBeNull();
    // Übertragung beginnt: Vormerkung endet, neues Mail-Objekt mit derselben Nummer.
    props.message = msg({ fetch_pending: false });
    await warten();
    expect(q('[data-testid="fetch-running"]')).not.toBeNull();
    expect(q('[data-action="radio-fetch-bin"]')).toBeNull();
    // Lauf zu Ende (ohne Text, z. B. abgebrochen): Knopf wieder da.
    mailState.set(funk("active"));
    await warten();
    expect(q('[data-testid="fetch-running"]')).toBeNull();
    expect(q('[data-action="radio-fetch-bin"]')).not.toBeNull();
    unmount(c);
  });

  it("Vorgemerkte Binärmail in einem schon laufenden Abgleich zeigt Fortschritt bis zum Laufende", async () => {
    const props = $state({ message: msg({ fetch_pending: true }), onreply: () => {}, ondelete: () => {} });
    mailState.set(funk("running"));
    const c = mount(MailReader, { target: document.body.appendChild(document.createElement("div")), props });
    await warten();
    expect(q('[data-testid="fetch-running"]')).not.toBeNull();
    props.message = msg({ fetch_pending: false });
    await warten();
    expect(q('[data-testid="fetch-running"]')).not.toBeNull();
    mailState.set(funk("active"));
    await warten();
    expect(q('[data-action="radio-fetch-bin"]')).not.toBeNull();
    unmount(c);
  });

  it("Fehler beim Anfordern: kein Fortschritt, Knopf bleibt", async () => {
    vi.mocked(mailRequestFetch).mockRejectedValueOnce("Funkweg ist aus");
    const props = $state({ message: msg(), onreply: () => {}, ondelete: () => {} });
    const c = mount(MailReader, { target: document.body.appendChild(document.createElement("div")), props });
    await warten();
    klick('[data-action="radio-fetch-bin"]');
    await warten();
    klick('[data-action="radio-fetch-bin-ok"]');
    await warten();
    expect(q('[role="alert"]')?.textContent).toContain("Funkweg ist aus");
    expect(q('[data-testid="fetch-running"]')).toBeNull();
    expect(q('[data-action="radio-fetch-bin"]')).not.toBeNull();
    unmount(c);
  });
});
