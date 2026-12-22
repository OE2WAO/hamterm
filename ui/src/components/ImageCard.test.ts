import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  stationInfo: vi.fn(() => Promise.reject("x")),
  revealFile: vi.fn(() => Promise.resolve()),
  partialImage: vi.fn((path: string) => Promise.resolve(`data:image/jpeg;base64,${++aufrufe}:${path}`)),
}));

let aufrufe = 0;

import TerminalPane from "./TerminalPane.svelte";
import { partialImage, revealFile, type TransferInfo } from "../lib/api";
import { setLang } from "../lib/i18n";
import { addCommand, applyEvent, resetTerminal, sessions, settings, transcripts } from "../lib/stores";

const PFAD = "C:/dl/foto.jpg";

const info = (p: Partial<TransferInfo> = {}): TransferInfo => ({
  protocol: "hamterm",
  direction: "rx",
  name: "foto.jpg",
  path: PFAD,
  size: 10_000,
  done: 0,
  state: "waiting",
  crc_ok: null,
  message: null,
  resumable: true,
  ...p,
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function oeffne(id = 1) {
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote: "OE2XZR-8", port: 4, via: [], incoming: false, ssid_auto: false, port_name: "AXUDP" });
  applyEvent({ type: "SessionState", id, state: "Connected", reason: null });
  return get(sessions).find((s) => s.id === id)!;
}

function einhaengen(session: unknown) {
  const target = document.createElement("div");
  document.body.appendChild(target);
  return { target, app: mount(TerminalPane, { target, props: { session } as never }) };
}

const ereignis = (p: Partial<TransferInfo>) => applyEvent({ type: "Transfer", id: 1, transfer: info(p) });

