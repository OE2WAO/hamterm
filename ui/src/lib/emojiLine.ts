// Emojis zeigt das Terminal größer als die Schrift, allein in ihrer Zeile noch einmal größer.
import type { Teil } from "./linkify";

export type TeilOderEmoji = Teil | { kind: "emoji"; value: string; allein: boolean };

// Ein Emoji samt Hautton, Flagge, Tastenfeld und Verbund (Familie …). Zeichen, die ohne U+FE0F als
// Schrift erscheinen (©, ™, ↔), zählen nur mit. Ohne `v`-Schalter und Lookbehind (ältere WebKitGTK).
const ATOM = "(?:\\p{Emoji_Presentation}\\p{Emoji_Modifier}?\\uFE0F?|\\p{Extended_Pictographic}(?:\\uFE0F|\\p{Emoji_Modifier}))";
// Glied nach dem Verbinder U+200D: jedes Zeichen passt auf genau eine Art und die Zahl ist begrenzt.
// Der Text kommt von der Gegenstelle; eine mehrdeutige Wiederholung ließe die Oberfläche einfrieren.
const GLIED = "\\p{Extended_Pictographic}(?:\\p{Emoji_Modifier}\\uFE0F?|\\uFE0F)?";
const EMOJI = `(?:\\p{Regional_Indicator}{2}|[0-9#*]\\uFE0F\\u20E3|${ATOM}[\\u{E0020}-\\u{E007F}]*(?:\\u200D${GLIED}){0,8})`;
const JEDES = new RegExp(EMOJI, "gu");

/** Von `ab` in Richtung `schritt` bis zum Zeilenrand nur Leerraum? */
function nurLeerraum(text: string, ab: number, schritt: 1 | -1): boolean {
  let i = ab;
  while (text[i] === " " || text[i] === "\t") i += schritt;
  return i < 0 || i >= text.length || text[i] === "\r" || text[i] === "\n";
}

/** Trennt aus den Textteilen von `text` die Emojis heraus; `allein`: einziges Zeichen in seiner Zeile. */
export function markEmoji(text: string, teile: Teil[]): TeilOderEmoji[] {
  // Direkt aufeinanderfolgende bilden eine Stelle (lange Ketten: ein Element statt tausend).
  const stellen: { start: number; ende: number; zahl: number }[] = [];
  for (const m of text.matchAll(JEDES)) {
    const letzte = stellen[stellen.length - 1];
    const ende = m.index + m[0].length;
    if (letzte?.ende === m.index) {
      letzte.ende = ende;
      letzte.zahl++;
    } else stellen.push({ start: m.index, ende, zahl: 1 });
  }
  if (stellen.length === 0) return teile;
  const out: TeilOderEmoji[] = [];
  let pos = 0;
  for (const p of teile) {
    const ende = pos + p.value.length;
    if (p.kind === "text") {
      let ab = pos;
      for (const s of stellen) {
        if (s.start < pos || s.ende > ende) continue;
        if (s.start > ab) out.push({ kind: "text", value: text.slice(ab, s.start) });
        const allein = s.zahl === 1 && nurLeerraum(text, s.start - 1, -1) && nurLeerraum(text, s.ende, 1);
        out.push({ kind: "emoji", value: text.slice(s.start, s.ende), allein });
        ab = s.ende;
      }
      if (ab < ende) out.push({ kind: "text", value: text.slice(ab, ende) });
    } else out.push(p);
    pos = ende;
  }
  return out;
}
