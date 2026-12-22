import { beforeEach, describe, expect, it } from "vitest";
import { HISTORY_MAX, HistoryCursor, clearHistory, forgetHistory, moveHistory, remember } from "./history";

const cursor = (tab = 1) => {
  const c = new HistoryCursor();
  c.setTab(tab);
  return c;
};

describe("Eingabe-Historie", () => {
  beforeEach(() => clearHistory());

  it("blättert nach oben bis zum ältesten und zurück zum Entwurf", () => {
    remember(1, "L");
    remember(1, "R 12");
    const c = cursor();
    expect(c.up("ent")).toBe("R 12");
    expect(c.up("R 12")).toBe("L");
    expect(c.up("L")).toBeNull();
    expect(c.down()).toBe("R 12");
    expect(c.down()).toBe("ent");
    expect(c.down()).toBeNull();
  });

  it("je Tab getrennt, nie tabübergreifend", () => {
    remember(1, "L");
    remember(2, "B");
    expect(cursor(1).up("")).toBe("L");
    expect(cursor(2).up("")).toBe("B");
    expect(cursor(3).up("")).toBeNull();
    const c = cursor(1);
    expect(c.up("")).toBe("L");
    c.setTab(2);
    expect(c.up("")).toBe("B");
    expect(c.up("B")).toBeNull();
  });

  it("geschlossener Tab: Historie verworfen", () => {
    remember(1, "L");
    forgetHistory(1);
    expect(cursor(1).up("")).toBeNull();
  });

  it("neu verbinden: Historie wandert in den neuen Tab", () => {
    remember(1, "L");
    moveHistory(1, 5);
    expect(cursor(1).up("")).toBeNull();
    expect(cursor(5).up("")).toBe("L");
  });

  it("leere Eingaben und direkte Wiederholungen werden nicht gemerkt", () => {
    remember(1, "");
    remember(1, "  ");
    remember(1, "L");
    remember(1, "L");
    const c = cursor();
    expect(c.up("")).toBe("L");
    expect(c.up("L")).toBeNull();
  });

  it("ohne Historie passiert nichts", () => {
    const c = cursor();
    expect(c.up("x")).toBeNull();
    expect(c.down()).toBeNull();
  });

  it(`hält höchstens ${HISTORY_MAX} Einträge je Tab`, () => {
    for (let i = 0; i < HISTORY_MAX + 5; i++) remember(1, `c${i}`);
    const c = cursor();
    let n = 0;
    let last = "";
    for (let r = c.up(""); r !== null; r = c.up(r)) {
      n++;
      last = r;
    }
    expect(n).toBe(HISTORY_MAX);
    expect(last).toBe("c5");
  });

  it("reset beginnt wieder beim neuesten Eintrag", () => {
    remember(1, "a");
    remember(1, "b");
    const c = cursor();
    c.up("");
    c.up("b");
    c.reset();
    expect(c.up("")).toBe("b");
  });
});
