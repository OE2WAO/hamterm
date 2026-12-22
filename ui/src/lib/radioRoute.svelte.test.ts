// Gemeinsame Eingabelogik der Funkwege (PR-Box über Funk, Winlink über Packet).
import { describe, expect, it, vi } from "vitest";
import { radioIntervalInput } from "./mail";
import { RadioRouteForm } from "./radioRoute.svelte";
import { setLang } from "./i18n";

type R = { box: string; via: string; interval_min: number; enabled: boolean };

function feld(v: string): HTMLInputElement {
  const el = document.createElement("input");
  el.value = v;
  return el;
}

/** Formular mit gespeichertem Stand `r`; `fehler`: Antwort des Backends (sonst gespeichert). */
function formular(r: R, fehler: string | null = null, opt: { switchText?: (e: string, tr: (k: string) => string) => string } = {}) {
  const stand = { r };
  const save = vi.fn((f: (r: R) => R, onError: (e: string) => void) => {
    if (fehler !== null) {
      onError(fehler);
      return Promise.resolve(false);
    }
    stand.r = f(stand.r);
    return Promise.resolve(true);
  });
  const onStart = vi.fn();
  const form = new RadioRouteForm<R>({ save, onStart, ...opt });
  return { form, save, onStart, stand };
}

const warten = () => new Promise((r) => setTimeout(r, 0));
const basis: R = { box: "OE2XZR-8", via: "", interval_min: 30, enabled: false };

describe("radioIntervalInput (Funk-Intervall, gemeinsam für PR-Box und Winlink)", () => {
  it("0 = aus, kleiner als 10 wird 10 (angehoben), Unsinn verworfen, negativ = aus", () => {
    expect(radioIntervalInput("0")).toEqual({ value: 0, raised: false });
    expect(radioIntervalInput("5")).toEqual({ value: 10, raised: true });
    expect(radioIntervalInput("30")).toEqual({ value: 30, raised: false });
    expect(radioIntervalInput("-3")).toEqual({ value: 0, raised: false });
    expect(radioIntervalInput("")).toBeNull();
    expect(radioIntervalInput("abc")).toBeNull();
  });
});

describe("RadioRouteForm", () => {
  it("Rufzeichen-Feld: groß und getrimmt; Fehler unter „Pfad“ (übersetzt), Feld springt zurück", async () => {
    setLang("en");
    const { form, save, onStart } = formular(basis, "Gateway-Rufzeichen mit SSID angeben (z. B. OE2XZR-11)");
    const el = feld(" oe2xzr ");
    form.target("box", basis.box, el);
    expect(form.busy).toBe(true);
    await warten();
    expect(save).toHaveBeenCalledTimes(1);
    expect(onStart).toHaveBeenCalledTimes(1);
    expect(form.pathError).toContain("Gateway callsign with SSID");
    expect(form.error).toBe("");
    expect(el.value).toBe("OE2XZR-8");
    expect(form.busy).toBe(false);
  });

  it("Pfad: Eingabe bleibt bei Fehler sichtbar, nach Erfolg zurückgesetzt; unverändert speichert nicht", async () => {
    setLang("de");
    const a = formular(basis, "Rufzeichen nach V fehlt");
    a.form.via(basis.via, feld(" V "));
    await warten();
    expect(a.form.pathInput).toBe("V");
    expect(a.form.pathError).toBe("Rufzeichen nach V fehlt");
    const b = formular(basis);
    b.form.via(basis.via, feld("V OE2XGR"));
    await warten();
    expect(b.stand.r.via).toBe("V OE2XGR");
    expect(b.form.pathInput).toBeNull();
    b.form.via("V OE2XGR", feld("V OE2XGR"));
    expect(b.save).toHaveBeenCalledTimes(1);
  });

  it("Intervall: angehoben mit Hinweis, Fehler springt zurück, Unsinn ohne Speichern", async () => {
    const a = formular(basis);
    const el = feld("5");
    a.form.interval(basis.interval_min, el);
    await warten();
    expect(a.stand.r.interval_min).toBe(10);
    expect(el.value).toBe("10");
    expect(a.form.raised).toBe(true);
    const b = formular(basis, "kaputt");
    const el2 = feld("60");
    b.form.interval(basis.interval_min, el2);
    await warten();
    expect(el2.value).toBe("30");
    expect(b.form.error).toBe("kaputt");
    const el3 = feld("abc");
    b.form.interval(basis.interval_min, el3);
    expect(el3.value).toBe("30");
    expect(b.save).toHaveBeenCalledTimes(1);
  });

  it("übrige Fehler unter dem Schalter: unverändert, mit switchText aufbereitet", async () => {
    const a = formular(basis, "Ungültiges Rufzeichen „X“");
    a.form.change((r) => ({ ...r, enabled: true }));
    await warten();
    expect(a.form.error).toBe("Ungültiges Rufzeichen „X“");
    setLang("en");
    const b = formular(basis, "Gateway-Rufzeichen fehlt", { switchText: (e, tr) => `[${tr("eng_wl_gateway_missing")}|${e}]` });
    b.form.change((r) => ({ ...r, enabled: true }));
    await warten();
    expect(b.form.error).toBe("[Gateway callsign missing|Gateway-Rufzeichen fehlt]");
    b.form.reset();
    expect(b.form.error).toBe("");
  });
});
