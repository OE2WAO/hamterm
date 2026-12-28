import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";

vi.mock("./api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  updateStatus: vi.fn(),
  updateCheck: vi.fn(),
  updateAck: vi.fn(),
  updateSkip: vi.fn(),
}));

import { saveSettings, updateAck, updateCheck, updateStatus as laden, type Settings, type UpdateStatus } from "./api";
import { loadSettings, settings } from "./stores";
import { CHECK_TICK_MS, FIRST_CHECK_MS, noteBlocks, setUpdates, startUpdates, updateStatus } from "./update";

const stand = (o: Partial<UpdateStatus> = {}): UpdateStatus => ({ acknowledged: true, last_ok_ms: null, newer: null, skipped: false, ...o });
const einst = (check?: boolean) => ({ calls: [], ports: [], ui: { theme: "system", lang: "de" }, ...(check === undefined ? {} : { update: { check } }) }) as unknown as Settings;
const los = () => vi.advanceTimersByTimeAsync(0);

describe("Updateprüfung", () => {
  let stop = () => {};
  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    updateStatus.set(null);
    loadSettings(einst());
    vi.mocked(laden).mockResolvedValue(stand());
    vi.mocked(updateCheck).mockResolvedValue(stand({ last_ok_ms: 1 }));
    vi.mocked(updateAck).mockResolvedValue(stand());
    vi.mocked(saveSettings).mockResolvedValue(undefined);
  });
  afterEach(() => {
    stop();
    vi.useRealTimers();
  });

  it("fragt kurz nach dem Start und dann stündlich, ob eine Abfrage fällig ist", async () => {
    stop = startUpdates();
    await los();
    expect(updateCheck).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(FIRST_CHECK_MS);
    expect(updateCheck).toHaveBeenCalledExactlyOnceWith(false);
    await vi.advanceTimersByTimeAsync(CHECK_TICK_MS);
    expect(updateCheck).toHaveBeenCalledTimes(2);
  });

  it("ohne beantworteten Hinweis oder ausgeschaltet keine Abfrage", async () => {
    vi.mocked(laden).mockResolvedValue(stand({ acknowledged: false }));
    stop = startUpdates();
    await vi.advanceTimersByTimeAsync(FIRST_CHECK_MS);
    updateStatus.set(stand());
    loadSettings(einst(false));
    await vi.advanceTimersByTimeAsync(CHECK_TICK_MS);
    expect(updateCheck).not.toHaveBeenCalled();
  });

  it("Einverstanden: sofort fragen; Ausschalten: speichern und nie fragen", async () => {
    updateStatus.set(stand({ acknowledged: false }));
    await setUpdates(true);
    expect(updateAck).toHaveBeenCalledTimes(1);
    expect(saveSettings).not.toHaveBeenCalled();
    expect(updateCheck).toHaveBeenCalledTimes(1);
    await setUpdates(false);
    expect(get(settings)?.update?.check).toBe(false);
    expect(saveSettings).toHaveBeenCalledTimes(1);
    expect(updateCheck).toHaveBeenCalledTimes(1);
  });

  it("Ausschalten nicht gespeichert: der Hinweis bleibt offen", async () => {
    vi.mocked(saveSettings).mockRejectedValueOnce("voll");
    updateStatus.set(stand({ acknowledged: false }));
    await setUpdates(false);
    expect(updateAck).not.toHaveBeenCalled();
    expect(get(updateStatus)?.acknowledged).toBe(false);
  });

  it("Release-Text wird zu Blöcken ohne Markdown-Zeichen", () => {
    expect(noteBlocks("### Neu\n\n- **Karte:** mit `x` und [Link](https://a.b)\nEnde <b>")).toEqual([
      { kind: "head", parts: [{ bold: false, text: "Neu" }] },
      { kind: "item", parts: [{ bold: true, text: "Karte:" }, { bold: false, text: " mit x und Link" }] },
      { kind: "text", parts: [{ bold: false, text: "Ende <b>" }] },
    ]);
  });
});
