import { describe, expect, it } from "vitest";
import { markEmoji } from "./emojiLine";
import { linkify } from "./linkify";

const finde = (text: string, allein: boolean): string[] => {
  const teile = markEmoji(text, linkify(text));
  expect(teile.map((x) => x.value).join("")).toBe(text);
  return teile.flatMap((x) => (x.kind === "emoji" && x.allein === allein ? [x.value] : []));
};
const emojis = (text: string): string[] => finde(text, true);

describe("Emoji allein in der Zeile", () => {
  it("einzelnes Emoji, auch zusammengesetzt", () => {
    for (const e of ["🙂", "👍🏽", "❤️", "🇦🇹", "👨‍👩‍👧", "🏴󠁧󠁢󠁳󠁣󠁴󠁿", "1️⃣", "❤️‍🔥"]) {
      expect(emojis(e)).toEqual([e]);
      expect(emojis(`${e}\r\n`)).toEqual([e]);
    }
  });

  it("eigene Zeile in einem längeren Block", () => {
    expect(emojis("Hallo OE2WAO\n 🙂 \nhttps://oe2xzr.at\n👍")).toEqual(["🙂", "👍"]);
  });

  it("lange Emoji-Ketten der Gegenstelle bremsen nicht", () => {
    for (const kette of ["\u{1F600}" + "\u200D\u{1F600}".repeat(2000) + "x", "\u{1F600}\uFE0F".repeat(2000) + "x", "\n \t".repeat(2000) + "x"]) {
      const t0 = performance.now();
      expect(emojis(kette)).toEqual([]);
      expect(performance.now() - t0).toBeLessThan(500);
    }
  });

  it("nicht bei Text daneben, mehreren Emojis oder Schriftzeichen", () => {
    for (const x of ["Gut 🙂", "🙂 73", "🙂🙂", "🙂 🙂", "©", "™", "1", "#", "", "OE2WAO"]) expect(emojis(x), x).toEqual([]);
  });

  it("im Text und mehrere nebeneinander: eigene Teile, nicht allein", () => {
    expect(finde("Gut 🙂 73 👍🏽", false)).toEqual(["🙂", "👍🏽"]);
    expect(finde("🙂🙂 🇦🇹", false)).toEqual(["🙂🙂", "🇦🇹"]);
    for (const x of ["©", "™", "1", "#", "", "OE2WAO"]) expect(finde(x, false), x).toEqual([]);
    expect(finde("https://oe2xzr.at 🙂\n👍", false)).toEqual(["🙂"]);
  });
});
