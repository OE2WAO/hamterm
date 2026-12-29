import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", async () => {
  const echt = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
  return {
    ...echt,
    aprsBulletinPreview: vi.fn((c: import("../../lib/api").BulletinContent) =>
      c.text ? Promise.resolve([{ addr: `BLN${c.first}${c.kind === "group" ? c.group : ""}`, text: c.text }]) : Promise.reject("empty"),
    ),
    aprsBulletinSend: vi.fn(() => Promise.resolve()),
    aprsBulletinAction: vi.fn(() => Promise.resolve()),
  };
});

import AprsBulletins from "./AprsBulletins.svelte";
import { aprsBulletinAction, aprsBulletinPreview, aprsBulletinSend, type OwnBulletin, type Settings } from "../../lib/api";
import { bulletinDraft, ownBulletins } from "../../lib/aprsOwnBulletins";
import { setLang } from "../../lib/i18n";
import { settings } from "../../lib/stores";

const NOW = Date.now();
const MIN = 60_000;
const own = (o: Partial<OwnBulletin> = {}): OwnBulletin => ({
  id: 7, own_call: "OE2WAO", spec: { content: { kind: "group", group: "FRA", first: "0", text: "Übung", exercise: false }, repeat: "min20", way: "both" },
  lines: [{ addr: "BLN0FRA", text: "Uebung" }], state: "running", created_ms: NOW, until_ms: NOW + 220 * MIN, next_ms: NOW + 20 * MIN, last_ms: NOW,
  sent_rf: true, sent_net: true, waiting: false, ...o,
});

describe("Bulletins senden", () => {
  let ziel: HTMLElement;
  let c: Record<string, unknown>;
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
    q(s).dispatchEvent(new Event(s === "#bln-id" || s === "#bln-repeat" ? "change" : "input", { bubbles: true }));
    await warten();
  };
  const zeige = (l: OwnBulletin[], net = true) => {
    settings.set({
      ui: {}, ports: [{ id: 1, name: "Funk", enabled: true, kind: { type: "axudp" } }], aprs: { tx_ports: [1], net_enabled: net },
    } as unknown as Settings);
    ownBulletins.set(l);
    c = mount(AprsBulletins, { target: ziel, props: { sections: [], hasOwn: true, onselect: () => {} } });
    flushSync();
  };
  const ende = () => void unmount(c);

  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    bulletinDraft.set(null);
    vi.clearAllMocks();
  });

  it("neues Bulletin: Vorschau, Gruppe, Übung, Senden mit freier Kennung", async () => {
    zeige([own()]);
    await klick('[data-testid="aprs-bln-new"]');
    expect(q('[data-testid="bln-send"]').disabled).toBe(true);
    await klick('[data-kind="group"]');
    await tippe("#bln-group", "f ra");
    // BLN0FRA läuft schon.
    expect(q<HTMLSelectElement>("#bln-id").value).toBe("1");
    expect(q<HTMLSelectElement>("#bln-id").options[0]!.disabled).toBe(true);
    await tippe("#bln-text", "Runde");
    expect(q('[data-testid="bln-preview"]').textContent).toContain("BLN1FRA Runde");
    await klick("#bln-exercise");
    await klick('[data-way="both"]');
    await klick('[data-testid="bln-send"]');
    expect(aprsBulletinSend).toHaveBeenCalledWith(
      { content: { kind: "group", group: "FRA", first: "1", text: "Runde", exercise: true }, repeat: "min20", way: "both" }, null,
    );
    expect(get(bulletinDraft)).toBeNull();
    ende();
  });

  it("Ankündigung gilt länger; Fehler beim Senden lässt den Text stehen", async () => {
    zeige([]);
    await klick('[data-testid="aprs-bln-new"]');
    await klick('[data-kind="announce"]');
    expect(q<HTMLSelectElement>("#bln-repeat").value).toBe("hourly");
    expect(q<HTMLSelectElement>("#bln-id").value).toBe("A");
    await tippe("#bln-text", "Fieldday");
    vi.mocked(aprsBulletinSend).mockRejectedValueOnce("APRS ist ausgeschaltet");
    await klick('[data-testid="bln-send"]');
    expect(q('[role="alert"]').textContent).toContain("APRS ist ausgeschaltet");
    // Ansicht gewechselt: der Entwurf ist noch da.
    ende();
    zeige([]);
    expect(q<HTMLTextAreaElement>("#bln-text").value).toBe("Fieldday");
    ende();
  });

  it("NET aus: nur Funk wählbar; Zeilen auf belegten Kennungen sperren das Senden", async () => {
    zeige([own({ lines: [{ addr: "BLN1", text: "x" }] })], false);
    await klick('[data-testid="aprs-bln-new"]');
    expect(q('[data-way="net"]').disabled && q('[data-way="both"]').disabled).toBe(true);
    vi.mocked(aprsBulletinPreview).mockResolvedValueOnce([{ addr: "BLN0", text: "a" }, { addr: "BLN1", text: "b" }]);
    await tippe("#bln-text", "a\nb");
    expect(ziel.textContent).toContain("BLN1 sendest du schon");
    expect(q('[data-testid="bln-send"]').disabled).toBe(true);
    ende();
  });

  it("Übersicht: Zustand, Weg, Ändern mit gleicher Kennung, Jetzt senden, Beenden", async () => {
    zeige([own({ sent_net: false })]);
    const karte = q('[data-testid="aprs-bln-own"]');
    expect(karte.textContent).toMatch(/BLN0FRA.*nächste Sendung.*noch 3 h 40 min · zuletzt nur Funk/s);
    await klick('[data-act="now"]');
    await klick('[data-act="end"]');
    expect(vi.mocked(aprsBulletinAction).mock.calls).toEqual([[7, "now"], [7, "end"]]);
    await klick('[data-act="edit"]');
    expect(q<HTMLSelectElement>("#bln-id").disabled).toBe(true);
    await tippe("#bln-text", "neu");
    await klick('[data-testid="bln-send"]');
    expect(vi.mocked(aprsBulletinSend).mock.calls[0]![1]).toBe(7);
    ende();
  });

  it("Warten und Scheitern sind sichtbar", () => {
    const text = (o: Partial<OwnBulletin>) => {
      ownBulletins.set([own(o)]);
      flushSync();
      return q(".st").textContent;
    };
    zeige([own()]);
    expect(text({ waiting: true })).toContain("wartet, bis ein Weg bereit ist");
    expect(text({ next_ms: NOW - MIN })).toContain("wartet");
    expect(text({ state: "done", last_ms: null })).toContain("nicht gesendet");
    expect(text({ state: "done" })).toContain("beendet, zuletzt gesendet");
    ende();
  });

  it("nach einem Neustart fragt hamterm, bevor es weiter sendet", async () => {
    zeige([own({ state: "held" }), own({ id: 8, state: "held" }), own({ id: 9 })]);
    expect(q('[data-testid="bln-held"]').textContent).toContain("angehalten");
    await klick('[data-testid="bln-resume"]');
    expect(vi.mocked(aprsBulletinAction).mock.calls).toEqual([[7, "resume"], [8, "resume"]]);
    ende();
  });
});
