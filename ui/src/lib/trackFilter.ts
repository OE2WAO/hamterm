// Spurfilter wie „Trackfilter“ in aprsmap (Taste f, `joinchunk` in aprsdecode.mod, dxlAPRS,
// Christian Rabler OE5DXL, GPL-2.0-or-later). Blendet auf der Karte aus, ohne Daten zu ändern:
// DUPE  = verzögert wiederholte Bake (kommt als `dup` aus dem Kern),
// SPIKE = einzelner Zacken (Hin- und Rückweg unter 30°),
// SEG   = älterer Teil der Spur vor einer zu langen Lücke.
// FAST  = Sprung, der zu schnell ist (Boden 300 km/h, Luft 1000 km/h), oder Ausreißer weg und
//         gleich zurück (z. B. zwei Geräte unter demselben Rufzeichen, deren Positionen sich
//         abwechseln). Über 1000 km/h kommt schon im Kern nicht in die Spur.

import { bearingDeg, distanceKm } from "./aprs";
import type { AprsSymbol, AprsTrackPoint } from "./api";

/** Kleinster und größter Abstand zweier Wegpunkte (km), ab dem eine Lücke als zu lang gilt. */
export const HOP_MIN_KM = 20;
export const HOP_MAX_KM = 100;
/** Je geschlossenem Wegstück wächst der erlaubte Abstand um diesen Anteil. */
const HOP_PART = 0.5;
/** Mindestwinkel zwischen drei Wegpunkten, darunter ein Zacken. */
const SPIKE_ANGLE = 30;

/** Sprünge bis zu diesem Abstand (km) gelten immer als möglich (Ungenauigkeit des GPS). */
const FAST_SLACK_KM = 1;
/** Kürzester Zeitabstand (s) für die Geschwindigkeit, gegen Teilen durch fast null. */
const FAST_MIN_S = 10;

/** Symbole von Luftfahrzeugen und Satelliten (Haupttabelle `/`): nur die Grenze des Kerns. */
const AIR_CODES = new Set(["'", "^", "X", "O", "g", "S"]);
/** Am Boden glaubhafte Höchstgeschwindigkeit (km/h), gleich welches Symbol: viele fahren mit Fußgänger-Symbol. */
const GROUND_KMH = 300;
/** Weg und sofort zurück (Hin und her): ab dieser Geschwindigkeit ein Ausreißer. */
const PINGPONG_KMH = 100;
/** Weg und zurück: Abstand zum Ausreißer mindestens, Abstand der Nachbarn höchstens (km). */
const PINGPONG_FAR_KM = 3;

/**
 * Höchste glaubhafte Geschwindigkeit (km/h) einer Station: Luftfahrzeuge und Satelliten 1000,
 * alle anderen 300. Meldet die Station selbst mehr, gilt das Anderthalbfache davon (höchstens 1000).
 */
export function maxSpeedKmh(symbol: AprsSymbol | null | undefined, speedKmh?: number | null): number {
  const air = !!symbol && (symbol.table === "/" ? AIR_CODES.has(symbol.code) : symbol.code === "^" || symbol.code === "S");
  return Math.min(1000, Math.max(air ? 1000 : GROUND_KMH, (speedKmh ?? 0) * 1.5));
}

export interface FilteredTrack {
  points: AprsTrackPoint[];
  /** Ausgeblendete Stellen als Text (Kennung zum Neuzeichnen). */
  hidden: string;
}

/**
 * Punkte, die vom letzten guten Punkt aus zu schnell erreicht wären, und Ausreißer, die weg und
 * gleich wieder zurück führen. Zwei zueinander passende Punkte am neuen Ort, oder ein nächster
 * Punkt, der zum neuen Ort passt und nicht zum alten, bestätigen einen echten Ortswechsel.
 */
