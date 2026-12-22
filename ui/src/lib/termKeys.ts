// Tastenkürzel der Terminal-Ansicht: Strg+N/Esc (Neue Verbindung), Strg+F
// (Suche), Strg+D (Trennen), F1–F12 (Tab 1–12).

/** Was eine Taste in der Terminal-Ansicht auslöst. */
export type TermKeyAction =
  | { kind: "new" }
  | { kind: "search" }
  | { kind: "disconnect" }
  | { kind: "tab"; index: number }
  /** Nur die Standardwirkung unterdrücken (F-Taste ohne Tab, Kürzel bei offenem Dialog). */
  | { kind: "swallow" }
  | null;

/** Lage, in der die Taste gedrückt wurde. */
export interface TermKeyContext {
  /** Dialog „Neue Verbindung“ oder ein anderer Dialog/ein Menü ist offen. */
  overlayOpen: boolean;
  /** Ein Terminal-Tab ist aktiv. */
  hasActive: boolean;
  /** Anzahl der Tabs. */
  tabs: number;
}

/** Ist gerade ein Dialog oder Menü im Dokument offen? */
export function overlayInDocument(doc: Document = document): boolean {
  return !!doc.querySelector('.modal, [role="dialog"], [role="menu"], [role="listbox"]');
}

/** F1–F12 → 0–11, sonst `null`. */
export function functionKeyIndex(key: string): number | null {
  const m = /^F([1-9]|1[0-2])$/.exec(key);
  return m ? Number(m[1]) - 1 : null;
}

/**
 * Wertet eine Taste aus. Esc öffnet „Neue Verbindung“ nur, wenn sie niemand
 * vorher verbraucht hat (`defaultPrevented`) und nichts offen ist.
 * F-Tasten (ohne Alt/Win, damit Alt+F4 wirkt) verlieren immer ihre
 * Standardwirkung (Hilfe, Neuladen, Vollbild, Entwicklerwerkzeuge …).
 * Wiederholungen einer gehaltenen Taste (`repeat`) lösen nichts aus.
 */
export function termKeyAction(e: KeyboardEvent, ctx: TermKeyContext): TermKeyAction {
  const f = functionKeyIndex(e.key);
  if (f !== null && !e.altKey && !e.metaKey) {
    // Gehaltene Taste: nur die Standardwirkung unterdrücken, nichts wiederholen.
    if (e.repeat || e.ctrlKey || e.shiftKey || ctx.overlayOpen || f >= ctx.tabs) return { kind: "swallow" };
    return { kind: "tab", index: f };
  }
  if (e.defaultPrevented || e.isComposing) return null;
  const strg = e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey;
  const k = e.key.toLowerCase();
  // Gehaltene Taste wiederholt nichts: sonst würde aus dem sanften Trennen (Strg+D)
  // sofort ein hartes, oder der Dialog öffnete sich erneut.
  if (strg && e.repeat && (k === "n" || k === "d" || k === "f")) return { kind: "swallow" };
  if (e.key === "Escape" && e.repeat) return null;
  if (strg && k === "n") return ctx.overlayOpen ? { kind: "swallow" } : { kind: "new" };
  if (strg && k === "f") return ctx.overlayOpen || !ctx.hasActive ? { kind: "swallow" } : { kind: "search" };
  if (strg && k === "d") return ctx.overlayOpen || !ctx.hasActive ? { kind: "swallow" } : { kind: "disconnect" };
  if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey && !ctx.overlayOpen) {
    return { kind: "new" };
  }
  return null;
}
