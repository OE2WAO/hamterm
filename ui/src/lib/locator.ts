// Maidenhead-Locator prüfen; Regel wie im Backend (crates/hamterm-app/src/locator.rs):
// 4, 6 oder 8 Zeichen, Feld A–R, Quadrat 0–9, Subquadrat A–X, erweitert 0–9,
// Groß-/Kleinschreibung egal.
const LOCATOR = /^[A-R]{2}[0-9]{2}([A-X]{2}([0-9]{2})?)?$/i;

/** Ist `loc` ein gültiger Locator? Die leere Eingabe ist hier ungültig (Aufrufer entscheiden). */
export function validLocator(loc: string): boolean {
  return LOCATOR.test(loc);
}

/** Mitte des Locator-Feldes als Position; ungültig → `null`. */
export function locatorCenter(loc: string): { lat: number; lon: number } | null {
  if (!validLocator(loc)) return null;
  const l = loc.toUpperCase();
  const code = (i: number, base: string) => l.charCodeAt(i) - base.charCodeAt(0);
  // Feld 20°×10°, Quadrat 2°×1°, Subquadrat 5′×2,5′, erweitert 30″×15″.
  let lon = -180 + code(0, "A") * 20 + code(2, "0") * 2;
  let lat = -90 + code(1, "A") * 10 + code(3, "0");
  let w = 2;
  let h = 1;
  if (l.length >= 6) {
    w /= 24;
    h /= 24;
    lon += code(4, "A") * w;
    lat += code(5, "A") * h;
  }
  if (l.length === 8) {
    w /= 10;
    h /= 10;
    lon += code(6, "0") * w;
    lat += code(7, "0") * h;
  }
  return { lat: lat + h / 2, lon: lon + w / 2 };
}
