import { describe, expect, it } from "vitest";
import { functionKeyIndex, overlayInDocument, termKeyAction, type TermKeyContext } from "./termKeys";

function key(k: string, init: KeyboardEventInit = {}): KeyboardEvent {
  return new KeyboardEvent("keydown", { key: k, cancelable: true, ...init });
}

const frei: TermKeyContext = { overlayOpen: false, hasActive: true, tabs: 3 };

describe("Tasten im Terminal", () => {
  it("Strg+N und Esc öffnen „Neue Verbindung“, Strg+T nicht mehr", () => {
    expect(termKeyAction(key("n", { ctrlKey: true }), frei)).toEqual({ kind: "new" });
    expect(termKeyAction(key("N", { ctrlKey: true }), frei)).toEqual({ kind: "new" });
    expect(termKeyAction(key("Escape"), frei)).toEqual({ kind: "new" });
    expect(termKeyAction(key("t", { ctrlKey: true }), frei)).toBeNull();
    // Ohne Tab ebenfalls.
    expect(termKeyAction(key("Escape"), { ...frei, hasActive: false, tabs: 0 })).toEqual({ kind: "new" });
  });

  it("Esc öffnet nichts, wenn etwas offen ist oder die Taste schon verbraucht wurde", () => {
    expect(termKeyAction(key("Escape"), { ...frei, overlayOpen: true })).toBeNull();
    const e = key("Escape");
    e.preventDefault();
    expect(termKeyAction(e, frei)).toBeNull();
    expect(termKeyAction(key("n", { ctrlKey: true }), { ...frei, overlayOpen: true })).toEqual({ kind: "swallow" });
  });

  it("Strg+D trennt den aktiven Tab, Strg+F sucht", () => {
    expect(termKeyAction(key("d", { ctrlKey: true }), frei)).toEqual({ kind: "disconnect" });
    expect(termKeyAction(key("d", { ctrlKey: true }), { ...frei, hasActive: false })).toEqual({ kind: "swallow" });
    expect(termKeyAction(key("f", { ctrlKey: true }), frei)).toEqual({ kind: "search" });
    expect(termKeyAction(key("d"), frei)).toBeNull();
  });

  it("F1–F12 wählen Tab 1–12; ohne Tab, mit Strg/Umschalt oder offenem Dialog nur unterdrückt", () => {
    expect(termKeyAction(key("F1"), frei)).toEqual({ kind: "tab", index: 0 });
    expect(termKeyAction(key("F3"), frei)).toEqual({ kind: "tab", index: 2 });
    expect(termKeyAction(key("F4"), frei)).toEqual({ kind: "swallow" });
    expect(termKeyAction(key("F12"), { ...frei, tabs: 12 })).toEqual({ kind: "tab", index: 11 });
    expect(termKeyAction(key("F5", { ctrlKey: true }), frei)).toEqual({ kind: "swallow" });
    expect(termKeyAction(key("F1"), { ...frei, overlayOpen: true })).toEqual({ kind: "swallow" });
    // Alt+F4 bleibt dem System.
    expect(termKeyAction(key("F4", { altKey: true }), frei)).toBeNull();
    expect(functionKeyIndex("F13")).toBeNull();
    expect(functionKeyIndex("F10")).toBe(9);
  });

  it("gehaltene Taste wiederholt nichts (Strg+D bleibt sanft)", () => {
    expect(termKeyAction(key("d", { ctrlKey: true, repeat: true }), frei)).toEqual({ kind: "swallow" });
    expect(termKeyAction(key("n", { ctrlKey: true, repeat: true }), frei)).toEqual({ kind: "swallow" });
    expect(termKeyAction(key("F2", { repeat: true }), frei)).toEqual({ kind: "swallow" });
    expect(termKeyAction(key("Escape", { repeat: true }), frei)).toBeNull();
  });

  it("Strg+Pfeil gehört dem Eingabefeld", () => {
    expect(termKeyAction(key("ArrowLeft", { ctrlKey: true }), frei)).toBeNull();
    expect(termKeyAction(key("ArrowRight", { ctrlKey: true, shiftKey: true }), frei)).toBeNull();
  });

  it("erkennt offene Dialoge und Menüs im Dokument", () => {
    document.body.innerHTML = "";
    expect(overlayInDocument()).toBe(false);
    const m = document.body.appendChild(document.createElement("div"));
    m.setAttribute("role", "menu");
    expect(overlayInDocument()).toBe(true);
    document.body.innerHTML = "";
  });
});
