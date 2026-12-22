import { beforeEach, describe, expect, it } from "vitest";
import { flushSync, mount, tick } from "svelte";
import TraceView from "./TraceView.svelte";
import { setLang } from "../lib/i18n";
import { settings } from "../lib/stores";
import { traceStyleOverride, type Trace } from "../lib/trace";

const trace: Trace = {
  id: 3,
  port: 1,
  a: "DB0AAA",
  b: "DB0BBB",
  caller: "DB0AAA",
  blocks: [
    { kind: "sys", time_ms: 0, sys: "start", from: null },
    { kind: "sys", time_ms: 1000, sys: "connect", from: "DB0AAA" },
    { kind: "text", time_ms: 2000, from: "DB0AAA", text: "Hallo\n" },
    { kind: "text", time_ms: 3000, from: "DB0BBB", text: "Servus\n" },
    { kind: "sys", time_ms: 4000, sys: "gap", from: null },
    { kind: "sys", time_ms: 5000, sys: "packed_missing", from: "DB0BBB" },
    { kind: "sys", time_ms: 6000, sys: "disconnect", from: "DB0AAA" },
  ],
};

function stil(s: string | undefined): void {
  settings.set(s ? ({ ui: { term_style: s } } as never) : null);
}

describe("TraceView", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    traceStyleOverride.set({});
  });

  it("Umschalter wechselt den Stil nur für diesen TRACE-Tab", async () => {
    stil("messenger");
    mount(TraceView, { target: ziel, props: { trace } });
    flushSync();
    const knopf = ziel.querySelector('[data-testid="trace-style"]') as HTMLButtonElement;
    expect(knopf.title).toBe("TRACE-Stil: Einfach");
    knopf.click();
    flushSync();
    await tick();
    expect(ziel.querySelector(".bub")).toBeNull();
    expect(ziel.querySelector(".tl.own")?.textContent).toContain("Hallo");
    expect(knopf.title).toBe("TRACE-Stil: Messenger");
    knopf.click();
    flushSync();
    expect(ziel.querySelector(".bub.own")).not.toBeNull();
    expect(traceStyleOverride).toBeDefined();
  });

  it("Messenger: Rufer rechts (own), Gegenseite links (peer)", async () => {
    stil("messenger");
    mount(TraceView, { target: ziel, props: { trace } });
    flushSync();
    await tick();
    expect(ziel.querySelector('[data-trace-id="3"]')).not.toBeNull();
    expect(ziel.querySelector(".bub.own")?.textContent).toContain("Hallo");
    expect(ziel.querySelector(".bub.peer")?.textContent).toContain("Servus");
  });

  it("Einfach: Zeilen in zwei Farben", async () => {
    stil("simple");
    mount(TraceView, { target: ziel, props: { trace } });
    flushSync();
    await tick();
    expect(ziel.querySelector(".bub")).toBeNull();
    expect(ziel.querySelector(".tl.own")?.textContent).toContain("Hallo");
    expect(ziel.querySelector(".tl.peer")?.textContent).toContain("Servus");
  });

  it("Lücke: Einfach zeigt nur „…“, Messenger den Hinweis", async () => {
    stil("simple");
    mount(TraceView, { target: ziel, props: { trace } });
    flushSync();
    await tick();
    const l = ziel.querySelector("[data-gap]") as HTMLElement;
    expect(l.textContent).toBe("…");
    expect(l.title).toBe("… Frames fehlen (nicht mitgehört)");
    (ziel.querySelector('[data-testid="trace-style"]') as HTMLButtonElement).click();
    flushSync();
    await tick();
    expect(ziel.querySelector("[data-gap]")?.textContent).toBe("… Frames fehlen (nicht mitgehört)");
  });

  it("Systemzeilen übersetzt", async () => {
    stil("messenger");
    mount(TraceView, { target: ziel, props: { trace } });
    flushSync();
    await tick();
    const t = ziel.textContent ?? "";
    expect(t).toContain("TRACE seit ");
    expect(t).toContain("Verbindungsaufbau DB0AAA → DB0BBB");
    expect(t).toContain("DB0AAA trennt die Verbindung");
    expect(t).toContain("… Frames fehlen (nicht mitgehört)");
    expect(t).toContain("gepackter hamterm-Text von DB0BBB, lesbar ab dem nächsten Neuvorladen");
    expect(t).not.toContain("Noch keine Unterhaltung.");
  });

  it("nur Start-Block: Hinweis", async () => {
    stil("messenger");
    const leer: Trace = { ...trace, blocks: [trace.blocks[0]] };
    mount(TraceView, { target: ziel, props: { trace: leer } });
    flushSync();
    await tick();
    expect(ziel.textContent).toContain("Noch keine Unterhaltung.");
  });
});
