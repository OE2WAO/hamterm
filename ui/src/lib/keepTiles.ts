// Kachel-Ebene für die APRS-Karte: keine grauen Flächen.
//
// 1. Vorige Stufe stehen lassen: Leaflet verwirft ohne Zoom-Animation bei jedem
//    Zoom- oder Sprungschritt alle Kacheln (`viewprereset` → `_invalidateAll`);
//    bis die neue Stufe geladen ist, bliebe die Karte grau. Ohne dieses
//    Verwerfen greift Leaflets eigenes Zurückhalten (`_retainParent`/
//    `_retainChildren`): Kacheln der vorigen Stufe bleiben vergrößert (bzw.
//    verkleinert) sichtbar, bis die neuen geladen sind.
// 2. Fehlende Kachel ersetzen: Liefert keine Quelle die Kachel, zeigt die
//    Ebene den passenden Ausschnitt der nächstniedrigeren Stufe, die es gibt,
//    vergrößert (unscharf).
import L from "leaflet";

/** Höchstens so viele Stufen nach oben suchen (Faktor 2^8 = 256). */
export const FALLBACK_LEVELS = 8;

/** `Base` ohne das Verwerfen aller Kacheln vor einem Neuaufbau der Ansicht. */
export function keepLevels<T extends typeof L.TileLayer>(Base: T): T {
  return Base.extend({
    getEvents(this: L.TileLayer) {
      const ev = Base.prototype.getEvents!.call(this) as Record<string, unknown>;
      delete ev.viewprereset;
      return ev;
    },
  }) as unknown as T;
}

type UrlLayer = L.TileLayer & { _url: string; options: L.TileLayerOptions };

/** Adresse einer Kachel aus der URL-Vorlage der Ebene. */
function urlFor(layer: UrlLayer, z: number, x: number, y: number): string {
  return L.Util.template(layer._url, { ...layer.options, z, x, y, s: "", r: "" });
}

/** Kachel als Rahmen mit Bild; fehlt sie, der vergrößerte Ausschnitt einer niedrigeren Stufe. */
function createTile(this: UrlLayer, coords: L.Coords, done: L.DoneCallback): HTMLElement {
  const size = this.getTileSize();
  const box = document.createElement("div");
  box.style.overflow = "hidden";
  const img = document.createElement("img");
  img.alt = "";
  img.setAttribute("role", "presentation");
  img.style.position = "absolute";
  img.style.maxWidth = "none";
  img.style.width = `${size.x}px`;
  img.style.height = `${size.y}px`;
  box.appendChild(img);
  // Leaflet bricht beim Zoomen unfertige Kacheln ab und fragt dazu `complete`
  // (beim Bild eingebaut); ohne das verschwänden auch fertige der alten Stufe.
  let fertig = false;
  Object.defineProperty(box, "complete", { get: () => fertig });
  let up = 0;
  img.onload = () => {
    fertig = true;
    if (up > 0) box.dataset.fallback = String(up);
    done(undefined, box);
  };
  img.onerror = () => {
    up += 1;
    const z = coords.z - up;
    if (up > FALLBACK_LEVELS || z < 0) {
      fertig = true;
      img.onload = img.onerror = null;
      img.removeAttribute("src");
      done(new Error("Kachel fehlt"), box);
      return;
    }
    // Ausschnitt der Kachel (x >> up, y >> up) in Stufe z, um 2^up vergrößert.
    const f = 2 ** up;
    const px = Math.floor(coords.x / f);
    const py = Math.floor(coords.y / f);
    img.style.width = `${size.x * f}px`;
    img.style.height = `${size.y * f}px`;
    img.style.left = `${-(coords.x - px * f) * size.x}px`;
    img.style.top = `${-(coords.y - py * f) * size.y}px`;
    img.src = urlFor(this, z, px, py);
  };
  img.src = urlFor(this, coords.z, coords.x, coords.y);
  return box;
}

/** Kachel-Ebene mit URL-Vorlage: vorige Stufe stehen lassen, fehlende Kacheln vergrößert ersetzen. */
export function keepTileLayer(url: string, opts: L.TileLayerOptions): L.TileLayer {
  const Ctor = keepLevels(L.TileLayer).extend({ createTile }) as unknown as new (url: string, o: L.TileLayerOptions) => L.TileLayer;
  const layer = new Ctor(url, opts);
  // Entladene Kachel: Laden und Ersatzsuche beenden.
  layer.on("tileunload", (e: L.TileEvent) => {
    const img = e.tile.firstElementChild as HTMLImageElement | null;
    if (!img) return;
    img.onload = img.onerror = null;
    img.removeAttribute("src");
  });
  return layer;
}
