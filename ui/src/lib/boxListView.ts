// Nummern aufgelisteter Nachrichten im Verlauf des Terminals (Anzeige zu `boxList.ts`).
import { scanList, type ListRow, type ListScan } from "./boxList";
import type { TeilOderEmoji } from "./emojiLine";
import type { Entry } from "./stores";

export type AnzeigeTeil = TeilOderEmoji | { kind: "msg"; value: string; row: ListRow };

/** Ergebnis je Eintrag: Einträge ändern sich nie, nur der letzte wird beim Empfang ersetzt. */
const cache = new WeakMap<Entry, { dir: string | null; scan: ListScan }>();

/** Listenzeilen je Eintrag des Verlaufs; das Verzeichnis einer Liste gilt über Blockgrenzen hinweg. */
export function listRows(entries: Entry[]): ListRow[][] {
  let dir: string | null = null;
  return entries.map((e) => {
    if (e.k !== "out") return [];
    let c = cache.get(e);
    if (!c || c.dir !== dir) cache.set(e, (c = { dir, scan: scanList(e.text, dir) }));
    dir = c.scan.dir;
    return c.scan.rows;
  });
}

/** Trennt die Nummern der Listenzeilen aus den Textteilen von `text` heraus. */
export function markRows(text: string, teile: TeilOderEmoji[], rows: ListRow[]): AnzeigeTeil[] {
  if (rows.length === 0) return teile;
  const out: AnzeigeTeil[] = [];
  let pos = 0;
  let r = 0;
  for (const p of teile) {
    const ende = pos + p.value.length;
    let ab = pos;
    while (r < rows.length && rows[r].start < pos) r++;
    for (; p.kind === "text" && r < rows.length && rows[r].ende <= ende; r++) {
      const row = rows[r];
      if (row.start > ab) out.push({ kind: "text", value: text.slice(ab, row.start) });
      out.push({ kind: "msg", value: text.slice(row.start, row.ende), row });
      ab = row.ende;
    }
    if (ab === pos) out.push(p);
    else if (ab < ende) out.push({ kind: "text", value: text.slice(ab, ende) });
    pos = ende;
  }
  return out;
}
