// Zerlegt empfangenen Text in Text, Links (nur http/https) und Rufzeichen.
// Das Ergebnis wird von der Oberfläche als Textknoten gerendert, nie als HTML.

export type Teil = { kind: "text" | "url" | "call"; value: string };

// Rufzeichen: Präfix (1-2 Buchstaben oder Ziffer+Buchstabe), Ziffer, 1-3 Buchstaben,
// optional SSID. Locator (JN78DH) und Versionen (V1.08) passen bewusst nicht.
const MUSTER =
  /(https?:\/\/[^\s<>"'`]+)|((?:[A-Z]{1,2}|[0-9][A-Z])[0-9][A-Z]{1,3}(?:-[0-9]{1,2})?)(?![A-Za-z0-9])/g;

const ENDZEICHEN = /[.,;:!?)\]}>]+$/;

export function linkify(text: string): Teil[] {
  const teile: Teil[] = [];
  let pos = 0;
  const text_bis = (ende: number) => {
    if (ende > pos) teile.push({ kind: "text", value: text.slice(pos, ende) });
  };
  for (const m of text.matchAll(MUSTER)) {
    const start = m.index ?? 0;
    if (m[1] !== undefined) {
      const roh = m[1];
      const url = roh.replace(ENDZEICHEN, "");
      // Nach dem Schema muss noch etwas folgen.
      if (!/^https?:\/\/[^/\s]/.test(url)) continue;
      text_bis(start);
      teile.push({ kind: "url", value: url });
      pos = start + url.length;
    } else {
      // Kein Rufzeichen mitten in einem Wort, Pfad oder einer Adresse (ohne Lookbehind,
      // das ältere WebKitGTK-Versionen nicht kennen).
      if (start > 0 && /[A-Za-z0-9\-/.:@]/.test(text[start - 1])) continue;
      text_bis(start);
      teile.push({ kind: "call", value: m[2] });
      pos = start + m[2].length;
    }
  }
  text_bis(text.length);
  return teile;
}
