import { describe, expect, it } from "vitest";
import type { AprsTrackPoint } from "./api";
import { filterTrack } from "./trackFilter";

const tr = (...p: [number, number, boolean?][]): AprsTrackPoint[] =>
  p.map(([lat, lon, dup], i) => ({ pos: { lat, lon }, ms: i * 60_000, ...(dup ? { dup } : {}) }));
const lats = (t: AprsTrackPoint[]) => t.map((p) => p.pos.lat);

describe("Spurfilter (wie Trackfilter in aprsmap)", () => {
  it("gewöhnliche Fahrt bleibt unverändert", () => {
    const t = tr([47.8, 13], [47.81, 13.02], [47.82, 13.03], [47.82, 13.06]);
    expect(filterTrack(t, 60)).toEqual({ points: t, hidden: "" });
    expect(filterTrack([], null)).toEqual({ points: [], hidden: "" });
  });

  it("verzögert wiederholte Baken werden ausgelassen", () => {
    const f = filterTrack(tr([47.8, 13], [47.81, 13.02], [47.82, 13.03], [47.8, 13, true], [47.83, 13.05]), 60);
    expect(f.hidden).toBe("3");
  });

  it("einzelner Zacken wird ausgelassen, die Punkte davor und danach bleiben", () => {
    const f = filterTrack(tr([47.8, 13], [47.81, 13.01], [48.0, 13.0], [47.82, 13.02], [47.83, 13.03]), 60);
    expect(lats(f.points)).toEqual([47.8, 47.81, 47.82, 47.83]);
    expect(f.hidden).toBe("2");
  });

  it("nach einer zu langen Lücke bleibt nur der neuere Teil", () => {
    const f = filterTrack(tr([47, 13], [47.01, 13.02], [48, 14], [48.01, 14.02], [48.01, 14.05]), 0);
    expect(lats(f.points)).toEqual([48, 48.01, 48.01]);
    expect(f.hidden).toBe("0,1");
  });

  it("schnelle Stationen dürfen größere Abstände haben", () => {
    // Rund 33 km je Bake: bei 900 km/h erlaubt (47 km), im Stand nicht (20 km).
    const t = tr([47, 13], [47.3, 13], [47.6, 13]);
    expect(filterTrack(t, 900).points).toHaveLength(3);
    expect(filterTrack(t, 0).points).toHaveLength(1);
  });
});
