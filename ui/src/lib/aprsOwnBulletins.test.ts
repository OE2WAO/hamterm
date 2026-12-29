import { describe, expect, it } from "vitest";
import { newDraft, nextFreeId, restText, takenAddresses } from "./aprsOwnBulletins";
import type { OwnBulletin } from "./api";

const b = (id: number, state: OwnBulletin["state"], ...addr: string[]): OwnBulletin => ({
  id, own_call: "OE2WAO", spec: { content: { kind: "general", group: "", first: "0", text: "x", exercise: false }, repeat: "min20", way: "rf" },
  lines: addr.map((a) => ({ addr: a, text: "x" })), state, created_ms: 0, until_ms: 0, next_ms: 0, last_ms: null, sent_rf: false, sent_net: false, waiting: false,
});

describe("eigene Bulletins", () => {
  it("nächste freie Kennung: Laufendes und Angehaltenes belegt, Beendetes und das geänderte nicht", () => {
    const l = [b(1, "running", "BLN0", "BLN1"), b(2, "held", "BLN2", "BLN0FRA"), b(3, "done", "BLN3")];
    const t = takenAddresses(l, null);
    expect(nextFreeId("general", "", t)).toBe("3");
    expect(nextFreeId("group", "FRA", t)).toBe("1");
    expect(nextFreeId("group", "SBG", t)).toBe("0");
    expect(nextFreeId("announce", "", t)).toBe("A");
    expect(nextFreeId("general", "", takenAddresses(l, 1))).toBe("0");
    expect(newDraft(l, "net")).toMatchObject({ way: "net", repeat: "min20", edit: null, content: { first: "3" } });
  });

  it("Restzeit in zwei Einheiten", () => {
    expect([0, 59_000, 60 * 60_000, 220 * 60_000, 95 * 3_600_000].map(restText)).toEqual(["0 min", "1 min", "1 h", "3 h 40 min", "3 d 23 h"]);
  });
});
