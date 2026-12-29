import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  queryLog: vi.fn(),
  storeStatus: vi.fn(),
}));

import LogView from "./LogView.svelte";
import { queryLog, storeStatus, type LogEntry } from "../../lib/api";
import { mapView } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { applyEvent, logCallFilter, resetTerminal, settings, stationFocus, view } from "../../lib/stores";

const T0 = new Date(2026, 10, 20, 14, 5, 9).getTime();

const eintrag = (id: number, extra: Partial<LogEntry> = {}): LogEntry => ({
  id,
  started_ms: T0,
  connected_ms: T0 + 2000,
  ended_ms: T0 + 247_000,
  local: "OE2WAO",
  remote: "OE2XZR",
  via: [],
  visits: [],
  incoming: false,
  port_id: 1,
  port_name: "HAMNET",
  rx_bytes: 1536,
  tx_bytes: 512,
  end: "Local",
  ...extra,
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function waehlen(el: HTMLSelectElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

describe("LogView", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | undefined;

  async function oeffnen() {
    app = mount(LogView, { target: ziel });
    await warten();
  }

  const letzterFilter = () => vi.mocked(queryLog).mock.calls.at(-1)![0]!;

  beforeEach(() => {
    setLang("de");
    ziel = document.createElement("div");
    document.body.append(ziel);
    vi.mocked(queryLog).mockReset().mockResolvedValue([]);
    vi.mocked(storeStatus).mockReset().mockResolvedValue(null);
    resetTerminal();
    logCallFilter.set("");
    stationFocus.set(null);
    view.set("log");
  });

  afterEach(() => {
    if (app) unmount(app);
    app = undefined;
    ziel.remove();
    vi.useRealTimers();
  });

  it("eigenes Bulletin: Text statt Datenmenge, nicht als Notfall hinterlegt; Klick öffnet APRS", async () => {
    vi.mocked(queryLog).mockResolvedValue([eintrag(1, { connected_ms: null, rx_bytes: 0, tx_bytes: 0, remote: "BLN0FRA", note: "BLN0FRA: Runde", end: "Bulletin" })]);
    await oeffnen();
    const zeile = ziel.querySelector<HTMLTableRowElement>("tbody tr")!;
    expect(zeile.textContent).toContain("BLN0FRA: Runde");
    expect(zeile.className).not.toContain("emg");
    expect([zeile.cells[6]!.textContent, zeile.cells[7]!.textContent]).toEqual(["", "Bulletin gesendet"]);
    zeile.click();
    expect(get(view)).toBe("aprs");
  });

  it("eigenes Objekt: Name und Text, nicht als Notfall hinterlegt; Klick zeigt die Stelle", async () => {
    vi.mocked(queryLog).mockResolvedValue([eintrag(1, { connected_ms: null, rx_bytes: 0, tx_bytes: 0, remote: "SAMMELPL", note: "Tor 2", end: "ObjectRemoved", pos: { lat: 47.85, lon: 13.16 } })]);
    await oeffnen();
    const zeile = ziel.querySelector<HTMLTableRowElement>("tbody tr")!;
    expect(zeile.className).not.toContain("emg");
    expect(zeile.cells[7]!.textContent).toBe("Objekt gelöscht");
    zeile.click();
    expect(get(view)).toBe("aprs");
  });

  it("Notfallmeldung: hinterlegt, mit Text und Position; Klick zeigt sie auf der Karte", async () => {
    const extra = { connected_ms: null, rx_bytes: 0, tx_bytes: 0, incoming: true, note: "Fuss gebrochen", pos: { lat: 47.85, lon: 13.16 } };
    vi.mocked(queryLog).mockResolvedValue([
      eintrag(3, { ...extra, remote: "OE0BBB-9", end: "Emergency" }),
      eintrag(2, { ...extra, remote: "OE0AAA", end: "TestAlarm", pos: null }),
      eintrag(1),
    ]);
    await oeffnen();
    const [notfall, probe, normal] = [...ziel.querySelectorAll<HTMLTableRowElement>("tbody tr")];
    expect(notfall.classList.contains("emg")).toBe(true);
    expect(notfall.textContent).toContain("Fuss gebrochen");
    expect(notfall.textContent).toContain("47.85");
    expect(notfall.cells[6].textContent).toBe("");
    expect(notfall.cells[7].textContent).toBe("Notfall");
    expect(probe.classList.contains("emgtest")).toBe(true);
    expect(probe.cells[7].textContent).toBe("Probealarm");
    expect(normal.className).not.toContain("emg");
    // Ohne Position führt der Klick nirgends hin.
    probe.click();
    expect(get(view)).toBe("log");
    notfall.click();
    expect(get(view)).toBe("aprs");
    expect(mapView).toEqual({ center: { lat: 47.85, lon: 13.16 }, zoom: 14 });
  });

  it("Logbuch filtert nach eigenem Rufzeichen", async () => {
    settings.set({
      station: { default_profile: 2 },
      calls: [
        { call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] },
        { call: "OE2XKL", profiles: [{ id: 2, label: "", ssids: [0], ports: [] }] },
      ],
      ui: { lang: "de" },
    } as never);
    await oeffnen();
    expect(letzterFilter().own_call ?? "").toBe("");
    const sel = ziel.querySelector<HTMLSelectElement>("[data-log-call]")!;
    // „Alle“, dann das Standard-Rufzeichen zuerst.
    expect([...sel.options].map((o) => o.textContent?.trim())).toEqual(["Alle", "OE2XKL", "OE2WAO"]);
    expect(sel.getAttribute("aria-label")).toBe("Rufzeichen");
    waehlen(sel, "OE2XKL");
    await warten();
    expect(letzterFilter().own_call).toBe("OE2XKL");
    waehlen(sel, "");
    await warten();
    expect(letzterFilter().own_call).toBe("");
    settings.set(null);
  });

  it("Protokoll folgt dem eingestellten Datumsformat", async () => {
    vi.mocked(queryLog).mockResolvedValue([eintrag(1)]);
    settings.set({ ui: { lang: "de", date_format: "us" } } as never);
    await oeffnen();
    const z = [...ziel.querySelectorAll("tbody tr")[0].querySelectorAll("td")].map((c) => c.textContent?.trim());
    expect(z[0]).toBe("11/20/2026");
    expect(z[1]).toBe("2:05:09 PM");
    settings.set(null);
  });

  it("zeigt Datum, Beginn, Dauer, Kette, Richtung, Port, RX/TX und Ende", async () => {
    vi.mocked(queryLog).mockResolvedValue([
      eintrag(1, { visits: ["OE2XZR-8", "OE5DXL"], incoming: true }),
      eintrag(2, { connected_ms: null, ended_ms: T0 + 5000, end: "Refused" }),
    ]);
    await oeffnen();
    const zeilen = ziel.querySelectorAll("tbody tr");
    expect(zeilen.length).toBe(2);
    const z = [...zeilen[0].querySelectorAll("td")].map((c) => c.textContent?.trim());
    expect(z[0]).toBe("20.11.2026");
    expect(z[1]).toBe("14:05:09");
    expect(z[2]).toBe("4:05");
    expect(z[3]).toBe("OE2XZR › OE2XZR-8, OE5DXL");
    expect(z[4]).toBe("eingehend");
    expect(z[5]).toBe("HAMNET");
    expect(z[6]).toBe("1,5 kB / 512 B");
    expect(z[7]).toBe("selbst getrennt");
    const z2 = [...zeilen[1].querySelectorAll("td")].map((c) => c.textContent?.trim());
    expect(z2[2]).toBe("0:00");
    expect(z2[4]).toBe("ausgehend");
    expect(z2[7]).toBe("von Gegenstelle abgelehnt");
  });

  it("laufende Einträge zeigen läuft", async () => {
    vi.mocked(queryLog).mockResolvedValue([eintrag(1, { ended_ms: null, end: null })]);
    await oeffnen();
    expect(ziel.querySelector("tbody tr td:last-child")?.textContent?.trim()).toBe("läuft");
  });

  it("Suche, Richtung und Zeitraum gehen als Filter an queryLog", async () => {
    await oeffnen();
    expect(letzterFilter()).toMatchObject({ call: "", direction: null, limit: 500 });
    const t0 = Date.now();
    expect(letzterFilter().since_ms!).toBeGreaterThan(t0 - 30 * 86_400_000 - 60_000);
    expect(letzterFilter().since_ms!).toBeLessThanOrEqual(t0 - 30 * 86_400_000 + 60_000);

    const such = ziel.querySelector<HTMLInputElement>("input[type=search]")!;
    such.value = "oe1";
    such.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise((r) => setTimeout(r, 300));
    await warten();
    expect(letzterFilter().call).toBe("oe1");

    const [dir, range] = ziel.querySelectorAll<HTMLSelectElement>("select:not([data-log-call])");
    waehlen(dir, "in");
    await warten();
    expect(letzterFilter().direction).toBe(true);
    waehlen(dir, "out");
    await warten();
    expect(letzterFilter().direction).toBe(false);
    waehlen(range, "7");
    await warten();
    expect(letzterFilter().since_ms!).toBeGreaterThan(Date.now() - 7 * 86_400_000 - 60_000);
    waehlen(range, "all");
    await warten();
    expect(letzterFilter().since_ms).toBeNull();
  });

  it("Suche fragt erst nach 250 ms Ruhe ab, nicht bei jeder Taste", async () => {
    vi.useFakeTimers();
    await oeffnen();
    const n = vi.mocked(queryLog).mock.calls.length;
    const such = ziel.querySelector<HTMLInputElement>("input[type=search]")!;
    for (const v of ["o", "oe", "oe1"]) {
      such.value = v;
      such.dispatchEvent(new Event("input", { bubbles: true }));
      await vi.advanceTimersByTimeAsync(100);
    }
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n);
    await vi.advanceTimersByTimeAsync(149);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n);
    await vi.advanceTimersByTimeAsync(1);
    await warten();
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n + 1);
    expect(letzterFilter().call).toBe("oe1");
    // Rufzeichenfilter von außen (Sprung aus der Stationsansicht) gilt sofort.
    logCallFilter.set("OE5DXL");
    await warten();
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n + 2);
    expect(letzterFilter().call).toBe("OE5DXL");
    await vi.advanceTimersByTimeAsync(1000);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n + 2);
  });

  it("übernimmt logCallFilter beim Öffnen", async () => {
    logCallFilter.set("OE1ABC");
    await oeffnen();
    expect(letzterFilter().call).toBe("OE1ABC");
    expect(ziel.querySelector<HTMLInputElement>("input[type=search]")!.value).toBe("OE1ABC");
  });

  it("Klick auf Zeile springt zur Station (bei Kette die letzte besuchte)", async () => {
    vi.mocked(queryLog).mockResolvedValue([
      eintrag(1, { visits: ["OE2XZR-8", "OE5DXL"] }),
      eintrag(2, { remote: "OE9XYZ" }),
    ]);
    await oeffnen();
    const zeilen = ziel.querySelectorAll<HTMLElement>("tbody tr");
    zeilen[0].click();
    expect(get(stationFocus)).toEqual({ call: "OE5DXL" });
    expect(get(view)).toBe("stations");
    view.set("log");
    zeilen[1].click();
    expect(get(stationFocus)).toEqual({ call: "OE9XYZ" });
  });

  it("fragt bei laufenden Einträgen alle 5 s neu ab, sonst nicht", async () => {
    vi.useFakeTimers();
    vi.mocked(queryLog).mockResolvedValue([eintrag(1, { ended_ms: null, end: null })]);
    await oeffnen();
    const n = vi.mocked(queryLog).mock.calls.length;
    await vi.advanceTimersByTimeAsync(5000);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n + 1);

    vi.mocked(queryLog).mockResolvedValue([eintrag(1)]);
    await vi.advanceTimersByTimeAsync(5000);
    await warten();
    const m = vi.mocked(queryLog).mock.calls.length;
    await vi.advanceTimersByTimeAsync(20_000);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(m);
  });

  it("räumt den Zeitgeber beim Schließen auf", async () => {
    vi.useFakeTimers();
    vi.mocked(queryLog).mockResolvedValue([eintrag(1, { ended_ms: null, end: null })]);
    await oeffnen();
    unmount(app!);
    app = undefined;
    const n = vi.mocked(queryLog).mock.calls.length;
    await vi.advanceTimersByTimeAsync(20_000);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n);
  });

  it("SessionState Disconnected löst sofort eine Abfrage aus", async () => {
    await oeffnen();
    const n = vi.mocked(queryLog).mock.calls.length;
    applyEvent({ type: "SessionState", id: 7, state: "Disconnected", reason: null });
    await warten();
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n + 1);
  });

  it("Rennen: Eintrag fehlt bei der ersten Abfrage nach dem Ereignis, die Nachfrage findet ihn", async () => {
    vi.useFakeTimers();
    await oeffnen();
    const n = vi.mocked(queryLog).mock.calls.length;
    vi.mocked(queryLog).mockResolvedValueOnce([]).mockResolvedValue([eintrag(1, { ended_ms: null, end: null })]);
    applyEvent({
      type: "SessionOpened",
      id: 5,
      local: "OE2WAO",
      remote: "OE2XZR",
      port: 1,
      via: [],
      incoming: false,
      ssid_auto: false,
    } as never);
    await warten();
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n + 1);
    expect(ziel.querySelectorAll("tbody tr").length).toBe(0);
    await vi.advanceTimersByTimeAsync(1000);
    await warten();
    expect(ziel.querySelectorAll("tbody tr").length).toBe(1);
  });

  it("fragt weiter ab, solange eine Sitzung offen ist, auch ohne sichtbaren laufenden Eintrag", async () => {
    vi.useFakeTimers();
    await oeffnen();
    applyEvent({
      type: "SessionOpened",
      id: 5,
      local: "OE2WAO",
      remote: "OE2XZR",
      port: 1,
      via: [],
      incoming: false,
      ssid_auto: false,
    } as never);
    await warten();
    await vi.advanceTimersByTimeAsync(1000);
    const n = vi.mocked(queryLog).mock.calls.length;
    await vi.advanceTimersByTimeAsync(5000);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(n + 1);
    // Zeile noch laufend: weiter abfragen, bis sie beendet ist.
    vi.mocked(queryLog).mockResolvedValue([eintrag(1, { ended_ms: null, end: null })]);
    applyEvent({ type: "SessionState", id: 5, state: "Disconnected", reason: null });
    await warten();
    await vi.advanceTimersByTimeAsync(1000);
    const m = vi.mocked(queryLog).mock.calls.length;
    await vi.advanceTimersByTimeAsync(5000);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(m + 1);
    vi.mocked(queryLog).mockResolvedValue([eintrag(1)]);
    await vi.advanceTimersByTimeAsync(5000);
    const k = vi.mocked(queryLog).mock.calls.length;
    await vi.advanceTimersByTimeAsync(20_000);
    expect(vi.mocked(queryLog).mock.calls.length).toBe(k);
  });

  it("meldet ein nicht verfügbares Protokoll", async () => {
    vi.mocked(storeStatus).mockResolvedValue("kaputt");
    await oeffnen();
    expect(ziel.textContent).toContain("kaputt");
    expect(queryLog).not.toHaveBeenCalled();
  });
});