describe("Bildkarte beim Empfang", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [], ui: { theme: "system", lang: "de" } } as never);
    aufrufe = 0;
    vi.mocked(partialImage).mockClear();
    vi.mocked(revealFile).mockClear();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("erscheint bei hamterm-Empfang foto.jpg, lädt gedrosselt und am Ende aus der Datei", async () => {
    const { target, app } = einhaengen(oeffne());
    ereignis({ state: "waiting" });
    await warten();
    const karte = () => target.querySelector("[data-testid=image-card]") as HTMLElement | null;
    expect(karte()).not.toBeNull();
    expect(karte()!.textContent).toContain("foto.jpg");
    // Noch keine Daten: kein Laden.
    expect(partialImage).not.toHaveBeenCalled();

    ereignis({ state: "running", done: 1_000 });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(1);
    expect(partialImage).toHaveBeenLastCalledWith(PFAD);
    expect(karte()!.textContent).toContain("10 %");
    const bild = () => karte()!.querySelector("img") as HTMLImageElement | null;
    expect(bild()?.getAttribute("src")).toBe(`data:image/jpeg;base64,1:${PFAD}`);

    // Weitere Fortschritte innerhalb von 2 s: kein weiterer Aufruf.
    vi.advanceTimersByTime(500);
    ereignis({ state: "running", done: 2_000 });
    await warten();
    vi.advanceTimersByTime(500);
    ereignis({ state: "running", done: 3_000 });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(1);
    expect(karte()!.textContent).toContain("30 %");
    // Nach 2 s ab dem letzten Laden: genau ein Nachladen.
    vi.advanceTimersByTime(1_000);
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(2);
    vi.advanceTimersByTime(5_000);
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(2);

    // Fertig: sofort einmal aus der fertigen Datei (Name kann sich geändert haben).
    ereignis({ state: "done", done: 10_000, crc_ok: true, path: "C:/dl/foto (2).jpg", name: "foto (2).jpg", resumable: false });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(3);
    expect(partialImage).toHaveBeenLastCalledWith("C:/dl/foto (2).jpg");
    vi.advanceTimersByTime(10_000);
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(3);
    expect(target.querySelectorAll("[data-testid=image-card]").length).toBe(1);

    // Klick zeigt die Datei im Ordner.
    karte()!.click();
    expect(revealFile).toHaveBeenCalledWith("C:/dl/foto (2).jpg");
    unmount(app);
  });

  it("behält bei Ladefehler das letzte gute Bild", async () => {
    const { target, app } = einhaengen(oeffne());
    ereignis({ state: "running", done: 1_000 });
    await warten();
    const bild = () => target.querySelector("[data-testid=image-card] img") as HTMLImageElement;
    const gut = `data:image/jpeg;base64,1:${PFAD}`;
    expect(bild().getAttribute("src")).toBe(gut);
    bild().dispatchEvent(new Event("load"));
    await warten();
    // Nächstes Bild ist kaputt: zurück zum letzten guten.
    vi.advanceTimersByTime(2_000);
    ereignis({ state: "running", done: 4_000 });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(2);
    expect(bild().getAttribute("src")).toBe(`data:image/jpeg;base64,2:${PFAD}`);
    bild().dispatchEvent(new Event("error"));
    await warten();
    expect(bild().getAttribute("src")).toBe(gut);
    // Aufruf scheitert: Bild bleibt.
    vi.mocked(partialImage).mockImplementationOnce(() => Promise.reject("weg"));
    vi.advanceTimersByTime(2_000);
    ereignis({ state: "running", done: 6_000 });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(3);
    expect(bild().getAttribute("src")).toBe(gut);
    unmount(app);
  });

  it("Neuaufbau (Tabwechsel) lädt nicht vor Ablauf der 2 s und zeigt das letzte gute Bild", async () => {
    const s = oeffne();
    let { target, app } = einhaengen(s);
    ereignis({ state: "running", done: 1_000 });
    await warten();
    const bild = () => target.querySelector("[data-testid=image-card] img") as HTMLImageElement | null;
    bild()!.dispatchEvent(new Event("load"));
    unmount(app);
    ({ target, app } = einhaengen(s));
    await warten();
    expect(bild()?.getAttribute("src")).toBe(`data:image/jpeg;base64,1:${PFAD}`);
    ereignis({ state: "running", done: 2_000 });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(2_000);
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(2);
    unmount(app);
  });

  it("bleibt dieselbe Karte, wenn der Verlauf über das Limit wächst", async () => {
    settings.set({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [1], ports: [] }] }], ports: [], ui: { theme: "system", lang: "de" }, terminal: { max_entries: 100 } } as never);
    const { target, app } = einhaengen(oeffne());
    for (let i = 0; i < 60; i++) addCommand(1, `vor ${i}`);
    ereignis({ state: "running", done: 1_000 });
    await warten();
    const bild = () => target.querySelector("[data-testid=image-card] img") as HTMLImageElement | null;
    const erstes = `data:image/jpeg;base64,1:${PFAD}`;
    expect(bild()?.getAttribute("src")).toBe(erstes);
    bild()!.dispatchEvent(new Event("load"));
    // Jede neue Zeile verschiebt den Verlauf vorne (Limit erreicht).
    for (let i = 0; i < 40; i++) {
      addCommand(1, `nach ${i}`);
      await warten();
    }
    expect((get(transcripts)[1] ?? []).length).toBe(100);
    expect(target.querySelectorAll("[data-testid=image-card]").length).toBe(1);
    expect(partialImage).toHaveBeenCalledTimes(1);
    expect(bild()?.getAttribute("src")).toBe(erstes);
    // Drosselung gilt weiter, das fertige Bild wird geladen.
    ereignis({ state: "running", done: 2_000 });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(1);
    ereignis({ state: "done", done: 10_000, crc_ok: true, resumable: false });
    await warten();
    expect(partialImage).toHaveBeenCalledTimes(2);
    expect(bild()?.getAttribute("src")).toBe(`data:image/jpeg;base64,2:${PFAD}`);
    unmount(app);
  });

  it("nur bei hamterm-Empfang von JPEG; unvollständiges Bild in der Systemzeile", async () => {
    const { target, app } = einhaengen(oeffne());
    applyEvent({ type: "Transfer", id: 1, transfer: info({ name: "foto.png", path: "C:/dl/foto.png", state: "running", done: 10 }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ name: "foto.png", path: "C:/dl/foto.png", state: "failed", done: 10 }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ protocol: "yapp", state: "running", done: 10 }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ protocol: "yapp", state: "failed", done: 10 }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ direction: "tx", state: "running", done: 10 }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ direction: "tx", state: "aborted", done: 10 }) });
    await warten();
    expect(target.querySelector("[data-testid=image-card]")).toBeNull();

    ereignis({ state: "running", done: 3_000 });
    ereignis({ state: "aborted", done: 3_000, incomplete: "C:/dl/foto (unvollständig).jpg" });
    await warten();
    const sys = (get(transcripts)[1] ?? []).filter((e) => e.k === "sys" && e.key === "sys_xfer_rx_incomplete");
    expect(sys.length).toBe(1);
    expect(target.textContent).toContain("Unvollständiges Bild gespeichert unter C:/dl/foto (unvollständig).jpg");
    // Klick auf die Karte zeigt das unvollständige Bild.
    (target.querySelector("[data-testid=image-card]") as HTMLElement).click();
    expect(revealFile).toHaveBeenCalledWith("C:/dl/foto (unvollständig).jpg");
    unmount(app);
  });
});
