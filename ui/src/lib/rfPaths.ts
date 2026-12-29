// Funkwege einer Station auf der Karte (wie „Show Rf“ in aprsmap, `rftracks` in aprsmap.mod,
// dxlAPRS, Christian Rabler OE5DXL, GPL-2.0-or-later): Linien von jeder gemeldeten Position zu
// der Station, die sie gehört hat, und gestrichelt weiter vom Digi zum nächsten Empfänger.

import { distanceKm, type Position } from "./aprs";

/** Ein Funkweg aus `aprs_heard_paths`; `gate` = `null` heißt eigene Station. */
export interface HeardPath {
  pos: Position;
  digis: string[];
  gate: string | null;
  /** Ballon: Gateway desselben Rufzeichens, falls der Empfänger seinen Standort nicht sendet. */
  near?: string;
  count: number;
  last_ms: number;
}

/** Eine Linie; `relay` = nicht die Station selbst wurde gehört, sondern ein Digi (gestrichelt). */
export interface RfSegment {
  from: Position;
  to: Position;
  relay: boolean;
  count: number;
}

/** Wer hat die Station gehört: Anzahl Baken, größte Entfernung (`null` ohne bekannte Position). */
export interface RfHearer {
  name: string | null;
  count: number;
  km: number | null;
}

export interface RfView {
  segments: RfSegment[];
  hearers: RfHearer[];
  /** Alle beteiligten Stationen (bleiben auf der Karte trotz Filter sichtbar). */
  names: string[];
}

const posKey = (p: Position) => `${p.lat},${p.lon}`;

/**
 * Linien und Empfängerliste. `locate` liefert die Position eines Empfängers (`null` = eigene
 * Station), `shown` die Positionen auf der Karte (Spur und aktueller Standort): als Ausreißer
 * verworfene Positionen bekommen so auch keine Linie.
 */
export function rfView(paths: HeardPath[], locate: (name: string | null) => Position | null, shown: Position[]): RfView {
  const ok = new Set(shown.map(posKey));
  const segs = new Map<string, RfSegment>();
  const hearers = new Map<string | null, RfHearer>();
  const names = new Set<string>();
  for (const p of paths) {
    if (!ok.has(posKey(p.pos))) continue;
    const chain: (string | null)[] = [...p.digis, p.gate];
    let from = p.pos;
    let relay = false;
    chain.forEach((name, i) => {
      let to = locate(name);
      if (name !== null) names.add(name);
      if (!to && p.near) {
        to = locate(p.near);
        names.add(p.near);
      }
      if (i === 0) {
        const h = hearers.get(name) ?? { name, count: 0, km: null };
        h.count += p.count;
        if (to) h.km = Math.max(h.km ?? 0, distanceKm(p.pos, to));
        hearers.set(name, h);
      }
      if (to) {
        if (posKey(from) !== posKey(to)) {
          const id = `${posKey(from)}|${posKey(to)}|${relay}`;
          const s = segs.get(id);
          if (s) s.count += p.count;
          else segs.set(id, { from, to, relay, count: p.count });
        }
        from = to;
      }
      // Ab hier (oder nach einem Empfänger ohne Position) ist es kein direkter Empfang mehr.
      relay = true;
    });
  }
  return {
    segments: [...segs.values()],
    hearers: [...hearers.values()].sort((a, b) => b.count - a.count),
    names: [...names],
  };
}

/** Linienbreite: je mehr Baken, desto kräftiger, aber fein (1–3 px). */
export function rfWeight(count: number): number {
  return Math.min(3, 1 + Math.log2(Math.max(1, count)) * 0.4);
}
