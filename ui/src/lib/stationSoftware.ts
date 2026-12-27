// Software der Gegenstelle aus ihrer Begrüßung, z. B. „OpenBCM V1.13“ oder
// „[BPQ-6.0.24.1-IHJM$]“. Nur der erste Text nach dem Verbinden zählt, damit
// später gelesene Mails nichts auslösen.

/** So viele Zeichen nach dem Verbinden bzw. Weiterverbinden werden geprüft. */
export const SOFTWARE_WINDOW = 1500;
/** Höchstlänge der Anzeige. */
export const SOFTWARE_MAX = 28;
/** Längere Zeilen sind keine Kennung. */
const MAX_LINE = 200;

const SID = /^\[([A-Za-z]\w*)-(\S+)-[A-Z0-9]*\$\]$/;
const NAMES =
  "OpenBCM|\\(X\\)NET|XNET|PC/FlexNet|FlexNet(?:32|95|NT)?|TheNetNode|TheNet|TNN|DPBOX|DieBox|F6FBB|LinFBB|FBB|BPQ32|LinBPQ|BPQMail|XRouter|XRPi|JNOS|TNOS|WAMPES|URONode|LinuxNode|LinPac|Paxon";
const BANNER = new RegExp(`(?:^|[^A-Za-z0-9])((?:${NAMES})(?:/[A-Za-z0-9]+)?[ -]*(?:Version |Ver\\.? ?|V\\.? ?)?\\d+\\.\\d[A-Za-z0-9.+-]*)`, "i");
const CONNECTED = /^\s*\*\*\*\s*(?:re)?connected to /i;

/** Kennung in einer Zeile, sonst `null`. hamterm selbst hat ein eigenes Abzeichen. */
export function softwareIn(line: string): string | null {
  const l = line.trim();
  if (!l || l.length > MAX_LINE) return null;
  const sid = SID.exec(l);
  if (sid) {
    const name = sid[1].toUpperCase();
    if (name === "HAMTERM") return null;
    return `${name === "BPQ" ? "BPQMail" : sid[1]} ${sid[2]}`;
  }
  const b = BANNER.exec(l);
  return b ? b[1].replace(/\s+/g, " ").replace(/[.+-]+$/, "") : null;
}

/** Kürzt die Kennung für die Anzeige. */
export function clipSoftware(s: string): string {
  return s.length > SOFTWARE_MAX ? `${s.slice(0, SOFTWARE_MAX - 1)}…` : s;
}

/** Sucht je Verbindung die Kennung der Station, mit der man gerade spricht. */
export class SoftwareScan {
  #line = "";
  #left = SOFTWARE_WINDOW;
  #found: string | null = null;
  /** Neue Station schon am Text erkannt; das folgende `SessionHops` gehört dazu. */
  #fromText = false;

  get found(): string | null {
    return this.#found;
  }

  #restart(): void {
    this.#left = SOFTWARE_WINDOW;
    this.#found = null;
  }

  /** Empfangener Text (Zeilenende `\n`). */
  push(text: string): void {
    const parts = (this.#line + text).split("\n");
    const rest = parts.pop() ?? "";
    // Eine überlange Zeile ist weder Kennung noch Meldung: nur begrenzt merken.
    this.#line = rest.slice(0, MAX_LINE + 1);
    for (const p of parts) {
      if (CONNECTED.test(p)) {
        this.#restart();
        this.#fromText = true;
        continue;
      }
      if (this.#left <= 0) continue;
      this.#left -= p.length + 1;
      this.#found ??= softwareIn(p);
    }
  }

  /** Weiterverbunden oder zurück beim Knoten (`SessionHops`). */
  hop(): void {
    if (!this.#fromText) {
      this.#line = "";
      this.#restart();
    }
    this.#fromText = false;
  }
}
