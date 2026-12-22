import { afterEach, describe, expect, it } from "vitest";
import L from "leaflet";
import { FALLBACK_LEVELS, keepTileLayer } from "./keepTiles";

// Echtes Leaflet in jsdom: Bilder laden nie von selbst, „load“/„error“ werden von Hand ausgelöst.
function karte(zoom = 9): { map: L.Map; el: HTMLDivElement } {
  const el = document.body.appendChild(document.createElement("div"));
  Object.defineProperty(el, "clientWidth", { value: 512 });
  Object.defineProperty(el, "clientHeight", { value: 512 });
  const map = L.map(el, { zoomAnimation: false, fadeAnimation: false, markerZoomAnimation: false, inertia: false });
  map.setView([47.8, 13.04], zoom, { animate: false });
  return { map, el };
}

const bild = (t: Element) => t.querySelector("img") as HTMLImageElement;
const zVon = (t: Element) => Number(/\/(\d+)\/\d+\/\d+\.png$/.exec(bild(t).src)?.[1]);
/** Kacheln (Rahmen) der Ebene, deren eigene Stufe `z` ist (nach Leaflets Position im Raster). */
const kacheln = (el: HTMLElement, z: number) =>
  [...el.querySelectorAll<HTMLElement>(".leaflet-tile-container")]
    .filter((c) => Number(c.dataset.z) === z)
    .flatMap((c) => [...c.querySelectorAll<HTMLElement>(".leaflet-tile")]);
const laden = (tiles: Element[]) => tiles.forEach((t) => bild(t).dispatchEvent(new Event("load")));
const fehlt = (t: Element) => bild(t).dispatchEvent(new Event("error"));

// Leaflet kennzeichnet die Stufen-Container nicht; die Stufe steht in der URL der ersten Anfrage.
function markiere(el: HTMLElement): void {
  for (const c of el.querySelectorAll<HTMLElement>(".leaflet-tile-container")) {
    const t = c.querySelector(".leaflet-tile");
    if (t && !c.dataset.z) c.dataset.z = String(zVon(t));
  }
}

describe("keepTileLayer", () => {
  let map: L.Map | null = null;
  afterEach(() => {
    map?.remove();
    map = null;
    document.body.innerHTML = "";
  });

  it("zeigt beim Hineinzoomen die vorige Stufe, bis die neuen Kacheln geladen sind", () => {
    const k = karte();
    map = k.map;
    keepTileLayer("http://t/{z}/{x}/{y}.png", { maxZoom: 16 }).addTo(map);
    markiere(k.el);
    const z9 = kacheln(k.el, 9);
    expect(z9.length).toBeGreaterThan(0);
    laden(z9);
    map.setZoom(10, { animate: false });
    markiere(k.el);
    const z10 = kacheln(k.el, 10);
    expect(z10.length).toBeGreaterThan(0);
    // Neue Stufe noch nicht da: die alte bleibt sichtbar (vergrößert).
    expect(kacheln(k.el, 9).length).toBeGreaterThan(0);
    laden(z10);
    // Neue Stufe geladen: die alte verschwindet.
    expect(kacheln(k.el, 9)).toHaveLength(0);
  });

  it("zum Vergleich: die gewöhnliche Ebene verwirft die vorige Stufe sofort (graue Fläche)", () => {
    const k = karte();
    map = k.map;
    L.tileLayer("http://t/{z}/{x}/{y}.png", { maxZoom: 16 }).addTo(map);
    const z9 = () => [...k.el.querySelectorAll<HTMLImageElement>("img.leaflet-tile")].filter((i) => i.src.includes("/9/"));
    z9().forEach((i) => {
      Object.defineProperty(i, "complete", { value: true });
      i.dispatchEvent(new Event("load"));
    });
    expect(z9().length).toBeGreaterThan(0);
    map.setZoom(10, { animate: false });
    expect(z9()).toHaveLength(0);
  });

  it("fehlende Kachel: vergrößerter Ausschnitt der nächstniedrigeren Stufe, die es gibt", () => {
    const k = karte(10);
    map = k.map;
    keepTileLayer("http://t/{z}/{x}/{y}.png", { maxZoom: 16 }).addTo(map);
    const t = k.el.querySelector<HTMLElement>(".leaflet-tile")!;
    const m = /\/10\/(\d+)\/(\d+)\.png$/.exec(bild(t).src)!;
    const [x, y] = [Number(m[1]), Number(m[2])];
    // Stufe 10 fehlt → Stufe 9, doppelt so groß, passender Viertel-Ausschnitt.
    fehlt(t);
    expect(bild(t).src).toBe(`http://t/9/${x >> 1}/${y >> 1}.png`);
    expect(bild(t).style.width).toBe("512px");
    expect(bild(t).style.left).toBe(`${-(x % 2) * 256}px`);
    expect(bild(t).style.top).toBe(`${-(y % 2) * 256}px`);
    // Stufe 9 fehlt auch → Stufe 8, viermal so groß.
    fehlt(t);
    expect(bild(t).src).toBe(`http://t/8/${x >> 2}/${y >> 2}.png`);
    expect(bild(t).style.width).toBe("1024px");
    expect(bild(t).style.left).toBe(`${-(x % 4) * 256}px`);
    bild(t).dispatchEvent(new Event("load"));
    expect(t.dataset.fallback).toBe("2");
    expect(t.classList.contains("leaflet-tile-loaded")).toBe(true);
  });

  it("gibt nach höchstens FALLBACK_LEVELS Stufen auf (Fehler an Leaflet)", () => {
    const k = karte(10);
    map = k.map;
    const layer = keepTileLayer("http://t/{z}/{x}/{y}.png", { maxZoom: 16 }).addTo(map);
    let fehler = 0;
    layer.on("tileerror", () => fehler++);
    const t = k.el.querySelector<HTMLElement>(".leaflet-tile")!;
    for (let i = 0; i <= FALLBACK_LEVELS; i++) fehlt(t);
    expect(fehler).toBe(1);
    expect(bild(t).hasAttribute("src")).toBe(false);
  });

  it("höchste Stufe der Ebene begrenzt das Hineinzoomen", () => {
    const k = karte();
    map = k.map;
    keepTileLayer("http://t/{z}/{x}/{y}.png", { maxZoom: 14, maxNativeZoom: 14 }).addTo(map);
    map.setZoom(18, { animate: false });
    expect(map.getZoom()).toBe(14);
    expect(map.getMaxZoom()).toBe(14);
  });
});
