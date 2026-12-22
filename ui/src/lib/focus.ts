// Fokusregeln des Terminals: Der Fokus gehört immer dem Eingabefeld, Tastendrücke
// außerhalb anderer Eingabefelder werden dorthin umgeleitet.

export const COMPOSER_ID = "composer-input";

const EINGABE = new Set(["INPUT", "TEXTAREA", "SELECT"]);

/** Soll diese Taste ins Eingabefeld des Terminals umgeleitet werden? */
export function shouldRedirectKey(
  e: KeyboardEvent,
  target: Element | null,
  modalOpen: boolean,
): boolean {
  if (modalOpen || e.isComposing) return false;
  if (e.ctrlKey || e.metaKey || e.altKey) return false;
  // Nur druckbare Zeichen (Sondertasten haben Namen wie "Enter", "F5"); Tottasten und
  // der Beginn einer IME-Eingabe gehören dazu, damit die Folge nicht verloren geht.
  if ([...e.key].length !== 1 && e.key !== "Dead" && e.key !== "Process") return false;
  if (target) {
    if (EINGABE.has(target.tagName)) return false;
    if ((target as HTMLElement).isContentEditable) return false;
    // Leertaste bedient Knöpfe und Links.
    if (e.key === " " && (target.tagName === "BUTTON" || target.tagName === "A")) return false;
  }
  return true;
}

/** Setzt den Fokus ins Eingabefeld des aktiven Terminals (falls vorhanden). */
export function focusComposer(): void {
  document.getElementById(COMPOSER_ID)?.focus({ preventScroll: true });
}
