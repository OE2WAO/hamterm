import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", async () => {
  const echt = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
  return {
    ...echt,
    aprsBulletinsRead: vi.fn(() => Promise.resolve()),
    aprsDeletePeer: vi.fn(() => Promise.resolve()),
    openUrl: vi.fn(() => Promise.resolve()),
  };
});

import AprsBulletins from "./AprsBulletins.svelte";
import { aprsBulletinsRead, aprsDeletePeer, openUrl, type AprsMsgRow, type AprsStation } from "../../lib/api";
import { aprsMessages, aprsStations, NET_PORT } from "../../lib/aprs";
import { aprsBulletinsAll, bulletinSections } from "../../lib/aprsBulletins";
import { setLang } from "../../lib/i18n";

const NOW = Date.now();
const MIN = 60_000;
const bln = (id: number, peer: string, text: string, over: Partial<AprsMsgRow> = {}): AprsMsgRow => ({
  id, own_call: "OE2WAO", peer, outgoing: false, text, number: null, state: null, tries: 0, created_ms: NOW - 5 * MIN,
  last_tx_ms: null, done_ms: null, port: NET_PORT, read: false, bulletin: true, ...over,
});

describe("AprsBulletins", () => {
  let ziel: HTMLElement;
  const onselect = vi.fn();
  const zeige = (rows: AprsMsgRow[]) => {
    aprsMessages.set(rows);
    const own = { lat: 47.8, lon: 13.04 };
    const sections = bulletinSections(rows, { ownCall: "OE2WAO", own, all: true, now: NOW, pos: () => own });
    const c = mount(AprsBulletins, { target: ziel, props: { sections, hasOwn: true, onselect } });
    flushSync();
    return c;
  };
  const q = (s: string) => ziel.querySelector<HTMLElement>(s)!;
  const klick = (id: string) => {
    q(`[data-testid="${id}"]`).click();
    flushSync();
  };
  const abschnitt = (id: string) => q(`[data-testid="aprs-bln-section"][data-id="${id}"]`);

  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    aprsStations.set(new Map());
    aprsBulletinsAll.set(false);
    vi.clearAllMocks();
  });

  it("Abschnitte: Warnungen offen, Gruppen zu, Klick klappt auf; Neues fett", () => {
    const c = zeige([bln(1, "BLN1WX/OE0AAA", "Sturm"), bln(2, "BLN1/OE0AAA", "Runde", { read: true }), bln(3, "BLN1EQ/OE0AAA", "Beben")]);
    expect(abschnitt("warning").textContent).toContain("Warnungen");
    expect(abschnitt("warning").querySelector(".ln.new")?.textContent).toContain("Sturm");
    expect(abschnitt("general").querySelector(".ln.new")).toBeNull();
    const eq = abschnitt("group-EQ");
    expect(eq.textContent).toContain("Gruppe EQ");
    expect(eq.textContent).not.toContain("Beben");
    // Zugeklappt verrät der Zähler, dass Neues darin steht.
    expect(eq.querySelector(".badge")?.textContent).toBe("1");
    eq.querySelector<HTMLButtonElement>(".head")!.click();
    flushSync();
    expect(eq.textContent).toContain("Beben");
    unmount(c);
  });

  it("frühere Texte: erst auf Wunsch, in Schritten zu 20", () => {
    const rows = Array.from({ length: 31 }, (_, i) => bln(i + 1, "BLN1/OE0AAA", `Text ${i + 1}`, { created_ms: NOW - 60 * MIN + i * MIN }));
    const c = zeige(rows);
    const zeilen = () => [...ziel.querySelectorAll(".ln > span")].map((e) => (e.textContent ?? "").replace(e.querySelector("small")?.textContent ?? "", ""));
    expect(zeilen()).toEqual(["Text 31"]);
    expect(q('[data-testid="aprs-bln-earlier"]').textContent).toContain("30 frühere");
    klick("aprs-bln-earlier");
    expect(zeilen().length).toBe(21);
    expect(zeilen()[1]).toBe("Text 30");
    klick("aprs-bln-more");
    expect(zeilen().length).toBe(31);
    expect(q('[data-testid="aprs-bln-more"]')).toBeNull();
    klick("aprs-bln-earlier");
    expect(zeilen()).toEqual(["Text 31"]);
    unmount(c);
  });

  it("„Alle gelesen“ markiert bis zur neuesten bekannten Zeile; Fehler bleibt sichtbar", async () => {
    const c = zeige([bln(4, "BLN1/OE0AAA", "a"), bln(9, "BLN2/OE0AAA", "b")]);
    vi.mocked(aprsBulletinsRead).mockRejectedValueOnce("Datenbank gesperrt");
    klick("aprs-bln-read");
    await tick();
    await tick();
    flushSync();
    expect(ziel.querySelector('[role="alert"]')?.textContent).toContain("Datenbank gesperrt");
    expect(get(aprsMessages).some((m) => m.read)).toBe(false);
    klick("aprs-bln-read");
    await tick();
    await tick();
    flushSync();
    expect(aprsBulletinsRead).toHaveBeenLastCalledWith(9);
    expect(get(aprsMessages).every((m) => m.read)).toBe(true);
    expect((q('[data-testid="aprs-bln-read"]') as HTMLButtonElement).disabled).toBe(true);
    unmount(c);
  });

  it("Umkreis und Alle umschalten; Rufzeichen einer bekannten Station führt zur Karte; Links gehen auf", () => {
    aprsStations.set(new Map([["OE0AAA", { key: "OE0AAA" } as AprsStation]]));
    const c = zeige([bln(1, "BLN1/OE0AAA", "Info https://a.example/x"), bln(2, "BLN1/OE0BBB", "unbekannt")]);
    expect(q('[data-testid="aprs-bln-near"]').textContent).toBe("bis 200 km");
    klick("aprs-bln-all");
    expect(get(aprsBulletinsAll)).toBe(true);
    klick("aprs-bln-near");
    expect(get(aprsBulletinsAll)).toBe(false);
    const rufe = [...ziel.querySelectorAll<HTMLButtonElement>("button.call")];
    expect(rufe.map((b) => b.textContent)).toEqual(["OE0AAA"]);
    rufe[0]!.click();
    expect(onselect).toHaveBeenCalledWith("OE0AAA");
    q('[role="link"]').click();
    expect(openUrl).toHaveBeenCalledWith("https://a.example/x");
    unmount(c);
  });

  it("Löschen braucht zwei Klicks und lässt Nachrichten stehen", async () => {
    const c = zeige([bln(1, "BLN1/OE0AAA", "a"), bln(2, "BLN2/OE0AAA", "b"), bln(3, "OE0AAA", "an uns", { bulletin: false })]);
    klick("aprs-bln-delete");
    expect(aprsDeletePeer).not.toHaveBeenCalled();
    klick("aprs-bln-delete");
    await vi.waitFor(() => expect(get(aprsMessages).map((m) => m.id)).toEqual([3]));
    expect(vi.mocked(aprsDeletePeer).mock.calls).toEqual([["OE2WAO", "BLN1/OE0AAA"], ["OE2WAO", "BLN2/OE0AAA"]]);
    unmount(c);
  });
});
