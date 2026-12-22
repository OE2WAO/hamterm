// Ports in der Titelleiste: wie viele passen nebeneinander, der Rest kommt unter „+N“.

/**
 * Anzahl der Ports (von links, in der eingestellten Reihenfolge), die in `avail` Pixel passen.
 * Passen nicht alle, ist neben ihnen noch Platz für den Knopf „+N“ (`plus` Pixel) nötig.
 * Ohne gemessene Breite (`avail` 0, z. B. ohne Layout) passen alle.
 */
export function portsFit(widths: number[], avail: number, plus: number, gap: number): number {
  if (avail <= 0) return widths.length;
  let sum = 0;
  for (let k = 0; k < widths.length; k++) {
    const next = sum + (k ? gap : 0) + widths[k]!;
    const rest = k + 1 < widths.length ? gap + plus : 0;
    if (next + rest > avail) return k;
    sum = next;
  }
  return widths.length;
}
