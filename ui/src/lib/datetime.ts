// Datum und Uhrzeit in der App, deterministisch und unabhängig vom System-Locale.
export type DateFormat = "auto" | "de" | "iso" | "us" | "eu";
export type DateStyle = "de" | "iso" | "us" | "eu";

/** Löst "auto" auf: Englisch -> us, Spanisch und Französisch -> eu (23/12/2026), sonst de (23.12.2026). */
export function dateStyle(fmt: DateFormat | undefined, lang: string): DateStyle {
  if (fmt === "de" || fmt === "iso" || fmt === "us" || fmt === "eu") return fmt;
  if (lang === "en") return "us";
  return lang === "es" || lang === "fr" ? "eu" : "de";
}

const p2 = (n: number) => String(n).padStart(2, "0");

/** Datum in Ortszeit: 22.11.2026, 2026-11-22, 11/22/2026 oder 22/11/2026. */
export function fmtDate(ms: number, style: DateStyle): string {
  const d = new Date(ms);
  const [y, m, t] = [d.getFullYear(), p2(d.getMonth() + 1), p2(d.getDate())];
  if (style === "de") return `${t}.${m}.${y}`;
  if (style === "iso") return `${y}-${m}-${t}`;
  if (style === "eu") return `${t}/${m}/${y}`;
  return `${m}/${t}/${y}`;
}

function zeit(ms: number, style: DateStyle, mitSekunden: boolean): string {
  const d = new Date(ms);
  const rest = `:${p2(d.getMinutes())}${mitSekunden ? `:${p2(d.getSeconds())}` : ""}`;
  if (style !== "us") return `${p2(d.getHours())}${rest}`;
  const h = d.getHours() % 12 || 12;
  return `${h}${rest} ${d.getHours() < 12 ? "AM" : "PM"}`;
}

/** Datum und Uhrzeit ohne Sekunden, z. B. 22.11.2026 18:58. */
export function fmtDateTime(ms: number, style: DateStyle): string {
  return `${fmtDate(ms, style)} ${zeit(ms, style, false)}`;
}

/** Uhrzeit mit Sekunden: 18:58:07 oder 6:58:07 PM. */
export function fmtTimeSec(ms: number, style: DateStyle): string {
  return zeit(ms, style, true);
}

/** Uhrzeit ohne Sekunden: 18:58 oder 6:58 PM. */
export function fmtTime(ms: number, style: DateStyle): string {
  return zeit(ms, style, false);
}
