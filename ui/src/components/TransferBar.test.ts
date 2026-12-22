import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({
  abortTransfer: vi.fn(() => Promise.resolve()),
  revealFile: vi.fn(() => Promise.resolve()),
  discardPartial: vi.fn(() => Promise.resolve()),
}));

import TransferBar from "./TransferBar.svelte";
import { abortTransfer, discardPartial, revealFile, type TransferInfo } from "../lib/api";
import { setLang } from "../lib/i18n";
import { applyEvent, lastError, resetTerminal, transfers } from "../lib/stores";

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

const x = (p: Partial<TransferInfo> = {}): TransferInfo => ({
  protocol: "autobin",
  direction: "rx",
  name: "bild.png",
  path: "D:/dl/bild.png",
  size: 4096,
  done: 0,
  state: "waiting",
  crc_ok: null,
  message: null,
  resumable: false,
  ...p,
});

const sel = (t: HTMLElement, id: string) => t.querySelector(`[data-testid="${id}"]`) as HTMLElement | null;

function einhaengen() {
  const target = document.body.appendChild(document.createElement("div"));
  const app = mount(TransferBar, { target, props: { id: 5 } });
  flushSync();
  return { target, app };
}

describe("TransferBar", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(abortTransfer).mockClear();
    vi.mocked(revealFile).mockClear();
    vi.mocked(discardPartial).mockReset().mockResolvedValue(undefined);
    lastError.set(null);
  });

  it("ohne Übertragung unsichtbar", () => {
    const { target, app } = einhaengen();
    expect(sel(target, "xfer-bar")).toBeNull();
    unmount(app);
  });

  it("zeigt Fortschritt und bricht ab", async () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "running", done: 1024 }) });
    await warten();
    expect(sel(target, "xfer-bar")?.textContent).toContain("bild.png");
    expect(sel(target, "xfer-num")?.textContent).toBe("1,0 kB / 4,0 kB · 25 %");
    expect(target.querySelector('[role="progressbar"]')?.getAttribute("aria-valuenow")).toBe("25");
    expect(sel(target, "xfer-close")).toBeNull();
    (sel(target, "xfer-abort") as HTMLButtonElement).click();
    await warten();
    expect(abortTransfer).toHaveBeenCalledWith(5, "rx");
    unmount(app);
  });

  it("7plus-Teil: Fortschritt ohne Abbrechen-Knopf", async () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ protocol: "7plus", name: "MULTI.BIN (1/2)", path: "", state: "running", done: 1024 }) });
    await warten();
    expect(sel(target, "xfer-proto")?.textContent).toBe("7plus");
    expect(sel(target, "xfer-num")?.textContent).toBe("1,0 kB / 4,0 kB · 25 %");
    expect(sel(target, "xfer-abort")).toBeNull();
    unmount(app);
  });

  it("Ende Empfang: Ergebnis, Ordner öffnen, Schließen", async () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "done", done: 4096, crc_ok: true }) });
    await warten();
    expect(sel(target, "xfer-abort")).toBeNull();
    expect(sel(target, "xfer-state")?.textContent).toContain("Prüfsumme richtig");
    expect(sel(target, "xfer-state")?.getAttribute("aria-live")).toBe("polite");
    // ohne gemessene Datenphase nur die Größe
    expect(sel(target, "xfer-summary")?.textContent).toBe("4,0 kB");
    (sel(target, "xfer-folder") as HTMLButtonElement).click();
    expect(revealFile).toHaveBeenCalledWith("D:/dl/bild.png");
    (sel(target, "xfer-close") as HTMLButtonElement).click();
    await warten();
    expect(get(transfers)[5]).toBeUndefined();
    expect(sel(target, "xfer-bar")).toBeNull();
    unmount(app);
  });

  it("zeigt die Geschwindigkeit ab einer Sekunde Messdauer, am Ende eine Zusammenfassung", async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date(2026, 10, 26, 12, 0, 0));
      const { target, app } = einhaengen();
      applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "waiting" }) });
      applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "running", done: 256 }) });
      await warten();
      expect(sel(target, "xfer-rate")).toBeNull();
      vi.setSystemTime(new Date(2026, 10, 26, 12, 0, 2));
      // 2048 Bytes in 2 s = 1 kB/s = 8192 bit/s
      applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "running", done: 256 + 2048 }) });
      await warten();
      expect(sel(target, "xfer-rate-val")?.textContent).toBe("1,0 kB/s");
      // Hinweis als eigenes Element (bleibt beim Aktualisieren stehen, kein title).
      expect(sel(target, "xfer-rate-tip")?.textContent).toBe("Geschwindigkeit: 8.192 bit/s");
      expect(sel(target, "xfer-rate")?.hasAttribute("title")).toBe(false);
      vi.setSystemTime(new Date(2026, 10, 26, 12, 0, 4));
      applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "done", done: 4096, crc_ok: true }) });
      await warten();
      // Zusammenfassung statt Balken, Zähler und Geschwindigkeit: (4096 − 256) Bytes in 4 s = 960 B/s
      expect(sel(target, "xfer-summary")?.textContent).toBe("4,0 kB in 4 s · Ø 960 B/s");
      expect(sel(target, "xfer-num")).toBeNull();
      expect(sel(target, "xfer-rate")).toBeNull();
      expect(target.querySelector('[role="progressbar"]')).toBeNull();
      // Neue Übertragung beginnt ohne alte Messung.
      applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "waiting" }) });
      await warten();
      expect(sel(target, "xfer-rate")).toBeNull();
      unmount(app);
    } finally {
      vi.useRealTimers();
    }
  });

  it("CRC-Fehler und Fehlschlag als Warnung; Senden ohne Ordner-Knopf", async () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "done", crc_ok: false }) });
    await warten();
    expect(sel(target, "xfer-state")?.textContent).toContain("CRC-Fehler");
    expect(sel(target, "xfer-bar")?.classList.contains("bad")).toBe(true);
    applyEvent({ type: "Transfer", id: 5, transfer: x({ direction: "tx", state: "failed", message: "Gegenstelle lehnt ab (#NO#)" }) });
    await warten();
    expect(sel(target, "xfer-state")?.textContent).toBe("Fehlgeschlagen: Gegenstelle lehnt ab (#NO#)");
    // Fehlschlag behält Balken und Zähler (wie weit es kam), keine Zusammenfassung.
    expect(sel(target, "xfer-num")).not.toBeNull();
    expect(sel(target, "xfer-summary")).toBeNull();
    expect(sel(target, "xfer-folder")).toBeNull();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ direction: "tx", state: "done", done: 4096 }) });
    await warten();
    expect(sel(target, "xfer-state")?.textContent).toBe("Gesendet");
    expect(sel(target, "xfer-folder")).toBeNull();
    unmount(app);
  });

  it("zeigt das Verfahren", async () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ protocol: "didadit", state: "running", done: 1024 }) });
    await warten();
    expect(sel(target, "xfer-proto")?.textContent).toBe("DIDADIT");
    applyEvent({ type: "Transfer", id: 5, transfer: x({ protocol: "autobin", state: "running", done: 1024 }) });
    await warten();
    expect(sel(target, "xfer-proto")?.textContent).toBe("AutoBIN");
    unmount(app);
  });

  it("Teildatei nach Fehlschlag: Hinweis und Verwerfen blendet die Leiste aus", async () => {
    const { target, app } = einhaengen();
    applyEvent({
      type: "Transfer",
      id: 5,
      transfer: x({ protocol: "yapp", state: "failed", done: 1024, message: "Verbindung getrennt", resumable: true }),
    });
    await warten();
    expect(sel(target, "xfer-resumable")?.textContent).toContain("Beim nächsten Empfang derselben Datei wird fortgesetzt.");
    const k = sel(target, "xfer-discard") as HTMLButtonElement;
    expect(k.textContent).toBe("Teildatei verwerfen");
    k.click();
    await warten();
    expect(discardPartial).toHaveBeenCalledWith("D:/dl/bild.png");
    expect(get(transfers)[5]).toBeUndefined();
    expect(sel(target, "xfer-bar")).toBeNull();
    unmount(app);
  });

  it("Verwerfen schlägt fehl: Leiste bleibt, Fehler gemeldet", async () => {
    vi.mocked(discardPartial).mockRejectedValueOnce("nicht löschbar");
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ protocol: "didadit", state: "aborted", resumable: true }) });
    await warten();
    (sel(target, "xfer-discard") as HTMLButtonElement).click();
    await warten();
    expect(get(lastError)).toContain("nicht löschbar");
    expect(sel(target, "xfer-bar")).not.toBeNull();
    unmount(app);
  });

  it("ohne Teildatei bzw. beim Senden kein Verwerfen", async () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ state: "failed", message: "x" }) });
    await warten();
    expect(sel(target, "xfer-discard")).toBeNull();
    expect(sel(target, "xfer-resumable")).toBeNull();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ direction: "tx", protocol: "yapp", state: "failed", message: "x", resumable: true }) });
    await warten();
    expect(sel(target, "xfer-discard")).toBeNull();
    applyEvent({ type: "Transfer", id: 5, transfer: x({ protocol: "yapp", state: "running", resumable: true }) });
    await warten();
    expect(sel(target, "xfer-discard")).toBeNull();
    unmount(app);
  });
});

