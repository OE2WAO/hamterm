// Neuladen der Oberfläche verhindern: Das Rechtsklick-Menü der WebView
// („Aktualisieren“) und F5/Strg+R laden die Seite neu. Die Oberfläche verliert
// dabei alle laufenden Verbindungen aus den Augen und zeigt die Tabs vom letzten
// Programmstart als getrennt, während die Engine sie weiter hält.

/** Textfeld: das Menü dort (Einfügen, Ausschneiden …) kennt kein „Aktualisieren“. */
function istTextfeld(el: Element | null): boolean {
  const f = el?.closest("input, textarea, [contenteditable]");
  if (!f) return false;
  if (f instanceof HTMLInputElement) return /^(text|password|search|number|email|url|tel)$/.test(f.type) && !f.disabled;
  if (f instanceof HTMLTextAreaElement) return !f.disabled;
  return f.getAttribute("contenteditable") !== "false";
}

/** Liegt der Punkt auf markiertem Text? Nur dann zeigt die WebView „Kopieren“ statt des Seitenmenüs. */
function aufMarkierung(x: number, y: number): boolean {
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed) return false;
  for (let i = 0; i < sel.rangeCount; i++) {
    for (const r of sel.getRangeAt(i).getClientRects()) {
      if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return true;
    }
  }
  return false;
}

/** Tasten, die die WebView neu laden: F5, Strg+R (auch mit Umschalt/Strg) und die Neuladen-Taste. */
export function isReloadKey(e: KeyboardEvent): boolean {
  if (e.key === "F5" || e.key === "BrowserRefresh") return !e.altKey;
  return (e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "r";
}

/** Sperrt das Neuladen für das ganze Fenster; liefert die Abmeldung. */
export function preventReload(): () => void {
  const menue = (e: MouseEvent): void => {
    const el = e.target instanceof Element ? e.target : null;
    if (!istTextfeld(el) && !aufMarkierung(e.clientX, e.clientY)) e.preventDefault();
  };
  // Nur die Standardwirkung: F5 wählt im TERMINAL weiterhin Tab 5.
  const taste = (e: KeyboardEvent): void => {
    if (isReloadKey(e)) e.preventDefault();
  };
  window.addEventListener("contextmenu", menue);
  window.addEventListener("keydown", taste, true);
  return () => {
    window.removeEventListener("contextmenu", menue);
    window.removeEventListener("keydown", taste, true);
  };
}
