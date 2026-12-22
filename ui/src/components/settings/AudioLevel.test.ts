import { describe, expect, it } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { setLang } from "../../lib/i18n";
import AudioLevel from "./AudioLevel.svelte";

function zeige(props: { level: number; dcd: boolean; tx: boolean; at: number; now: number }) {
  setLang("de");
  document.body.innerHTML = "";
  const ziel = document.body.appendChild(document.createElement("div"));
  const c = mount(AudioLevel, { target: ziel, props });
  flushSync();
  return { ziel, c };
}

describe("AudioLevel", () => {
  it("shows level bar for -12 dBFS at 80%", () => {
    const { ziel, c } = zeige({ level: -12, dcd: false, tx: false, at: 1000, now: 1200 });
    const bar = ziel.querySelector("[data-level-bar]") as HTMLElement;
    expect(bar.style.width).toBe("80%");
    expect(ziel.querySelector("[data-level-range]")).not.toBeNull();
    expect(ziel.textContent).toContain("-12");
    expect(ziel.querySelector("[data-audio-level]")?.classList.contains("stale")).toBe(false);
    unmount(c);
  });

  it("clamps silence and overload", () => {
    const a = zeige({ level: -100, dcd: false, tx: false, at: 0, now: 0 });
    expect((a.ziel.querySelector("[data-level-bar]") as HTMLElement).style.width).toBe("0%");
    unmount(a.c);
    const b = zeige({ level: 3, dcd: false, tx: false, at: 0, now: 0 });
    expect((b.ziel.querySelector("[data-level-bar]") as HTMLElement).style.width).toBe("100%");
    unmount(b.c);
  });

  it("grey when stale", () => {
    const { ziel, c } = zeige({ level: -12, dcd: true, tx: false, at: 1000, now: 2500 });
    expect(ziel.querySelector("[data-audio-level]")?.classList.contains("stale")).toBe(true);
    unmount(c);
  });

  it("shows dcd dot", () => {
    const { ziel, c } = zeige({ level: -30, dcd: true, tx: false, at: 0, now: 0 });
    expect(ziel.querySelector("[data-dcd]")?.classList.contains("on")).toBe(true);
    unmount(c);
  });

  it("shows transmit hint", () => {
    const a = zeige({ level: -30, dcd: false, tx: false, at: 0, now: 0 });
    expect(a.ziel.querySelector("[data-tx]")).toBeNull();
    unmount(a.c);
    const b = zeige({ level: -30, dcd: false, tx: true, at: 0, now: 0 });
    expect(b.ziel.querySelector("[data-tx]")?.textContent).toContain("Senden");
    unmount(b.c);
  });
});
