// Mail-Signatur aus „Texte und Vorlagen“: Häkchen beim Verfassen, Trennzeile „-- “.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  renderTextPreview: vi.fn(() => Promise.resolve({ text: "73 de OE2WAO\nMike, Salzburg\n", unknown: [] })),
  mailQueue: vi.fn(() => Promise.resolve(7)),
  mailQueueEncrypted: vi.fn(() => Promise.resolve(8)),
  mailEncryptTarget: vi.fn(),
  mailUpdateOutbox: vi.fn(() => Promise.resolve()),
  mailSyncNow: vi.fn(() => Promise.resolve()),
  groupKeys: vi.fn(() => Promise.resolve([])),
}));

import MailCompose from "./MailCompose.svelte";
import { mailQueue, renderTextPreview } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { settings } from "../../lib/stores";
import { emptyDraft } from "../../lib/mail";

function einstellungen(signatur?: { enabled: boolean; text: string }) {
  settings.set({
    station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }],
    ports: [],
    ui: { theme: "system", lang: "de", date_format: "de" },
    texts: signatur ? { mail_signature: signatur } : {},
    advanced: { hamterm_mode: true, emergency: { enabled: false, legal_ack_at: null, auto_accept_encryption: false } },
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

function compose(body = "") {
  return mount(MailCompose, {
    target: document.body,
    props: { draft: { ...emptyDraft(), body }, seq: 1, homeBbs: "OE2XZR", onqueued: vi.fn(), ondiscard: vi.fn() },
  });
}

async function senden(an: string, betreff: string, text: string) {
  tippen(q<HTMLInputElement>("#mc-to")!, an);
  tippen(q<HTMLInputElement>("#mc-subject")!, betreff);
  tippen(q<HTMLTextAreaElement>("#mc-body")!, text);
  await warten();
  (q("form.compose") as HTMLFormElement).dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  await warten();
}

describe("Mail-Signatur", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    vi.clearAllMocks();
  });

  it("Vorgabe: angehakt, Signatur mit Trennzeile am Ende", async () => {
    einstellungen();
    const c = compose();
    await warten();
    expect(q<HTMLInputElement>("#mc-signature")!.checked).toBe(true);
    await senden("OE1XYZ", "Test", "Hallo\n\n");
    expect(renderTextPreview).toHaveBeenCalledWith("73 de %mycall%\n%myname%, %myqth% (%mylocator%)\n", false, "OE2WAO");
    expect(mailQueue).toHaveBeenCalledWith("OE2WAO", "OE1XYZ", "Test", "Hallo\n\n-- \n73 de OE2WAO\nMike, Salzburg");
    unmount(c);
  });

  it("abgewählt: keine Signatur; schon vorhandene Signatur nicht doppelt", async () => {
    einstellungen({ enabled: true, text: "73 de %mycall%" });
    let c = compose();
    await warten();
    q<HTMLInputElement>("#mc-signature")!.click();
    await senden("OE1XYZ", "Test", "Hallo");
    expect(mailQueue).toHaveBeenLastCalledWith("OE2WAO", "OE1XYZ", "Test", "Hallo");
    unmount(c);
    document.body.innerHTML = "";
    c = compose();
    await warten();
    await senden("OE1XYZ", "Re: Test", "Danke\n\n-- \n73 de OE2WAO\n\n> alt");
    expect(mailQueue).toHaveBeenLastCalledWith("OE2WAO", "OE1XYZ", "Re: Test", "Danke\n\n-- \n73 de OE2WAO\n\n> alt");
    unmount(c);
  });

  it("Mail von OE2XKL: Signatur mit Name/QTH von OE2XKL (Vorschau und Senden)", async () => {
    einstellungen();
    vi.mocked(renderTextPreview).mockImplementation((_t, _k, call) =>
      Promise.resolve({ text: call === "OE2XKL" ? "73 de OE2XKL\nKlaus, Linz\n" : "73 de OE2WAO\nMike, Salzburg\n", unknown: [] }),
    );
    const c = mount(MailCompose, {
      target: document.body,
      props: { draft: { ...emptyDraft(), call: "OE2XKL" }, seq: 1, homeBbs: "OE2XZR", onqueued: vi.fn(), ondiscard: vi.fn() },
    });
    await warten();
    expect(q("[data-testid='mc-signature-preview']")!.textContent).toBe("-- \n73 de OE2XKL\nKlaus, Linz");
    await senden("OE1XYZ", "Test", "Hallo");
    for (const aufruf of vi.mocked(renderTextPreview).mock.calls) expect(aufruf[2]).toBe("OE2XKL");
    expect(mailQueue).toHaveBeenCalledWith("OE2XKL", "OE1XYZ", "Test", "Hallo\n\n-- \n73 de OE2XKL\nKlaus, Linz");
    unmount(c);
  });

  it("Signatur ausgeschaltet: kein Häkchen", async () => {
    einstellungen({ enabled: false, text: "73" });
    const c = compose();
    await warten();
    expect(q("#mc-signature")).toBeNull();
    unmount(c);
  });
});

describe("Mail-Signatur: Vorschau", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    vi.clearAllMocks();
  });

  it("zeigt die Signatur unter dem Text an der späteren Stelle, nicht bearbeitbar", async () => {
    einstellungen();
    const c = compose("> zitierter Text\n\n");
    await warten();
    const vorschau = q("[data-testid='mc-signature-preview']")!;
    expect(vorschau.textContent).toBe("-- \n73 de OE2WAO\nMike, Salzburg");
    // Nicht im Textfeld, kein Eingabeelement.
    expect(q<HTMLTextAreaElement>("#mc-body")!.value).not.toContain("73 de");
    expect(vorschau.querySelector("textarea, input, [contenteditable]")).toBeNull();
    // Häkchen weg: Vorschau weg; Text mit eigener Signatur: keine Vorschau.
    q<HTMLInputElement>("#mc-signature")!.click();
    await warten();
    expect(q("[data-testid='mc-signature-preview']")).toBeNull();
    q<HTMLInputElement>("#mc-signature")!.click();
    tippen(q<HTMLTextAreaElement>("#mc-body")!, "Hallo\n\n-- \nalt");
    await warten();
    expect(q("[data-testid='mc-signature-preview']")).toBeNull();
    unmount(c);
  });
});
