import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { preventReload } from "./noReload";

describe("preventReload", () => {
  let ab: () => void;
  beforeEach(() => {
    document.body.innerHTML = `<p>Empfang</p><input type="text"><input type="checkbox"><textarea></textarea>`;
    ab = preventReload();
  });
  afterEach(() => {
    ab();
    vi.restoreAllMocks();
  });
  const rechts = (sel: string, x = 5, y = 5) => {
    const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y });
    document.querySelector(sel)!.dispatchEvent(e);
    return e.defaultPrevented;
  };
  const taste = (key: string, o: KeyboardEventInit = {}) => {
    const e = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...o });
    document.body.dispatchEvent(e);
    return e.defaultPrevented;
  };

  it("kein Seitenmenü außerhalb von Textfeldern", () => {
    expect(rechts("p")).toBe(true);
    expect(rechts('input[type="checkbox"]')).toBe(true);
    expect(rechts('input[type="text"]')).toBe(false);
    expect(rechts("textarea")).toBe(false);
  });

  it("auf markiertem Text bleibt „Kopieren“, daneben nicht", () => {
    vi.spyOn(window, "getSelection").mockReturnValue({
      isCollapsed: false,
      rangeCount: 1,
      getRangeAt: () => ({ getClientRects: () => [{ left: 0, right: 50, top: 0, bottom: 10 }] }),
    } as never);
    expect(rechts("p", 20, 5)).toBe(false);
    expect(rechts("p", 20, 40)).toBe(true);
  });

  it("F5 und Strg+R laden nicht neu, andere Tasten bleiben", () => {
    expect(taste("F5")).toBe(true);
    expect(taste("F5", { ctrlKey: true })).toBe(true);
    expect(taste("r", { ctrlKey: true })).toBe(true);
    expect(taste("R", { ctrlKey: true, shiftKey: true })).toBe(true);
    expect(taste("r")).toBe(false);
    expect(taste("c", { ctrlKey: true })).toBe(false);
  });

  it("nach der Abmeldung wirkungslos", () => {
    ab();
    expect(taste("F5")).toBe(false);
    expect(rechts("p")).toBe(false);
  });
});
