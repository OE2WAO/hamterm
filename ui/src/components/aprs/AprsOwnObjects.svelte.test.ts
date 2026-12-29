import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", async () => {
  const echt = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
  return {
    ...echt,
    aprsObjectPreview: vi.fn((c: import("../../lib/api").ObjectContent) =>
      !c.name ? Promise.reject("name") : !c.pos ? Promise.reject("position") : Promise.resolve({ info: `;${c.name}`, cut: c.text.length > 43 }),
    ),
    aprsObjectSend: vi.fn(() => Promise.resolve()),
    aprsObjectAction: vi.fn(() => Promise.resolve()),
  };
});

import AprsObjectForm from "./AprsObjectForm.svelte";
import AprsOwnObjects from "./AprsOwnObjects.svelte";
import { aprsObjectAction, aprsObjectSend, type OwnObject, type Settings } from "../../lib/api";
import { newObjectDraft, objectDraft, ownObjects, placeDraft } from "../../lib/aprsObjects";
import { setLang } from "../../lib/i18n";
import { settings } from "../../lib/stores";

const NOW = Date.now();
const MIN = 60_000;
const POS = { lat: 47.8, lon: 13.04 };
const own = (o: Partial<OwnObject> = {}): OwnObject => ({
  id: 7, own_call: "OE2WAO", spec: { content: { kind: "object", name: "SAMMELPL", symbol: "\\?", pos: POS, text: "Tor 2", exercise: false }, repeat: "min10", way: "both" },
  name: "SAMMELPL", text: "Tor 2", state: "running", created_ms: NOW, until_ms: NOW + 200 * MIN, next_ms: NOW + 10 * MIN, last_ms: NOW,
  sent_rf: true, sent_net: true, waiting: false, kills: 0, ...o,
});

