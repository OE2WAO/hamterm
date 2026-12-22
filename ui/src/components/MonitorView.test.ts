import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({
  traceStart: vi.fn(() => Promise.resolve(7)),
  traceStop: vi.fn(() => Promise.resolve()),
}));

import MonitorView from "./MonitorView.svelte";
import { traceStop } from "../lib/api";
import { setLang } from "../lib/i18n";
import { monitorTab, traces } from "../lib/trace";

describe("MonitorView Tabs", () => {
  let ziel: HTMLElement;
  beforeEach(() => {
    setLang("de");
    traces.set([]);
    monitorTab.set(null);
    vi.mocked(traceStop).mockClear();
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("ohne Spur keine Tab-Leiste; mit Spur Tabs, Klick wechselt, × schließt", async () => {
    const c = mount(MonitorView, { target: ziel });
    flushSync();
    expect(ziel.querySelector(".tabs")).toBeNull();

    traces.set([{ id: 7, port: 1, a: "DB0AAA", b: "DB0BBB", caller: "", blocks: [] }]);
    await tick();
    const tabs = [...ziel.querySelectorAll(".tabs .tab-main")];
    expect(tabs.map((x) => x.textContent?.trim())).toEqual(["Monitor", "TRACE DB0AAA ↔ DB0BBB"]);

    (tabs[1] as HTMLElement).click();
    await tick();
    expect(get(monitorTab)).toBe(7);
    expect(ziel.querySelector('[data-trace-id="7"]')).not.toBeNull();
    expect(ziel.querySelector(".mon-list")).not.toBeNull();
    expect((ziel.querySelector(".mon-pane") as HTMLElement).hidden).toBe(true);

    (ziel.querySelector(".tab-x") as HTMLElement).click();
    await tick();
    await tick();
    expect(traceStop).toHaveBeenCalledWith(7);
    expect(get(monitorTab)).toBeNull();
    expect(get(traces)).toEqual([]);
    expect(ziel.querySelector(".mon-list")).not.toBeNull();
    expect((ziel.querySelector(".mon-pane") as HTMLElement).hidden).toBe(false);
    unmount(c);
  });
});