describe("TransferBar: gleichzeitig Senden und Empfangen (hamterm)", () => {
  const h = (p: Partial<TransferInfo>) => x({ protocol: "hamterm", state: "running", size: 100, ...p });

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(abortTransfer).mockClear();
    lastError.set(null);
  });

  const bars = (t: HTMLElement) => [...t.querySelectorAll<HTMLElement>('[data-testid="xfer-bar"]')];

  it("zwei Leisten, keine überschreibt die andere; je Leiste ein Abbrechen", () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "tx", name: "hin.bin", done: 10 }) });
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "rx", name: "her.bin", done: 20 }) });
    flushSync();
    expect(bars(target)).toHaveLength(2);
    expect(bars(target).map((b) => b.querySelector(".xb-name")?.textContent)).toEqual(["hin.bin", "her.bin"]);
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "tx", name: "hin.bin", done: 50 }) });
    flushSync();
    expect(bars(target)).toHaveLength(2);
    expect(bars(target)[0].textContent).toContain("50 %");
    expect(bars(target)[1].textContent).toContain("20 %");
    expect(target.querySelectorAll('[data-testid="xfer-abort"]')).toHaveLength(2);
    unmount(app);
  });

  it("Abbrechen jeder Leiste nennt ihre Richtung", async () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "tx", name: "hin.bin" }) });
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "rx", name: "her.bin" }) });
    flushSync();
    const knoepfe = [...target.querySelectorAll<HTMLButtonElement>('[data-testid="xfer-abort"]')];
    knoepfe[1].click();
    await warten();
    expect(abortTransfer).toHaveBeenLastCalledWith(5, "rx");
    knoepfe[0].click();
    await warten();
    expect(abortTransfer).toHaveBeenLastCalledWith(5, "tx");
    expect(abortTransfer).toHaveBeenCalledTimes(2);
    unmount(app);
  });

  it("beendete Leiste lässt sich schließen, die laufende bleibt", () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "tx", name: "hin.bin" }) });
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "rx", name: "her.bin" }) });
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "tx", name: "hin.bin", state: "done", done: 100 }) });
    flushSync();
    (sel(target, "xfer-close") as HTMLButtonElement).click();
    flushSync();
    expect(bars(target)).toHaveLength(1);
    expect(bars(target)[0].textContent).toContain("her.bin");
    expect(sel(target, "xfer-abort")).not.toBeNull();
    unmount(app);
  });

  it("neue Übertragung nach Ende ersetzt den ersten Platz", () => {
    const { target, app } = einhaengen();
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "tx", name: "alt.bin", state: "done", done: 100 }) });
    applyEvent({ type: "Transfer", id: 5, transfer: h({ direction: "rx", name: "neu.bin" }) });
    flushSync();
    expect(bars(target)).toHaveLength(1);
    expect(bars(target)[0].textContent).toContain("neu.bin");
    unmount(app);
  });
});