describe("Objekte setzen", () => {
  let ziel: HTMLElement;
  let c: Record<string, unknown> | null = null;
  let ab: () => void = () => {};
  const q = <T extends HTMLElement = HTMLButtonElement>(s: string) => ziel.querySelector<T>(s)!;
  const warten = async () => {
    for (let i = 0; i < 5; i++) await Promise.resolve();
    flushSync();
  };
  const klick = async (s: string) => {
    q(s).click();
    await warten();
  };
  const tippe = async (s: string, v: string) => {
    q<HTMLInputElement>(s).value = v;
    q(s).dispatchEvent(new Event(s === "#obj-pos" || s === "#obj-repeat" ? "change" : "input", { bubbles: true }));
    await warten();
  };
  /** Formular mit dem jeweils aktuellen Entwurf. */
  const formular = async (props: object = {}) => {
    const p = $state({ draft: get(objectDraft)!, own: null, rfUsable: true, netUsable: true, ...props });
    c = mount(AprsObjectForm, { target: ziel, props: p });
    ab = objectDraft.subscribe((d) => d && (p.draft = d));
    await warten();
  };
  const liste = (l: OwnObject[], onshow = () => {}) => {
    ownObjects.set(l);
    c = mount(AprsOwnObjects, { target: ziel, props: { rfUsable: true, onshow } });
    flushSync();
  };

  beforeEach(() => {
    ab();
    ab = () => {};
    if (c) void unmount(c);
    c = null;
    setLang("de");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    settings.set({ ui: {}, station: {}, aprs: {} } as unknown as Settings);
    objectDraft.set(null);
    ownObjects.set([]);
    vi.clearAllMocks();
  });

  it("Vorlage, Position, Text, Senden", async () => {
    ownObjects.set([own()]);
    objectDraft.set(newObjectDraft("rf"));
    await formular();
    expect(q('[data-testid="obj-send"]').disabled).toBe(true);
    await klick('[data-tpl="meet"]');
    // SAMMELPL läuft schon.
    expect(q<HTMLInputElement>("#obj-name").value).toBe("SAMMELPL2");
    expect(q('[data-testid="obj-preview"]').textContent).toBe("Position fehlt");
    placeDraft(POS);
    await warten();
    expect(q('[data-testid="obj-preview"]').textContent).toBe(";SAMMELPL2");
    await tippe("#obj-text", "Tor 5");
    await klick('[data-testid="obj-send"]');
    expect(aprsObjectSend).toHaveBeenCalledWith(
      { content: { kind: "object", name: "SAMMELPL2", symbol: "\\?", pos: POS, text: "Tor 5", exercise: false }, repeat: "min10", way: "rf" },
      null,
    );
    expect(get(objectDraft)).toBeNull();
  });

  it("nächste Vorlage ersetzt nur einen vorgeschlagenen Namen; Dauerhaftes wird Item", async () => {
    objectDraft.set(newObjectDraft("rf"));
    await formular();
    await klick('[data-tpl="danger"]');
    await klick('[data-tpl="relay"]');
    expect(get(objectDraft)).toMatchObject({ repeat: "always", content: { name: "RELAIS", kind: "item", symbol: "/r" } });
    await tippe("#obj-name", "mein ort");
    await klick('[data-tpl="danger"]');
    expect(get(objectDraft)!.content.name).toBe("MEIN ORT");
  });

  it("unlesbare Position und belegter Name sperren, Fehler lässt den Entwurf stehen", async () => {
    ownObjects.set([own()]);
    objectDraft.set({ ...newObjectDraft("rf"), content: { ...own().spec.content, name: "PLATZ" } });
    await formular();
    expect(q('[data-testid="obj-send"]').disabled).toBe(false);
    await tippe("#obj-pos", "irgendwo");
    expect(q('[data-testid="obj-send"]').disabled).toBe(true);
    await tippe("#obj-pos", "48.0, 14.0");
    expect(get(objectDraft)!.content.pos).toEqual({ lat: 48, lon: 14 });
    vi.mocked(aprsObjectSend).mockRejectedValueOnce("Objekt eben erst gesendet");
    await klick('[data-testid="obj-send"]');
    expect(ziel.textContent).toContain("Objekt eben erst gesendet");
    await tippe("#obj-name", "sammelpl");
    expect(q('[data-testid="obj-clash"]')).toBeTruthy();
    expect(q('[data-testid="obj-send"]').disabled).toBe(true);
  });

  it("Notfallsymbol warnt, Wege ohne Funk sind gesperrt", async () => {
    objectDraft.set({ ...newObjectDraft("net"), content: { ...own().spec.content, name: "PLATZ", symbol: "\\!" } });
    await formular({ rfUsable: false });
    expect(q('[data-testid="obj-alarm"]').textContent).toContain("Notfall");
    expect(q('[data-testid="obj-send"]').textContent).toBe("Trotzdem senden");
    expect(q('[data-way="rf"]').disabled).toBe(true);
    expect(q('[data-way="net"]').disabled).toBe(false);
  });

  it("Übersicht: Zustand, Ändern mit gleichem Namen, Jetzt senden, Beenden, Karte", async () => {
    const zeigen = vi.fn();
    liste([own()], zeigen);
    expect(q(".st").textContent).toContain("Funk + NET");
    await klick(".name");
    expect(zeigen).toHaveBeenCalledWith(POS);
    await klick('[data-act="now"]');
    await klick('[data-act="end"]');
    expect(vi.mocked(aprsObjectAction).mock.calls).toEqual([[7, "now"], [7, "end"]]);
    await klick('[data-act="edit"]');
    expect(get(objectDraft)).toMatchObject({ edit: 7, content: { name: "SAMMELPL", pos: POS } });
  });

  it("beim Löschen: Restzahl, kein Ändern; Dauerhaftes ohne Ende; Beendetes ist löschbar", () => {
    liste([own({ state: "ending", kills: 2 }), own({ id: 8, until_ms: null }), own({ id: 9, state: "done" }), own({ id: 10, state: "done", last_ms: null, sent_rf: false, sent_net: false })]);
    expect(q('[data-id="7"]').textContent).toContain("noch 2×");
    expect(q('[data-id="7"] [data-act="edit"]')).toBeNull();
    expect(q('[data-id="8"]').textContent).toContain("bis du es beendest");
    expect(q('[data-id="9"] [data-act="end"]').textContent).toBe("Löschen");
    expect(q('[data-id="10"] .st').className).toContain("bad");
  });

  it("nach einem Neustart fragt hamterm, bevor es weiter sendet", async () => {
    liste([own({ state: "held" }), own({ id: 8, state: "held" })]);
    await klick('[data-testid="obj-resume"]');
    expect(vi.mocked(aprsObjectAction).mock.calls).toEqual([[7, "resume"], [8, "resume"]]);
  });
});
