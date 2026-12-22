// Ein Emoji, das allein in seiner Zeile steht, zeigt das Terminal etwas größer.
import type { Teil } from "./linkify";

export type TeilOderEmoji = Teil | { kind: "emoji"; value: string };

// Ein Emoji samt Hautton, Flagge, Tastenfeld und Verbund (Familie …). Zeichen, die ohne U+FE0F als
// Schrift erscheinen (©, ™, ↔), zählen nur mit. Ohne `v`-Schalter und Lookbehind (ältere WebKitGTK).
const ATOM = "(?:\\p{Emoji_Presentation}\\p{Emoji_Modifier}?\\uFE0F?|\\p{Extended_Pictographic}(?:\\uFE0F|\\p{Emoji_Modifier}))";
// Glied nach dem Verbinder U+200D: jedes Zeichen passt auf genau eine Art und die Zahl ist begrenzt.
// Der Text kommt von der Gegenstelle; eine mehrdeutige Wiederholung ließe die Oberfläche einfrieren.
const GLIED = "\\p{Extended_Pictographic}(?:\\p{Emoji_Modifier}\\uFE0F?|\\uFE0F)?";
const EMOJI = `(?:\\p{Regional_Indicator}{2}|[0-9#*]\\uFE0F\\u20E3|${ATOM}[\\u{E0020}-\\u{E007F}]*(?:\\u200D${GLIED}){0,8})`;
const ZEILE = new RegExp(`(^|[\\r\\n])([ \\t]*)(${EMOJI})(?=[ \\t]*(?:[\\r\\n]|$))`, "gu");

/** Trennt aus den Textteilen von `text` die Emojis heraus, die allein in ihrer Zeile stehen. */
export function markEmoji(text: string, teile: Teil[]): TeilOderEmoji[] {
  const stellen = [...text.matchAll(ZEILE)].map((m) => {
    const start = m.index + m[1].length + m[2].length;
    return { start, ende: start + m[3].length };
  });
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
        out.push({ kind: "emoji", value: text.slice(s.start, s.ende) });
        ab = s.ende;
      }
      if (ab < ende) out.push({ kind: "text", value: text.slice(ab, ende) });
    } else out.push(p);
    pos = ende;
  }
  return out;
}
