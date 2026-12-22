// Nachrichtenlisten einer Box im Terminal (OpenBCM `D`/`L`, BPQMail und FBB `L…`): erkennt die Zeilen
// und den Lesebefehl. Formate wie in `crates/hamterm-app/src/mail/radio` (openbcm.rs, mbl/bpq.rs, mbl/fbb.rs).

export type BoxKind = "openbcm" | "mbl";

/** Aufgelistete Nachricht; `start`/`ende`: Stelle der Nummer im Text. */
export interface ListRow {
  start: number;
  ende: number;
  kind: BoxKind;
  /** Lesebefehl, zugleich Kennung der Auswahl. */
  cmd: string;
  /** Binärmail: die Box startet beim Lesen eine Dateiübertragung. */
  binary: boolean;
}

/** `dir`: Verzeichnis der laufenden OpenBCM-Liste (die Nummern gelten nur dort), sonst `null`. */
export interface ListScan {
  rows: ListRow[];
  dir: string | null;
}

const KOPF = /^\s*(?:Inhaltsverzeichnis fuer|Directory of)\s+([^\s:]+)/;
/** OpenBCM: Nummer samt Marke, Absender, optional `> Ziel`, `tt.mm.jj`, optional Uhrzeit, Zeilen, Rest. */
const OPENBCM = /^(\s*)(\d+)[^\s\d]?\s+\S+\s+(?:>\s+\S+\s+)?\d{1,2}\.\d{1,2}\.\d{2}\s+(?:\d{1,2}:\d{2}z?\s+)?\d+(?:\s+(.*))?$/;
/** BPQMail: Nummer, `tt-Mon`, Typ und Status, Größe, An [@Box], Von, Titel. */
const BPQ = /^(\s*)(\d+)\s+\d{1,2}-[A-Za-z]{3}\s+[A-Za-z]\S\s+\d+\s+\S+\s+(?:@\s*\S+\s+)?\S+(?:\s+(.*))?$/;
/** FBB: Nummer, TSLD, Größe, An [@Box], Von, `mmtt/hhmm`, Titel. */
const FBB = /^(\s*)(\d+)\s+[A-Za-z]\S[L ][D ] \s*\d+\s+\S+\s+(?:@\S*\s+)?\S+\s+\d{4}\/\d{4}(?:\s+(.*))?$/;
/** Prompt der OpenBCM: `1(VEREINE/OEVSV)-->`. */
const OPENBCM_PROMPT = /\([^()]+\)-->$/;
/** Rückfrage beim Seitenumbruch: kein Prompt. */
const PAUSE = /-->$|Continue\.*>$/i;

const istBin = (rest: string | undefined): boolean => /(?:^|\s)\(BIN\)/i.test(rest ?? "");

/** Listenzeilen in `text`; `dir` ist der Stand aus dem Text davor. Unfertige letzte Zeilen zählen nicht. */
export function scanList(text: string, dir: string | null): ListScan {
  const rows: ListRow[] = [];
  let pos = 0;
  while (pos < text.length) {
    const nl = text.indexOf("\n", pos);
    const fertig = nl >= 0;
    const zeile = text.slice(pos, fertig ? nl : text.length);
    const kopf = KOPF.exec(zeile);
    if (kopf) dir = kopf[1];
    else if (OPENBCM_PROMPT.test(zeile.trimEnd())) dir = null;
    else if (fertig) {
      const bcm = dir === null ? null : OPENBCM.exec(zeile);
      const m = bcm ?? BPQ.exec(zeile) ?? FBB.exec(zeile);
      if (m) {
        const start = pos + m[1].length;
        rows.push({
          start,
          ende: start + m[2].length,
          kind: bcm ? "openbcm" : "mbl",
          cmd: bcm ? `R ${dir} ${m[2]}` : `R ${m[2]}`,
          binary: istBin(m[3]),
        });
      }
    }
    pos = fertig ? nl + 1 : text.length;
  }
  return { rows, dir };
}

/** Letzte nicht leere Zeile, ohne Leerzeichen am Rand. */
export function lastLine(text: string): string {
  return text.trimEnd().split("\n").pop()?.trim() ?? "";
}

/** Prompt ohne Kanalzähler: FBB stellt `(3) ` voran, und die Zahl kann sich ändern. */
const schluessel = (zeile: string): string => zeile.replace(/^\(\d+\)\s*/, "");

/**
 * Prompt, auf den beim Lesen gewartet wird, aus der letzten Zeile der Box; `null`: die Box wartet
 * gerade nicht auf einen Befehl. Bei OpenBCM gilt die Form (das Verzeichnis kann wechseln).
 */
export function promptOf(kind: BoxKind, zeile: string): string | null {
  if (kind === "openbcm") return OPENBCM_PROMPT.test(zeile) ? "" : null;
  if (!zeile.endsWith(">") || PAUSE.test(zeile) || zeile.length < 2) return null;
  return schluessel(zeile);
}

/** Endet `zeile` mit dem erwarteten Prompt (`prompt` aus `promptOf`)? */
export function isPrompt(kind: BoxKind, prompt: string, zeile: string): boolean {
  return kind === "openbcm" ? OPENBCM_PROMPT.test(zeile) : schluessel(zeile) === prompt;
}
