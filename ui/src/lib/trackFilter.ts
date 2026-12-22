// Spurfilter wie „Trackfilter“ in aprsmap (Taste f, `joinchunk` in aprsdecode.mod, dxlAPRS,
// Christian Rabler OE5DXL, GPL-2.0-or-later). Blendet auf der Karte aus, ohne Daten zu ändern:
// DUPE  = verzögert wiederholte Bake (kommt als `dup` aus dem Kern),
// SPIKE = einzelner Zacken (Hin- und Rückweg unter 30°),
// SEG   = älterer Teil der Spur vor einer zu langen Lücke.
// SPEED (über 1000 km/h) kommt schon im Kern nicht in die Spur.

import { bearingDeg, distanceKm } from "./aprs";
import type { AprsTrackPoint } from "./api";

/** Kleinster und größter Abstand zweier Wegpunkte (km), ab dem eine Lücke als zu lang gilt. */
export const HOP_MIN_KM = 20;
export const HOP_MAX_KM = 100;
/** Je geschlossenem Wegstück wächst der erlaubte Abstand um diesen Anteil. */
const HOP_PART = 0.5;
/** Mindestwinkel zwischen drei Wegpunkten, darunter ein Zacken. */
const SPIKE_ANGLE = 30;

export interface FilteredTrack {
  points: AprsTrackPoint[];
  /** Ausgeblendete Stellen als Text (Kennung zum Neuzeichnen). */
  hidden: string;
}

export function filterTrack(track: AprsTrackPoint[], speedKmh: number | null | undefined): FilteredTrack {
  const n = track.length;
  const spike = new Set<number>();
  let hop = (speedKmh ?? 0) * 0.03 + HOP_MIN_KM;
  let last = -1;
  let prev = -1;
  /** Punkt vor dem ersten von zwei Zacken in Folge; −1 = der vorige Punkt war keiner. */
  let before = -1;
  let far = -1;
  for (let i = 0; i < n; i++) {
    if (track[i]!.dup) continue;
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
      if (track[i]!.dup || spike.has(i)) continue;
      if (l >= 0 && distanceKm(track[l]!.pos, track[i]!.pos) > hop) start = i;
      l = i;
    }
  }
  const points: AprsTrackPoint[] = [];
  const hidden: number[] = [];
  track.forEach((p, i) => {
    if (i < start || p.dup || spike.has(i)) hidden.push(i);
    else points.push(p);
  });
  return { points, hidden: hidden.join(",") };
}
