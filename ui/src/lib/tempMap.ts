// Temperaturkarte wie in aprsmap (zweites „w“, aprsmap.mod `metercolor("T")`, dxlAPRS,
// Christian Rabler OE5DXL, GPL-2.0-or-later): Jede Wetterstation wirkt in einem Kreis
// mit Radius 2^(Zoom+0,2) Pixel (höchstens 1000), Gewicht (1 − d/r)^4; überlappende
// Kreise mitteln die Temperatur gewichtet. Farben von −30 bis +50 °C in 2-Grad-Stufen.

/** Untere und obere Grenze der Farbskala in °C (aprsmap TMIN/TMAX). */
export const TEMP_MIN = -30;
export const TEMP_MAX = 50;

// Farbtabelle aus aprsmap (Werte dort ×2), 39 Stufen zu 2 °C ab −30 °C.
const RED = [33, 63, 112, 156, 199, 47, 104, 156, 255, 255, 7, 7, 7, 7, 7, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 219, 156, 128, 104, 82, 63, 43, 26, 13, 4];
const GRN = [33, 63, 112, 156, 199, 7, 7, 7, 7, 82, 0, 33, 82, 156, 255, 47, 81, 128, 186, 255, 255, 219, 186, 156, 128, 104, 82, 47, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const BLU = [33, 63, 112, 156, 199, 47, 104, 156, 255, 255, 156, 255, 255, 255, 255, 0, 0, 0, 0, 0, 7, 7, 7, 7, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/** Farbe einer Temperatur (°C) als [r, g, b], 0–255 (Stufe wie in aprsmap). */
export function tempColor(c: number): [number, number, number] {
  const i = Math.max(0, Math.min(RED.length - 1, Math.floor((Math.max(TEMP_MIN, Math.min(TEMP_MAX, c)) - TEMP_MIN) / 2)));
  const d = (v: number) => Math.min(255, v * 2);
  return [d(RED[i]!), d(GRN[i]!), d(BLU[i]!)];
}

/**
 * Farbe stufenlos zwischen den Stufen (Mitte einer Stufe = deren Farbe). Anders als in aprsmap
 * (harte 2-Grad-Stufen), damit die Übergänge auf dem groben Raster nicht treppig wirken.
 */
export function tempColorSmooth(c: number): [number, number, number] {
  const x = (Math.max(TEMP_MIN, Math.min(TEMP_MAX, c)) - TEMP_MIN) / 2 - 0.5;
  const i = Math.max(0, Math.min(RED.length - 1, Math.floor(x)));
  const j = Math.min(RED.length - 1, i + 1);
  const f = Math.max(0, Math.min(1, x - i));
  const mix = (a: number[], k: number) => Math.min(255, Math.round((a[i]! * (1 - f) + a[j]! * f) * 2));
  return [mix(RED, 0), mix(GRN, 1), mix(BLU, 2)];
}

/** Wirkradius in Bildschirmpixeln bei einer Zoomstufe. */
export function tempRadius(zoom: number): number {
  return Math.min(1000, Math.trunc(2 ** (zoom + 0.2)));
}

/** Eine Wetterstation in Bildschirmpixeln mit Temperatur in °C. */
export interface TempPoint {
  x: number;
  y: number;
  t: number;
}

/**
 * Farbbild der Temperaturen in einem Raster (`step` Pixel je Zelle, spart Rechenzeit; das Bild
 * wird beim Zeichnen geglättet vergrößert). Zellen ohne Station im Umkreis bleiben durchsichtig.
 * Liefert RGBA-Werte für `cols` × `rows` Zellen.
 */
export function tempGrid(
  points: TempPoint[],
  width: number,
  height: number,
  radius: number,
  step: number,
  alpha = 150,
): { cols: number; rows: number; data: Uint8ClampedArray } {
  const cols = Math.max(1, Math.ceil(width / step));
  const rows = Math.max(1, Math.ceil(height / step));
  const sumW = new Float32Array(cols * rows);
  const sumWT = new Float32Array(cols * rows);
  const r = Math.max(1, radius);
  for (const p of points) {
    if (p.x < -r || p.x > width + r || p.y < -r || p.y > height + r) continue;
    const c0 = Math.max(0, Math.floor((p.x - r) / step));
    const c1 = Math.min(cols - 1, Math.ceil((p.x + r) / step));
    const r0 = Math.max(0, Math.floor((p.y - r) / step));
    const r1 = Math.min(rows - 1, Math.ceil((p.y + r) / step));
    for (let row = r0; row <= r1; row++) {
      const dy = row * step + step / 2 - p.y;
      for (let col = c0; col <= c1; col++) {
        const dx = col * step + step / 2 - p.x;
        const d = Math.sqrt(dx * dx + dy * dy);
        if (d >= r) continue;
        let f = 1 - d / r;
        f = f * f;
        f = f * f;
        const i = row * cols + col;
        sumW[i]! += f;
        sumWT[i]! += f * p.t;
      }
    }
  }
  const data = new Uint8ClampedArray(cols * rows * 4);
  for (let i = 0; i < cols * rows; i++) {
    const w = sumW[i]!;
    if (w <= 0) continue;
    const [cr, cg, cb] = tempColorSmooth(sumWT[i]! / w);
    data[i * 4] = cr;
    data[i * 4 + 1] = cg;
    data[i * 4 + 2] = cb;
    // Zum Rand des Wirkkreises hin weich auslaufen.
    data[i * 4 + 3] = Math.round(alpha * Math.min(1, w * 8));
  }
  return { cols, rows, data };
}

/** Eine Wetterstation für die Plausibilitätsprüfung. */
export interface TempStation {
  key: string;
  lat: number;
  lon: number;
  /** °C */
  t: number;
  /** Geländehöhe in m (SRTM), `null` ohne Höhendaten. */
  h: number | null;
}

/** Außerhalb davon (°C) ist ein Wert auch ohne Nachbarn unplausibel (Sensorfehler). */
export const PLAUS_ABS_MIN = -60;
export const PLAUS_ABS_MAX = 60;
/** Wert, den es im Freien nicht gibt (Sensorfehler). */
export const tempImpossible = (c: number): boolean => c < PLAUS_ABS_MIN || c > PLAUS_ABS_MAX;
/** Nachbarn in diesem Umkreis (km) zählen für die Prüfung. */
export const PLAUS_RADIUS_KM = 40;
/** Sind es dort weniger als `PLAUS_NEAREST`, zählen die nächsten so vielen bis zu dieser Entfernung (km). */
export const PLAUS_FAR_KM = 100;
export const PLAUS_NEAREST = 5;
/** Mindestzahl an Nachbarn, sonst wird nicht geprüft. */
export const PLAUS_MIN_NEIGHBOURS = 3;
/** Erlaubte Abweichung auf gleicher Höhe bzw. am selben Ort (K). */
export const PLAUS_BASE_K = 4;
/** Zusätzlich erlaubt je 100 m Höhenunterschied (K); deckt Abnahme mit der Höhe und Inversion. */
export const PLAUS_PER_100M_K = 1;
/** Mit Höhendaten: zusätzlich erlaubt je km jenseits von `PLAUS_RADIUS_KM` (K). */
export const PLAUS_FAR_PER_KM_K = 0.03;
/** Ohne Höhendaten: zusätzlich erlaubt je km Entfernung (K), höchstens `PLAUS_NO_HEIGHT_MAX_K`. */
export const PLAUS_PER_KM_K = 0.15;
export const PLAUS_NO_HEIGHT_MAX_K = 10;

function distKm(a: TempStation, b: TempStation): number {
  const r = Math.PI / 180;
  const dLat = (b.lat - a.lat) * r;
  const dLon = (b.lon - a.lon) * r * Math.cos(((a.lat + b.lat) / 2) * r);
  return Math.sqrt(dLat * dLat + dLon * dLon) * 6371;
}

/** Erlaubte Abweichung zwischen zwei Stationen (K). */
export function plausAllowed(a: TempStation, b: TempStation, km: number): number {
  if (a.h !== null && b.h !== null)
    return PLAUS_BASE_K + (PLAUS_PER_100M_K * Math.abs(a.h - b.h)) / 100 + PLAUS_FAR_PER_KM_K * Math.max(0, km - PLAUS_RADIUS_KM);
  return Math.min(PLAUS_NO_HEIGHT_MAX_K, PLAUS_BASE_K + PLAUS_PER_KM_K * km);
}

/**
 * Unplausible Temperaturen (oft Sensoren in der Wohnung): Eine Station gilt als Ausreißer, wenn sie
 * von mehr als der Hälfte ihrer Nachbarn stärker abweicht als erlaubt. Nachbarn sind alle im Umkreis
 * von `PLAUS_RADIUS_KM`, bei dünner Besetzung die nächsten bis `PLAUS_FAR_KM`. Erlaubt ist
 * `PLAUS_BASE_K` plus 1 K je 100 m Höhenunterschied (SRTM); fehlt eine Höhe, wächst die Toleranz
 * stattdessen mit der Entfernung. Der auffälligste Ausreißer fällt zuerst weg und zählt danach nicht
 * mehr als Nachbar, damit sich mehrere falsche Werte nicht gegenseitig stützen. Werte außerhalb von
 * `PLAUS_ABS_MIN` bis `PLAUS_ABS_MAX` fallen immer weg, auch ohne Nachbarn. Liefert die Schlüssel.
 */
export function tempOutliers(stations: TempStation[]): Set<string> {
  const out = new Set<string>();
  // Grobe Vorauswahl über die Breite (1° ≈ 111 km), damit nicht jede mit jeder verglichen wird.
  const st = stations
    .filter((s) => {
      const bad = tempImpossible(s.t);
      if (bad) out.add(s.key);
      return !bad;
    })
    .sort((a, b) => a.lat - b.lat);
  const dLat = PLAUS_FAR_KM / 111;
  /** Je Station die Nachbarn nach Entfernung: Nummer, km und Überschreitung der erlaubten Abweichung (K). */
  const near: { j: number; km: number; over: number }[][] = st.map(() => []);
  for (let i = 0; i < st.length; i++) {
    for (let j = i + 1; j < st.length && st[j]!.lat - st[i]!.lat <= dLat; j++) {
      const km = distKm(st[i]!, st[j]!);
      if (km > PLAUS_FAR_KM) continue;
      const over = Math.abs(st[i]!.t - st[j]!.t) - plausAllowed(st[i]!, st[j]!, km);
      near[i]!.push({ j, km, over });
      near[j]!.push({ j: i, km, over });
    }
  }
  for (const n of near) n.sort((a, b) => a.km - b.km);
  const gone = new Set<number>();
  /** Mittlere Überschreitung (Median) über die Nachbarn; über 0 = Ausreißer. */
  const score = (i: number): number => {
    const v: number[] = [];
    for (const n of near[i]!) {
      if (n.km > PLAUS_RADIUS_KM && v.length >= PLAUS_NEAREST) break;
      if (!gone.has(n.j)) v.push(n.over);
    }
    if (v.length < PLAUS_MIN_NEIGHBOURS) return -Infinity;
    v.sort((a, b) => a - b);
    const m = v.length >> 1;
    return v.length % 2 ? v[m]! : (v[m - 1]! + v[m]!) / 2;
  };
  const scores = st.map((_, i) => score(i));
  for (;;) {
    let worst = -1;
    scores.forEach((s, i) => {
      if (s > 0 && (worst < 0 || s > scores[worst]!)) worst = i;
    });
    if (worst < 0) return out;
    out.add(st[worst]!.key);
    gone.add(worst);
    scores[worst] = -Infinity;
    for (const n of near[worst]!) if (!gone.has(n.j)) scores[n.j] = score(n.j);
  }
}
