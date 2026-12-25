// Pfad-Schreibweise (wie `hamterm_app::route`): Einträge durch Komma/Leerzeichen, `V <Ruf>` = Digipeater
// für den nächsten Eintrag, sonst Knoten. Hier nur, was die Oberfläche vor dem Verbinden braucht.

/** Enthält der Pfad Digipeater (`V <Ruf>`)? Auf einem Modemport sind nur Knoten möglich. */
export function hasDigis(path: string): boolean {
  return path.split(/[\s,]+/).some((w) => w.toUpperCase() === "V");
}

/** Station des ersten Schritts (AX.25-Gegenstelle): der erste Knoten, ohne Knoten das Ziel. */
export function firstHop(path: string, target: string): string {
  const w = path.split(/[\s,]+/).filter(Boolean);
  for (let i = 0; i < w.length; i++) {
    if (w[i].toUpperCase() === "V") i++;
    else return w[i].toUpperCase();
  }
  return target.trim().toUpperCase();
}
