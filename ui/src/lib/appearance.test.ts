import { beforeEach, describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import type { UiSettings } from "./api";
import { EMOJI_FONTS, applyAppearance, fontStack, inkFor, uiScale } from "./appearance";

const ui = (p: Partial<UiSettings> = {}): UiSettings => ({
  date_format: "auto",
  theme: "system",
  accent: "",
  colors: {},
  font: "IBM Plex Mono",
  size: 14,
  density: "normal",
  lang: "de",
  ...p,
});

describe("applyAppearance", () => {
  let root: HTMLElement;
  beforeEach(() => {
    root = document.createElement("html");
  });

  it("Farbschema: system entfernt data-theme, hell/dunkel setzen es", () => {
    applyAppearance(root, ui({ theme: "dark" }));
    expect(root.dataset.theme).toBe("dark");
    applyAppearance(root, ui({ theme: "light" }));
    expect(root.dataset.theme).toBe("light");
    applyAppearance(root, ui({ theme: "system" }));
    expect(root.dataset.theme).toBeUndefined();
    applyAppearance(root, ui({ theme: "auto" }));
    expect(root.dataset.theme).toBeUndefined();
  });

  it("leerer Akzent lässt die Bernstein-Vorgabe des Farbschemas gelten", () => {
    applyAppearance(root, ui({ accent: "#123456" }));
    expect(root.style.getPropertyValue("--accent")).toBe("#123456");
    applyAppearance(root, ui({ accent: "" }));
    expect(root.style.getPropertyValue("--accent")).toBe("");
    expect(root.style.getPropertyValue("--accent-light")).toBe("");
  });

  it("Akzentpaar setzt hell und dunkel getrennt, eine Farbe gilt für beide", () => {
    applyAppearance(root, ui({ accent: "#0b7a86,#3fc1cf" }));
    expect(root.style.getPropertyValue("--accent-light")).toBe("#0b7a86");
    expect(root.style.getPropertyValue("--accent-dark")).toBe("#3fc1cf");
    expect(root.style.getPropertyValue("--accent")).toBe("");
    applyAppearance(root, ui({ accent: "#ffffff" }));
    expect(root.style.getPropertyValue("--accent-light")).toBe("");
    expect(root.style.getPropertyValue("--accent-ink")).toBe("#1b1306");
  });

  it("ungültige Farben werden ignoriert", () => {
    applyAppearance(root, ui({ accent: "rot", colors: { "t-own": "grün", "c-ui": "#00ff00", fremd: "#000000" } }));
    expect(root.style.getPropertyValue("--accent")).toBe("");
    expect(root.style.getPropertyValue("--t-own")).toBe("");
    expect(root.style.getPropertyValue("--c-ui")).toBe("#00ff00");
    expect(root.style.getPropertyValue("--fremd")).toBe("");
  });

  it("Zurücksetzen der Farben entfernt die Überschreibungen", () => {
    applyAppearance(root, ui({ colors: { "c-info": "#010203" } }));
    expect(root.style.getPropertyValue("--c-info")).toBe("#010203");
    applyAppearance(root, ui({ colors: {} }));
    expect(root.style.getPropertyValue("--c-info")).toBe("");
    // Kartenbeschriftung: Schein passend zur Schrift (dunkle Schrift → weißer Schein, helle → dunkler).
    applyAppearance(root, ui({ colors: { "m-label": "#102030" } }));
    expect(root.style.getPropertyValue("--m-label")).toBe("#102030");
    expect(root.style.getPropertyValue("--m-label-halo")).toBe("#ffffff");
    applyAppearance(root, ui({ colors: { "m-label": "#ffee88" } }));
    expect(root.style.getPropertyValue("--m-label-halo")).toBe("#111827");
    applyAppearance(root, ui({ colors: {} }));
    expect(root.style.getPropertyValue("--m-label-halo")).toBe("");
  });

  it("Schrift, Größe (begrenzt) und Dichte", () => {
    applyAppearance(root, ui({ font: "Cascadia Mono", size: 99, density: "compact" }));
    expect(root.style.getPropertyValue("--font-term")).toContain('"Cascadia Mono"');
    expect(root.style.getPropertyValue("--term-size")).toBe("18px");
    expect(root.dataset.density).toBe("compact");
    applyAppearance(root, ui({ font: "", size: 3, density: "normal" }));
    expect(root.style.getPropertyValue("--font-term")).toBe("");
    expect(root.style.getPropertyValue("--term-size")).toBe("10px");
    expect(root.dataset.density).toBeUndefined();
  });

  it("fontStack und inkFor", () => {
    expect(fontStack("")).toBeNull();
    expect(fontStack("system")).toContain("ui-monospace");
    expect(fontStack('Ev"il')).not.toContain('Ev"il');
    expect(inkFor("#000000")).toBe("#ffffff");
    expect(inkFor("#f0a640")).toBe("#1b1306");
  });
});

describe("Schriftgröße skaliert Terminal, Info-Spalte und Monitor", () => {
  it("Faktoren: 14 px unskaliert, kleiner hält Knöpfe, größer lässt sie mitwachsen", () => {
    expect(uiScale(14)).toEqual({ zoom: 1, keep: 1 });
    expect(uiScale(10)).toEqual({ zoom: 0.7143, keep: 1.4 });
    expect(uiScale(18)).toEqual({ zoom: 1.2857, keep: 1 });
  });

  it("setzt die Faktoren als CSS-Variablen", () => {
    const root = document.createElement("div");
    applyAppearance(root, ui({ size: 10 }));
    expect(root.style.getPropertyValue("--ui-zoom")).toBe("0.7143");
    expect(root.style.getPropertyValue("--ui-keep")).toBe("1.4");
    applyAppearance(root, ui({ size: 99 }));
    expect(root.style.getPropertyValue("--ui-zoom")).toBe("1.2857");
    expect(root.style.getPropertyValue("--ui-keep")).toBe("1");
  });

  it("CSS: skaliert nur diese Bereiche, Knöpfe nie kleiner, Dialoge und Menüs unskaliert", () => {
    const css = readFileSync(resolve(__dirname, "theme.css"), "utf8").split(/\r?\n/);
    const regel = (anfang: string) => css.find((z) => z.startsWith(anfang)) ?? "";
    const bereiche = regel(".term-main, .dock > .mon-head");
    expect(bereiche).toContain(".linkstate{zoom:var(--ui-zoom, 1); --term-size:14px}");
    // nicht das Dock selbst: dessen gezogene Höhe bleibt in echten Pixeln
    expect(bereiche).not.toMatch(/\.dock[,{]/);
    expect(regel(":is(.term-main, .mon-head, .linkstate) :is(.btn, .icon-btn")).toContain("{zoom:var(--ui-keep, 1)}");
    expect(regel(":is(.term-main, .mon-head, .linkstate) :is(.btn")).not.toContain(".send");
    expect(regel(".term-main :is(.linkbar, .linkline)")).toContain("height:calc(var(--bar-h) * var(--ui-keep, 1))");
    expect(regel(".term-main :is(.modal, .menu-backdrop, .call-menu, .emoji-picker)")).toContain("zoom:calc(1 / var(--ui-zoom, 1))");
  });
});

describe("Schriften: Mono-Raster und Emojis ohne Netz", () => {
  const lies = (datei: string) => readFileSync(resolve(__dirname, datei), "utf8");

  it("Farb-Emoji-Schriften stehen vor den Sammelnamen", () => {
    for (const f of ["IBM Plex Mono", "system", "sans"]) {
      const s = fontStack(f) ?? "";
      expect(s).toContain(EMOJI_FONTS);
      // vor dem abschließenden Sammelnamen (monospace bzw. sans-serif)
      const letzter = s.split(", ").pop() ?? "";
      expect(["monospace", "sans-serif"]).toContain(letzter);
      expect(s.indexOf(EMOJI_FONTS)).toBeLessThan(s.lastIndexOf(letzter));
    }
    const css = lies("theme.css");
    for (const v of ["--font-ui:", "--font-mono:", "--font-display:"]) {
      const z = css.split(/\r?\n/).find((l) => l.includes(v)) ?? "";
      expect(z).toContain(EMOJI_FONTS);
    }
  });

  it("Rahmenzeichen kommen in jedem Gewicht aus der mitgelieferten Schrift gleicher Breite, vor Plex", () => {
    const css = lies("../assets/fonts.css").split(/\r?\n/);
    const jb = css.filter((z) => z.includes("jetbrains-mono-400-normal.woff2"));
    expect(jb.map((z) => /font-weight:(\d+)/.exec(z)?.[1])).toEqual(["400", "500", "600"]);
    for (const z of jb) {
      expect(z).toContain("font-family:'IBM Plex Mono'");
      expect(z).toContain("U+2500-25FF");
    }
    const erstesPlex = css.findIndex((z) => z.includes("ibm-plex-mono-"));
    expect(css.indexOf(jb[2])).toBeLessThan(erstesPlex);
    // nur lokale Dateien, keine Adressen
    expect(css.join("\n")).not.toMatch(/https?:|\/\//);
  });
});