function fastPoints(track: AprsTrackPoint[], vmax: number): Set<number> {
  const fast = new Set<number>();
  const kmh = (a: AprsTrackPoint, b: AprsTrackPoint, km: number): number =>
    km / (Math.max(Math.abs(b.ms - a.ms) / 1000, FAST_MIN_S) / 3600);
  const ok = (a: AprsTrackPoint, b: AprsTrackPoint): boolean => {
    const km = distanceKm(a.pos, b.pos);
    return km <= FAST_SLACK_KM || kmh(a, b, km) <= vmax;
  };
  let good = -1;
  /** Seit dem letzten guten Punkt ausgeblendete Punkte; bestätigt sich der neue Ort, kommen sie zurück. */
  let pend: number[] = [];
  for (let i = 0; i < track.length; i++) {
    const p = track[i]!;
    if (p.dup) continue;
    if (good < 0) {
      good = i;
      continue;
    }
    const g = track[good]!;
    let j = i + 1;
    while (j < track.length && track[j]!.dup) j++;
    const q = j < track.length ? track[j]! : null;
    const weg = distanceKm(g.pos, p.pos);
    const zurueck =
      q !== null &&
      weg > PINGPONG_FAR_KM &&
      distanceKm(q.pos, p.pos) > PINGPONG_FAR_KM &&
      distanceKm(g.pos, q.pos) <= FAST_SLACK_KM &&
      kmh(g, p, weg) > PINGPONG_KMH;
    if (!zurueck && ok(g, p)) {
      good = i;
      pend = [];
      continue;
    }
    const zuletzt = pend.at(-1);
    if (!zurueck && zuletzt !== undefined && ok(track[zuletzt]!, p)) {
      // Der neue Ort bestätigt sich: die Punkte seit dem Sprung sind echt, nur der Weg dorthin war schnell.
      for (const k of pend) if (ok(track[k]!, p) || ok(track[zuletzt]!, track[k]!)) fast.delete(k);
      good = i;
      pend = [];
      continue;
    }
    if (!zurueck && q !== null && ok(p, q) && !ok(g, q)) {
      good = i;
      pend = [];
      continue;
    }
    fast.add(i);
    pend.push(i);
  }
  return fast;
}

export function filterTrack(
  track: AprsTrackPoint[],
  speedKmh: number | null | undefined,
  symbol?: AprsSymbol | null,
): FilteredTrack {
  const n = track.length;
  const fast = fastPoints(track, maxSpeedKmh(symbol, speedKmh));
  const spike = new Set<number>();
  let hop = (speedKmh ?? 0) * 0.03 + HOP_MIN_KM;
  let last = -1;
  let prev = -1;
  /** Punkt vor dem ersten von zwei Zacken in Folge; −1 = der vorige Punkt war keiner. */
  let before = -1;
  let far = -1;
  for (let i = 0; i < n; i++) {
    if (track[i]!.dup || fast.has(i)) continue;
    const p = track[i]!.pos;
    if (last >= 0) {
      const l = track[last]!.pos;
      const km = distanceKm(l, p);
      if (prev >= 0 && km > 0) {
        const pp = track[prev]!.pos;
        if (distanceKm(l, pp) > 0) {
          let ang = Math.abs(bearingDeg(l, p) - bearingDeg(l, pp));
          if (ang > 180) ang = 360 - ang;
          if (ang >= SPIKE_ANGLE) before = -1;
          else if (before < 0) {
            spike.add(last);
            before = prev;
          } else {
            // Zwei Zacken in Folge: nur einer der beiden Punkte ist falsch.
            if (km > distanceKm(pp, p)) {
              spike.add(last);
              spike.delete(prev);
            }
            before = -1;
          }
        }
      }
      if (km > hop) far = i;
      else hop = Math.min(HOP_MAX_KM, hop + km * HOP_PART);
    }
    prev = last;
    last = i;
  }
  // Letzte zu lange Lücke (ohne Zacken): alles davor ausblenden.
  let start = 0;
  if (far >= 0) {
    let l = -1;
    for (let i = 0; i <= far; i++) {
      if (track[i]!.dup || fast.has(i) || spike.has(i)) continue;
      if (l >= 0 && distanceKm(track[l]!.pos, track[i]!.pos) > hop) start = i;
      l = i;
    }
  }
  const points: AprsTrackPoint[] = [];
  const hidden: number[] = [];
  track.forEach((p, i) => {
    if (i < start || p.dup || fast.has(i) || spike.has(i)) hidden.push(i);
    else points.push(p);
  });
  return { points, hidden: hidden.join(",") };
}
