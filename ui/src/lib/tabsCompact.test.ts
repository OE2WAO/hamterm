import { describe, expect, it } from "vitest";
import { tabsCompact } from "./tabsCompact";

/** Leiste mit Tabs zu 100 px, davon 20 px Symbol (entfällt mit `compact`). */
function leiste(breite: number, tabs: number) {
  const el = document.createElement("div");
  const mass = { breite };
  Object.defineProperty(el, "clientWidth", { get: () => mass.breite });
  Object.defineProperty(el, "scrollWidth", {
    get: () => Math.max(mass.breite, el.children.length * (el.classList.contains("compact") ? 80 : 100)),
  });
  const dazu = () => el.appendChild(document.createElement("span"));
  for (let i = 0; i < tabs; i++) dazu();
  return { el, mass, dazu };
}
const kompakt = (el: HTMLElement) => el.classList.contains("compact");
const warten = () => new Promise((r) => setTimeout(r));

describe("tabsCompact", () => {
  it("blendet Symbole erst aus, wenn die Tabs nicht mehr passen, und wieder ein", async () => {
    const { el, dazu } = leiste(300, 3);
    const a = tabsCompact(el);
    expect(kompakt(el)).toBe(false);
    dazu();
    await warten();
    expect(kompakt(el)).toBe(true);
    // Ohne Symbole braucht ein 4. Tab 320 px; mit drei Tabs passt alles wieder.
    el.lastChild!.remove();
    await warten();
    expect(kompakt(el)).toBe(false);
    a.destroy();
  });

  it("bleibt kompakt, wenn die Tabs nur ohne Symbole passen", async () => {
    const { el } = leiste(350, 4);
    const a = tabsCompact(el);
    expect(kompakt(el)).toBe(true);
    el.firstElementChild!.textContent = "x";
    await warten();
    expect(kompakt(el)).toBe(true);
    a.destroy();
  });

  it("verborgene Leiste (Breite 0) ändert nichts; nach destroy ruhig", async () => {
    const { el, mass, dazu } = leiste(350, 4);
    const a = tabsCompact(el);
    mass.breite = 0;
    dazu();
    await warten();
    expect(kompakt(el)).toBe(true);
    a.destroy();
    mass.breite = 900;
    dazu();
    await warten();
    expect(kompakt(el)).toBe(true);
  });
});
