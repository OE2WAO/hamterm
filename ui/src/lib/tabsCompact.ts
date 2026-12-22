/**
 * Svelte-Action für Tableisten: Passen die Tabs nicht nebeneinander, bekommt die
 * Leiste die Klasse `compact` (blendet die Stationssymbole aus, siehe theme.css).
 * Entschieden wird immer an der Breite MIT Symbolen, sonst würde die Leiste an der
 * Grenze hin und her springen. Messen und Setzen laufen ohne Zwischenbild.
 */
export function tabsCompact(el: HTMLElement): { destroy(): void } {
  function messen(): void {
    if (el.clientWidth === 0) return; // Ansicht verborgen
    const links = el.scrollLeft;
    el.classList.remove("compact");
    el.classList.toggle("compact", el.scrollWidth > el.clientWidth);
    if (el.scrollLeft !== links) el.scrollLeft = links;
  }

  // Tabs kommen, gehen oder ändern ihren Inhalt (Attribute nicht: `compact` ist selbst eines).
  const mo = new MutationObserver(messen);
  mo.observe(el, { childList: true, characterData: true, subtree: true });
  // Fensterbreite
  const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(messen);
  ro?.observe(el);
  // Nachgeladene Schrift ändert die Breite der Rufzeichen
  let weg = false;
  void document.fonts?.ready.then(() => !weg && messen());
  messen();

  return {
    destroy() {
      weg = true;
      mo.disconnect();
      ro?.disconnect();
    },
  };
}
