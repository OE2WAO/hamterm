import { describe, expect, it } from "vitest";
import { linkify } from "./linkify";
import { shouldRedirectKey } from "./focus";

function key(k: string, init: KeyboardEventInit = {}): KeyboardEvent {
  return new KeyboardEvent("keydown", { key: k, ...init });
}

describe("linkify", () => {
  it("erkennt Links und Rufzeichen", () => {
    expect(linkify("Infos: https://hamnet.example.org/x · 73 de OE5DXL")).toEqual([
      { kind: "text", value: "Infos: " },
      { kind: "url", value: "https://hamnet.example.org/x" },
      { kind: "text", value: " · 73 de " },
      { kind: "call", value: "OE5DXL" },
    ]);
  });
  it("Locator, Version und Zahlen bleiben Text", () => {
    expect(linkify("JN78DH und V1.08 und 4711").every((p) => p.kind === "text")).toBe(true);
  });
  it("Rufzeichen mit SSID", () => {
    expect(linkify("OE2XZR-8 BBS >")[0]).toEqual({ kind: "call", value: "OE2XZR-8" });
  });
  it("Satzzeichen am Linkende gehören nicht zum Link", () => {
    const p = linkify("siehe http://a.example/x).");
    expect(p[1]).toEqual({ kind: "url", value: "http://a.example/x" });
  });
  it("nur http und https werden Links", () => {
    expect(linkify("javascript:alert(1) ftp://x.example").every((p) => p.kind === "text")).toBe(true);
  });
  it("leerer Text ergibt keine Teile", () => {
    expect(linkify("")).toEqual([]);
  });
});

describe("Tastenumleitung", () => {
  it("druckbare Taste auf body geht ins Eingabefeld", () => {
    expect(shouldRedirectKey(key("a"), document.body, false)).toBe(true);
  });
  it("nicht aus anderen Eingabefeldern", () => {
    const inputEl = document.createElement("input");
    expect(shouldRedirectKey(key("a"), inputEl, false)).toBe(false);
    expect(shouldRedirectKey(key("a"), document.createElement("select"), false)).toBe(false);
  });
  it("nicht bei offenem Dialog", () => {
    expect(shouldRedirectKey(key("a"), document.body, true)).toBe(false);
  });
  it("nicht mit Strg/Alt/Meta und nicht bei Sondertasten", () => {
    expect(shouldRedirectKey(key("c", { ctrlKey: true }), document.body, false)).toBe(false);
    expect(shouldRedirectKey(key("c", { altKey: true }), document.body, false)).toBe(false);
    expect(shouldRedirectKey(key("Enter"), document.body, false)).toBe(false);
    expect(shouldRedirectKey(key("F5"), document.body, false)).toBe(false);
  });
  it("Tottaste und IME-Beginn werden umgeleitet", () => {
    expect(shouldRedirectKey(key("Dead"), document.body, false)).toBe(true);
    expect(shouldRedirectKey(key("Process"), document.body, false)).toBe(true);
    expect(shouldRedirectKey(key("Dead"), document.createElement("input"), false)).toBe(false);
  });
  it("Leertaste auf einem Knopf bleibt beim Knopf", () => {
    expect(shouldRedirectKey(key(" "), document.createElement("button"), false)).toBe(false);
  });
});
