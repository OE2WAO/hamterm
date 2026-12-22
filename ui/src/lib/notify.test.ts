import { describe, expect, it, vi } from "vitest";

vi.mock("./api", () => ({
  requestAttention: vi.fn(),
  setUnreadTitle: vi.fn(),
  showNotification: vi.fn(),
}));

import { anlass, ersteZeile, Melder, PAUSE_MS, type Aktionen } from "./notify";
import type { NotifySettings } from "./api";

const ALLE: NotifySettings = { flash: true, toast: true, badge: true, sound: true };
const AB_WERK: NotifySettings = { flash: true, toast: false, badge: false, sound: false };

function aufbau() {
  const a = {
    flash: vi.fn(() => Promise.resolve()),
    title: vi.fn((_n: number) => Promise.resolve()),
    toast: vi.fn((_t: string, _b: string) => Promise.resolve()),
    sound: vi.fn(),
  } satisfies Aktionen;
  const uhr = { t: 0 };
  return { a, uhr, m: new Melder(a, () => {}, () => uhr.t) };
}

describe("Hinweise bei inaktivem Fenster", () => {
  it("aktives Fenster: kein Hinweis", () => {
    const { a, m } = aufbau();
    m.melden(anlass.daten(1), "T", "x", ALLE);
    m.melden(anlass.eingehend(2), "T", "x", ALLE);
    expect(a.flash).not.toHaveBeenCalled();
    expect(a.toast).not.toHaveBeenCalled();
    expect(a.sound).not.toHaveBeenCalled();
  });

  it("ab Werk nur Blinken", () => {
    const { a, m } = aufbau();
    m.blur();
    m.melden(anlass.daten(1), "T", "x", AB_WERK);
    expect(a.flash).toHaveBeenCalledTimes(1);
    expect(a.title).not.toHaveBeenCalled();
    expect(a.toast).not.toHaveBeenCalled();
    expect(a.sound).not.toHaveBeenCalled();
  });

  it("jede Nachricht zählt, Hinweis erneut nach einer Pause", () => {
    const { a, uhr, m } = aufbau();
    m.blur();
    m.melden(anlass.daten(1), "Neue Daten von OE2XZR-8", "Hallo Mike", ALLE);
    // Weitere Frames derselben Ausgabe kurz danach: zählen, aber kein neuer Hinweis.
    uhr.t = 50;
    m.melden(anlass.daten(1), "Neue Daten von OE2XZR-8", "mehr", ALLE);
    uhr.t = 2900;
    m.melden(anlass.daten(1), "Neue Daten von OE2XZR-8", "noch mehr", ALLE);
    expect(a.flash).toHaveBeenCalledTimes(1);
    expect(a.sound).toHaveBeenCalledTimes(1);
    expect(a.title.mock.calls.map((c) => c[0])).toEqual([1, 2, 3]);

    // Neue Nachricht nach einer Pause: wieder Hinweis.
    uhr.t = 2900 + PAUSE_MS;
    m.melden(anlass.daten(1), "Neue Daten von OE2XZR-8", "Antwort", ALLE);
    expect(a.flash).toHaveBeenCalledTimes(2);
    expect(a.sound).toHaveBeenCalledTimes(2);
    expect(a.toast.mock.calls).toEqual([
      ["Neue Daten von OE2XZR-8", "Hallo Mike"],
      ["Neue Daten von OE2XZR-8", "Antwort"],
    ]);
    expect(a.title).toHaveBeenLastCalledWith(4);
  });

  it("Anlässe sind getrennt: eingehende Verbindung und Daten anderer Tabs melden sofort", () => {
    const { a, m } = aufbau();
    m.blur();
    m.melden(anlass.daten(1), "Neue Daten von OE2XZR-8", "Hallo", ALLE);
    m.melden(anlass.eingehend(2), "Eingehende Verbindung von OE5DXL", "an OE2WAO über Port SIM", ALLE);
    m.melden(anlass.daten(2), "Neue Daten von OE5DXL", "hi", ALLE);
    expect(a.flash).toHaveBeenCalledTimes(3);
    expect(a.sound).toHaveBeenCalledTimes(3);
    expect(a.title.mock.calls.map((c) => c[0])).toEqual([1, 2, 3]);
  });

  it("Fokus setzt Zähler und Pause zurück", () => {
    const { a, m } = aufbau();
    m.blur();
    m.melden(anlass.daten(1), "T", "a", ALLE);
    m.melden(anlass.daten(1), "T", "b", ALLE);
    m.fokus();
    expect(a.title).toHaveBeenLastCalledWith(0);
    m.blur();
    m.melden(anlass.daten(1), "T", "c", ALLE);
    expect(a.flash).toHaveBeenCalledTimes(2);
    expect(a.title).toHaveBeenLastCalledWith(1);
  });

  it("stummgeschalteter Tab: kein Hinweisfenster und kein Ton, Blinken und Zähler bleiben", () => {
    const { a, m } = aufbau();
    m.blur();
    m.melden(anlass.daten(1), "T", "x", ALLE, true);
    expect(a.toast).not.toHaveBeenCalled();
    expect(a.sound).not.toHaveBeenCalled();
    expect(a.flash).toHaveBeenCalledTimes(1);
    expect(a.title).toHaveBeenLastCalledWith(1);
  });

  it("ohne Zähler wird der Titel beim Fokus nicht angefasst", () => {
    const { a, m } = aufbau();
    m.blur();
    m.melden(anlass.daten(1), "T", "x", AB_WERK);
    m.fokus();
    expect(a.title).not.toHaveBeenCalled();
  });

  it("ohne geladene Einstellungen kein Hinweis", () => {
    const { a, m } = aufbau();
    m.blur();
    m.melden(anlass.daten(1), "T", "x", undefined);
    expect(a.flash).not.toHaveBeenCalled();
  });

  it("erste Zeile", () => {
    expect(ersteZeile("\n  \n abc \n d")).toBe("abc");
    expect(ersteZeile("")).toBe("");
  });
});
