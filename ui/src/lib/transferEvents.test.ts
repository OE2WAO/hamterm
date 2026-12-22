import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";
import type { TransferInfo } from "./api";
import { fill, setLang, t } from "./i18n";
import { applyEvent, closeSession, closeTransfer, resetTerminal, transcripts, transferSummary, transfers } from "./stores";

const offen = (id: number) =>
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote: "OE2XZR-8", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });

const info = (p: Partial<TransferInfo> = {}): TransferInfo => ({
  protocol: "autobin",
  direction: "tx",
  name: "log.txt.zip",
  path: "C:/x/log.txt",
  size: 2048,
  done: 0,
  state: "waiting",
  crc_ok: null,
  message: null,
  resumable: false,
  ...p,
});

const sys = (id: number) =>
  (get(transcripts)[id] ?? []).flatMap((e) => (e.k === "sys" ? [{ key: e.key, vars: e.vars, warn: e.warn }] : []));

describe("Übertragung und Kompression aus Ereignissen", () => {
  afterEach(() => {
    vi.useRealTimers();
  });
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    offen(1);
  });

  it("Senden: eine Startzeile, Fortschritt ohne Zeilen, Ende mit Zeile", () => {
    applyEvent({ type: "Transfer", id: 1, transfer: info() });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "running", done: 0 }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "running", done: 1024 }) });
    expect(get(transfers)[1].done).toBe(1024);
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "done", done: 2048 }) });
    const l = sys(1).filter((e) => e.key.startsWith("sys_xfer"));
    expect(l.map((e) => e.key)).toEqual(["sys_xfer_tx_start", "sys_xfer_tx_done_stats"]);
    expect(l[1].vars).toEqual({ name: "log.txt.zip", size: "2,0 kB", time: "< 1 s" });
    expect(l[0].vars).toEqual({ name: "log.txt.zip", size: "2,0 kB", protocol: "AutoBIN" });
    expect(get(transfers)[1].state).toBe("done");
  });

  it("Empfang: gespeichert unter, CRC-Fehler als Warnung", () => {
    const rx = info({ direction: "rx", name: "bild.png", path: "D:/dl/bild.png" });
    applyEvent({ type: "Transfer", id: 1, transfer: rx });
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, state: "done", done: 2048, crc_ok: true } });
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, state: "running" } });
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, state: "done", crc_ok: false } });
    const l = sys(1).filter((e) => e.key.startsWith("sys_xfer"));
    // Ohne Datenphase (gleich fertig) keine Bilanz; danach mit.
    expect(l.map((e) => e.key)).toEqual(["sys_xfer_rx_start", "sys_xfer_rx_done", "sys_xfer_rx_start", "sys_xfer_rx_done_crc_stats"]);
    expect(l[1].vars).toEqual({ path: "D:/dl/bild.png" });
    expect(l[3].warn).toBe(true);
  });

  it("Abschlusszeile nennt Menge, Dauer und mittlere Rate (alle Verfahren)", () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
    const rx = info({ protocol: "yapp", direction: "rx", name: "a.bin", path: "D:/dl/a.bin", size: 12_700 });
    applyEvent({ type: "Transfer", id: 1, transfer: rx });
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, state: "running", done: 0 } });
    vi.setSystemTime(1_000_000 + 112_000);
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, state: "done", done: 12_700, crc_ok: true } });
    const l = sys(1).filter((e) => e.key.startsWith("sys_xfer_rx_done"));
    expect(l).toEqual([{ key: "sys_xfer_rx_done_stats", vars: { path: "D:/dl/a.bin", size: "12,4 kB", time: "1 min 52 s (113 B/s)" }, warn: false }]);
    expect(fill(get(t)(l[0].key), l[0].vars)).toBe("Datei gespeichert unter D:/dl/a.bin – 12,4 kB in 1 min 52 s (113 B/s)");
  });

  it("transferSummary: Nutzbytes ab Beginn der Datenphase, unter 1 s ohne Rate", () => {
    expect(transferSummary({ t: 0, done: 100 }, 1124, 2000)).toEqual({ size: "1,0 kB", time: "2 s (512 B/s)" });
    expect(transferSummary({ t: 0, done: 0 }, 500, 999)).toEqual({ size: "500 B", time: "< 1 s" });
  });

  it("Fehler und Abbruch", () => {
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "failed", message: "Keine Antwort" }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "aborted" }) });
    const l = sys(1).filter((e) => e.key.startsWith("sys_xfer"));
    expect(l).toEqual([
      { key: "sys_xfer_failed", vars: { name: "log.txt.zip", message: "Keine Antwort" }, warn: true },
      { key: "sys_xfer_aborted", vars: { name: "log.txt.zip" }, warn: true },
    ]);
  });

  it("7plus-Empfang: Fortschritt in der Leiste, keine eigenen Systemzeilen", () => {
    const rx = info({ protocol: "7plus", direction: "rx", name: "MULTI.BIN (1/2)", path: "", size: 8556, state: "running" });
    applyEvent({ type: "Transfer", id: 1, transfer: rx });
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, done: 4000 } });
    expect(get(transfers)[1].done).toBe(4000);
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, state: "done", done: 8556 } });
    expect(get(transfers)[1].state).toBe("done");
    applyEvent({ type: "Transfer", id: 1, transfer: { ...rx, state: "failed", message: "Teil unvollständig" } });
    expect(sys(1).filter((e) => e.key.startsWith("sys_xfer"))).toEqual([]);
  });

  it("Schließen nur nach dem Ende; Tab schließen räumt auf", () => {
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "running" }) });
    closeTransfer(1);
    expect(get(transfers)[1]).toBeDefined();
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "done" }) });
    closeTransfer(1);
    expect(get(transfers)[1]).toBeUndefined();
    applyEvent({ type: "Transfer", id: 1, transfer: info({ state: "running" }) });
    closeSession(1);
    expect(get(transfers)[1]).toBeUndefined();
  });

  it("Kompression an/aus, auch von der Gegenstelle", () => {
    applyEvent({ type: "Compression", id: 1, on: true, by_peer: false });
    applyEvent({ type: "Compression", id: 1, on: false, by_peer: true });
    applyEvent({ type: "Compression", id: 1, on: true, by_peer: true });
    applyEvent({ type: "Compression", id: 1, on: false, by_peer: false });
    expect(sys(1).map((e) => e.key).filter((k) => k.startsWith("sys_comp"))).toEqual([
      "sys_comp_on",
      "sys_comp_off_peer",
      "sys_comp_on_peer",
      "sys_comp_off",
    ]);
  });

  it("Systemzeile nennt das Verfahren", () => {
    applyEvent({ type: "Transfer", id: 1, transfer: info({ protocol: "didadit" }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ protocol: "didadit", state: "aborted" }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ protocol: "yapp", direction: "rx", name: "a.bin" }) });
    const l = sys(1).filter((e) => e.key.endsWith("_start"));
    expect(l[0]).toMatchObject({ key: "sys_xfer_tx_start", vars: { protocol: "DIDADIT" } });
    expect(l[1]).toMatchObject({ key: "sys_xfer_rx_start", vars: { protocol: "YAPP" } });
  });

  it("7plus: Teil, vollständig und Fehler als Systemzeilen", () => {
    const teil = { name: "MULTI.BIN", part: 1, parts: 2, have: 1, complete: false, path: null, message: null };
    applyEvent({ type: "SevenPlus", id: 1, info: teil });
    applyEvent({ type: "SevenPlus", id: 1, info: { ...teil, part: 2, have: 2, complete: true, path: "D:/dl/multi.bin" } });
    applyEvent({ type: "SevenPlus", id: 1, info: { ...teil, have: 0, message: "Teil 1 doppelt" } });
    const l = sys(1).filter((e) => e.key.startsWith("sys_sevenplus"));
    expect(l).toEqual([
      { key: "sys_sevenplus_part", vars: { name: "MULTI.BIN", part: "1", parts: "2", have: "1" }, warn: false },
      { key: "sys_sevenplus_done", vars: { name: "MULTI.BIN", path: "D:/dl/multi.bin" }, warn: false },
      { key: "sys_sevenplus_error", vars: { name: "MULTI.BIN", message: "Teil 1 doppelt" }, warn: true },
    ]);
  });

  it("fertige Datei: Systemzeile merkt sich den Pfad zum Öffnen des Ordners", () => {
    applyEvent({ type: "SevenPlus", id: 1, info: { name: "M.BIN", part: 1, parts: 1, have: 1, complete: true, path: "D:/dl/m.bin", message: null } });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ direction: "rx", state: "done", path: "D:/dl/a.bin" }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ direction: "rx", state: "done", crc_ok: false, path: "D:/dl/b.bin" }) });
    applyEvent({ type: "Transfer", id: 1, transfer: info({ direction: "rx", state: "done", path: "" }) });
    const r = (get(transcripts)[1] ?? []).flatMap((e) => (e.k === "sys" && e.key.match(/_done/) ? [e.reveal] : []));
    expect(r).toEqual(["D:/dl/m.bin", "D:/dl/a.bin", "D:/dl/b.bin", undefined]);
  });

  it("7plus vollständig mit Hinweis ist kein Fehler", () => {
    const fertig = { name: "MULTI.BIN", part: 2, parts: 2, have: 2, complete: true, path: "D:/dl/multi.bin", message: "Satzordner nicht gelöscht: belegt" };
    applyEvent({ type: "SevenPlus", id: 1, info: fertig });
    expect(sys(1).filter((e) => e.key.startsWith("sys_sevenplus"))).toEqual([
      { key: "sys_sevenplus_done", vars: { name: "MULTI.BIN", path: "D:/dl/multi.bin" }, warn: false },
      { key: "sys_sevenplus_note", vars: { name: "MULTI.BIN", message: "Satzordner nicht gelöscht: belegt" }, warn: true },
    ]);
  });

  it("7plus-Fehler ohne lesbaren Kopf und für unbekannte Tabs", () => {
    applyEvent({ type: "SevenPlus", id: 1, info: { name: "", part: 0, parts: 0, have: 0, complete: false, path: null, message: "Kopf unlesbar" } });
    expect(sys(1).filter((e) => e.key.startsWith("sys_sevenplus"))).toEqual([
      { key: "sys_sevenplus_error", vars: { name: "7plus", message: "Kopf unlesbar" }, warn: true },
    ]);
    applyEvent({ type: "SevenPlus", id: 99, info: { name: "A.BIN", part: 1, parts: 1, have: 1, complete: true, path: "x", message: null } });
    expect(get(transcripts)[99]).toBeUndefined();
  });

  it("Texte der Systemzeilen (DE/EN)", () => {
    expect(fill(get(t)("sys_xfer_tx_start"), { name: "a", size: "1 B", protocol: "DIDADIT" })).toBe("Sende Datei a (1 B) per DIDADIT");
    expect(fill(get(t)("sys_sevenplus_part"), { name: "M.BIN", part: "1", parts: "2", have: "1" })).toBe(
      "7plus: M.BIN Teil 1/2 empfangen (1 von 2 Teilen)",
    );
    expect(fill(get(t)("sys_sevenplus_done"), { name: "M.BIN", path: "D:/x" })).toBe("7plus: M.BIN vollständig, gespeichert unter D:/x");
    expect(fill(get(t)("sys_sevenplus_note"), { name: "M.BIN", message: "m" })).toBe("7plus-Hinweis – M.BIN: m");
    setLang("en");
    expect(fill(get(t)("sys_xfer_rx_start"), { name: "a", size: "1 B", protocol: "YAPP" })).toBe("Receiving file a (1 B) via YAPP");
  });
});
