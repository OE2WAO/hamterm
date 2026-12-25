import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";

vi.mock("../lib/api", () => ({
  send: vi.fn(() => Promise.resolve(1)),
  sendFile: vi.fn(() => Promise.resolve()),
  abortTransfer: vi.fn(() => Promise.resolve()),
  revealFile: vi.fn(() => Promise.resolve()),
  fileInfo: vi.fn(),
  prepareImage: vi.fn(),
  savePastedImage: vi.fn(),
  pasteClipboardImage: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
// Ablegen per Ziehen: den Handler des Fensters abfangen.
let dropHandler: ((e: { payload: { type: string; paths?: string[] } }) => void) | null = null;
const unlisten = vi.fn();
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: (h: typeof dropHandler) => {
      dropHandler = h;
      return Promise.resolve(unlisten);
    },
  }),
}));

import TransferDialog from "./TransferDialog.svelte";
import Composer from "./Composer.svelte";
import { open } from "@tauri-apps/plugin-dialog";
import { fileInfo, pasteClipboardImage, prepareImage, savePastedImage, sendFile, type TransferInfo } from "../lib/api";
import { setLang } from "../lib/i18n";
import { applyEvent, resetTerminal, settings, type Session } from "../lib/stores";

const sitzung = (state: Session["state"] = "Connected"): Session => ({
  id: 3,
  local: "OE2WAO",
  remote: "OE2XZR-8",
  port: 1,
  via: [],
  incoming: false,
  ssidAuto: false,
  state,
  reason: null,
  stats: null,
  since: null,
  hops: [],
  peer: null,
  peerBusy: false,
  hamterm: null,
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function einhaengen(s: Session = sitzung(), onclose = vi.fn()) {
  const target = document.body.appendChild(document.createElement("div"));
  const app = mount(TransferDialog, { target, props: { session: s, onclose } });
  flushSync();
  return { target, app, onclose };
}

const knopf = (t: HTMLElement) => t.querySelector('[data-testid="xf-send"]') as HTMLButtonElement;
const gewaehlt = (t: HTMLElement) => (t.querySelector('input[name="xf-comp"]:checked') as HTMLInputElement | null)?.value;
const verfahren = (t: HTMLElement) => (t.querySelector('input[name="xf-proto"]:checked') as HTMLInputElement | null)?.value;
const komp = (t: HTMLElement) => [...t.querySelectorAll<HTMLInputElement>('input[name="xf-comp"]')].map((i) => i.value);
const hinweis = (t: HTMLElement) => t.querySelector('[data-testid="xf-hint"]')?.textContent ?? "";

async function datei(t: HTMLElement, name: string, size = 3000, suggest_zip = true) {
  vi.mocked(open).mockResolvedValueOnce(`C:/daten/${name}`);
  vi.mocked(fileInfo).mockResolvedValueOnce({ name, size, suggest_zip });
  (t.querySelector('[data-testid="xf-choose"]') as HTMLButtonElement).click();
  await warten();
}

describe("TransferDialog", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(open).mockReset();
    vi.mocked(fileInfo).mockReset();
    vi.mocked(sendFile).mockReset().mockResolvedValue(undefined);
  });

  it("ohne Datei gesperrt; Textdatei schlägt ZIP vor, zeigt Name und Größe", async () => {
    const { target, app } = einhaengen();
    expect(knopf(target).disabled).toBe(true);
    expect(target.textContent).toContain("AutoBIN");
    expect(target.textContent).toContain("S OE2WAO Titel");
    await datei(target, "log.txt", 3072);
    expect(gewaehlt(target)).toBe("zip");
    expect(target.textContent).toContain("log.txt");
    expect(target.textContent).toContain("3,0 kB");
    expect(knopf(target).disabled).toBe(false);
    unmount(app);
  });

  it("Datei über 10 MB: Hinweis, Übertragen gesperrt; genau 10 MB geht", async () => {
    const { target, app } = einhaengen();
    await datei(target, "gross.bin", 10 * 1024 * 1024 + 1);
    expect(target.querySelector('[data-testid="xf-too-big"]')?.textContent).toContain("größer als 10,0 MB");
    expect(knopf(target).disabled).toBe(true);
    await datei(target, "genau.bin", 10 * 1024 * 1024);
    expect(target.querySelector('[data-testid="xf-too-big"]')).toBeNull();
    expect(knopf(target).disabled).toBe(false);
    unmount(app);
  });

  it("schon gepackte Datei schlägt Keine vor (Vorschlag aus file_info)", async () => {
    const { target, app } = einhaengen();
    await datei(target, "foto.jpg", 3000, false);
    expect(gewaehlt(target)).toBe("none");
    unmount(app);
  });

  it("sendet mit der gewählten Kompression und schließt", async () => {
    const { target, app, onclose } = einhaengen();
    await datei(target, "log.txt");
    (target.querySelector('input[value="huffman"]') as HTMLInputElement).click();
    await warten();
    knopf(target).click();
    await warten();
    expect(sendFile).toHaveBeenCalledWith(3, "C:/daten/log.txt", "huffman", "autobin");
    expect(onclose).toHaveBeenCalled();
    unmount(app);
  });

  it("Verfahren: AutoBIN vorgewählt, DIDADIT ohne //COMP, Hinweis wechselt", async () => {
    const { target, app } = einhaengen();
    const werte = [...target.querySelectorAll<HTMLInputElement>('input[name="xf-proto"]')].map((i) => i.value);
    expect(werte).toEqual(["hamterm", "autobin", "didadit", "yapp"]);
    expect(verfahren(target)).toBe("autobin");
    expect(target.textContent).toContain("DIDADIT");
    expect(target.textContent).toContain("YAPP");
    expect(hinweis(target)).toContain("S OE2WAO Titel");
    await datei(target, "log.txt");
    (target.querySelector('input[value="huffman"]') as HTMLInputElement).click();
    await warten();
    expect(gewaehlt(target)).toBe("huffman");
    (target.querySelector('input[value="didadit"]') as HTMLInputElement).click();
    await warten();
    expect(komp(target)).toEqual(["none", "zip"]);
    // //COMP gab es hier nicht: zurück auf den Vorschlag.
    expect(gewaehlt(target)).toBe("zip");
    expect(hinweis(target)).toContain("ALTER BINMODE DIDADIT");
    (target.querySelector('input[value="yapp"]') as HTMLInputElement).click();
    await warten();
    expect(komp(target)).toEqual(["none", "zip", "huffman"]);
    expect(gewaehlt(target)).toBe("zip");
    expect(hinweis(target)).toContain("FS YPUT");
    unmount(app);
  });

  it("DIDADIT bei gepackter Datei: //COMP fällt auf Keine zurück", async () => {
    const { target, app } = einhaengen();
    await datei(target, "foto.jpg", 3000, false);
    (target.querySelector('input[value="huffman"]') as HTMLInputElement).click();
    await warten();
    (target.querySelector('input[value="didadit"]') as HTMLInputElement).click();
    await warten();
    expect(gewaehlt(target)).toBe("none");
    unmount(app);
  });

  it("sendet mit dem gewählten Verfahren", async () => {
    const { target, app, onclose } = einhaengen();
    await datei(target, "log.txt");
    (target.querySelector('input[value="yapp"]') as HTMLInputElement).click();
    await warten();
    knopf(target).click();
    await warten();
    expect(sendFile).toHaveBeenCalledWith(3, "C:/daten/log.txt", "zip", "yapp");
    expect(onclose).toHaveBeenCalled();
    unmount(app);
  });

  it("Fehler von send_file erscheint im Dialog, der offen bleibt", async () => {
    vi.mocked(sendFile).mockRejectedValueOnce("Die Datei ist leer");
    const { target, app, onclose } = einhaengen();
    await datei(target, "leer.txt", 0);
    knopf(target).click();
    await warten();
    expect(target.querySelector('[role="alert"]')?.textContent).toContain("Die Datei ist leer");
    expect(onclose).not.toHaveBeenCalled();
    unmount(app);
  });

  it("Abbruch im Dateidialog lässt alles leer", async () => {
    vi.mocked(open).mockResolvedValueOnce(null);
    const { target, app } = einhaengen();
    (target.querySelector('[data-testid="xf-choose"]') as HTMLButtonElement).click();
    await warten();
    expect(fileInfo).not.toHaveBeenCalled();
    expect(knopf(target).disabled).toBe(true);
    unmount(app);
  });

  it("gesperrt ohne Verbindung", async () => {
    const { target, app } = einhaengen(sitzung("Disconnected"));
    await datei(target, "log.txt");
    expect(knopf(target).disabled).toBe(true);
    expect(target.querySelector('[data-testid="xf-state"]')?.textContent).toContain("Nicht verbunden");
    unmount(app);
  });

  it("gesperrt, solange im Tab eine Übertragung läuft", async () => {
    const x: TransferInfo = {
      protocol: "autobin",
      direction: "rx",
      name: "a.bin",
      path: "",
      size: 10,
      done: 0,
      state: "running",
      crc_ok: null,
      message: null,
      resumable: false,
    };
    applyEvent({ type: "Transfer", id: 3, transfer: x });
    const { target, app } = einhaengen();
    await datei(target, "log.txt");
    expect(knopf(target).disabled).toBe(true);
    applyEvent({ type: "Transfer", id: 3, transfer: { ...x, state: "done" } });
    await warten();
    expect(knopf(target).disabled).toBe(false);
    unmount(app);
  });

  it("Esc schließt", async () => {
    const { target, app, onclose } = einhaengen();
    target.querySelector(".modal")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(onclose).toHaveBeenCalled();
    unmount(app);
  });

  it("Knopf im Eingabebereich öffnet den Dialog", async () => {
    const target = document.body.appendChild(document.createElement("div"));
    const app = mount(Composer, { target, props: { session: sitzung() } });
    flushSync();
    expect(document.querySelector(".xfer-dialog")).toBeNull();
    (target.querySelector('[data-testid="xfer-open"]') as HTMLButtonElement).click();
    await warten();
    expect(document.querySelector(".xfer-dialog")).not.toBeNull();
    unmount(app);
  });
});

describe("TransferDialog im hamterm-Modus", () => {
  const hmInfo = (state: "off" | "offered" | "active") => ({
    state,
    protocol: 1,
    peer_version: "0.6.0",
    peer_caps: "H",
    reason: null,
    stats: { blocks_tx: 0, blocks_rx: 0, payload_tx: 0, payload_rx: 0, wire_tx: 0, wire_rx: 0, chat_raw_tx: 0, chat_sent_tx: 0, chat_raw_rx: 0, chat_sent_rx: 0 },
    dict: null,
  });

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(open).mockReset();
    vi.mocked(fileInfo).mockReset();
    vi.mocked(sendFile).mockReset().mockResolvedValue(undefined);
  });

  it("aktiv: hamterm vorausgewählt, alte Verfahren gesperrt, Kompression nur Keine, Senden mit hamterm", async () => {
    const { target, app } = einhaengen({ ...sitzung(), hamterm: hmInfo("active") });
    const alle = [...target.querySelectorAll<HTMLInputElement>('input[name="xf-proto"]')];
    expect(alle.map((i) => i.value)).toEqual(["hamterm", "autobin", "didadit", "yapp"]);
    expect(alle.filter((i) => !i.disabled).map((i) => i.value)).toEqual(["hamterm"]);
    expect(target.querySelector('[data-testid="xf-lock-autobin"]')?.textContent).toContain("gesperrt");
    expect(verfahren(target)).toBe("hamterm");
    expect(komp(target)).toEqual(["none"]);
    await datei(target, "log.txt", 3072);
    expect(gewaehlt(target)).toBe("none");
    knopf(target).click();
    await warten();
    expect(sendFile).toHaveBeenCalledWith(3, "C:/daten/log.txt", "none", "hamterm");
    unmount(app);
  });

  it("aktiv: laufender Empfang sperrt das Senden nicht, laufende Sendung schon", async () => {
    applyEvent({ type: "SessionOpened", id: 3, local: "OE2WAO", remote: "OE2XZR-8", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });
    const x = (direction: "rx" | "tx"): TransferInfo => ({
      protocol: "hamterm", direction, name: "a.bin", path: "", size: 10, done: 1, state: "running", crc_ok: null, message: null, resumable: false,
    });
    applyEvent({ type: "Hamterm", id: 3, info: hmInfo("active") });
    applyEvent({ type: "Transfer", id: 3, transfer: x("rx") });
    const { target, app } = einhaengen({ ...sitzung(), hamterm: hmInfo("active") });
    await datei(target, "log.txt", 3072);
    expect(knopf(target).disabled).toBe(false);
    unmount(app);
    applyEvent({ type: "Transfer", id: 3, transfer: x("tx") });
    const e2 = einhaengen({ ...sitzung(), hamterm: hmInfo("active") });
    await datei(e2.target, "log.txt", 3072);
    expect(knopf(e2.target).disabled).toBe(true);
    unmount(e2.app);
  });

  it("ohne aktiven Modus ist hamterm sichtbar, aber gesperrt, mit Grund", () => {
    for (const [h, grund] of [
      [null, "-H"],
      [hmInfo("off"), "-H"],
      [hmInfo("offered"), "ausgehandelt"],
    ] as const) {
      const { target, app } = einhaengen({ ...sitzung(), hamterm: h });
      const alle = [...target.querySelectorAll<HTMLInputElement>('input[name="xf-proto"]')];
      expect(alle.map((i) => i.value)).toEqual(["hamterm", "autobin", "didadit", "yapp"]);
      expect(alle.filter((i) => i.disabled).map((i) => i.value)).toEqual(["hamterm"]);
      expect(verfahren(target)).toBe("autobin");
      expect(target.querySelector('[data-testid="xf-lock-hamterm"]')?.textContent).toContain(grund);
      unmount(app);
      document.body.innerHTML = "";
    }
  });
});

describe("TransferDialog mit Bild", () => {
  const bild = (t: HTMLElement) => t.querySelector('[data-testid="xf-image"]');
  const est = (t: HTMLElement) => t.querySelector('[data-testid="xf-img-est"]')?.textContent ?? "";
  const radio = (t: HTMLElement, name: string) => t.querySelector(`input[name="${name}"]:checked`) as HTMLInputElement | null;

  async function bildDatei(t: HTMLElement, name = "foto.jpg") {
    await datei(t, name, 500000, false);
    await vi.advanceTimersByTimeAsync(300);
    await warten();
  }

  beforeEach(() => {
    vi.useFakeTimers();
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(open).mockReset();
    vi.mocked(fileInfo).mockReset();
    vi.mocked(sendFile).mockReset().mockResolvedValue(undefined);
    vi.mocked(prepareImage)
      .mockReset()
      .mockResolvedValue({ path: "C:/tmp/foto-640.jpg", bytes: 12288, width: 640, height: 480 });
  });
  afterEach(() => vi.useRealTimers());

  it("Bild zeigt den Abschnitt mit Vorgabe 640 / Mittel und ruft prepareImage entprellt auf", async () => {
    const { target, app } = einhaengen();
    await datei(target, "foto.jpg", 500000, false);
    expect(bild(target)).not.toBeNull();
    expect(radio(target, "xf-img-size")?.value).toBe("640");
    expect(radio(target, "xf-img-q")?.value).toBe("60");
    await vi.advanceTimersByTimeAsync(299);
    expect(prepareImage).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    await warten();
    expect(prepareImage).toHaveBeenCalledWith("C:/daten/foto.jpg", 640, 60);
    unmount(app);
  });

  it("Nicht-Bild zeigt keinen Abschnitt", async () => {
    const { target, app } = einhaengen();
    await datei(target, "log.txt");
    await vi.advanceTimersByTimeAsync(400);
    expect(bild(target)).toBeNull();
    expect(prepareImage).not.toHaveBeenCalled();
    unmount(app);
  });

  it("Wechsel auf 320 ruft prepareImage(path, 320, 60); Anzeige ca. 12 KB, ca. 2 Min. bei 105 B/s", async () => {
    const { target, app } = einhaengen();
    await bildDatei(target);
    expect(est(target)).toContain("ca. 12 KB, ca. 2 Min.");
    expect(target.textContent).toContain("(geschätzt bei 1200 Baud)");
    (target.querySelector('input[name="xf-img-size"][value="320"]') as HTMLInputElement).click();
    await vi.advanceTimersByTimeAsync(300);
    await warten();
    expect(prepareImage).toHaveBeenLastCalledWith("C:/daten/foto.jpg", 320, 60);
    unmount(app);
  });

  it("orig übergibt null als Kantenlänge, Qualität 80 wird weitergegeben", async () => {
    const { target, app } = einhaengen();
    await bildDatei(target);
    (target.querySelector('input[name="xf-img-size"][value="orig"]') as HTMLInputElement).click();
    (target.querySelector('input[name="xf-img-q"][value="80"]') as HTMLInputElement).click();
    await vi.advanceTimersByTimeAsync(300);
    await warten();
    expect(prepareImage).toHaveBeenLastCalledWith("C:/daten/foto.jpg", null, 80);
    unmount(app);
  });

  it("Laufzeit-Modell der Verbindung bestimmt die Dauer, ohne Schätzhinweis; Ruhezeit zählt nicht", async () => {
    vi.setSystemTime(new Date(2026, 0, 1, 12, 0, 0));
    // AXUDP-artig: 50 ms + 10 µs/Byte, Fenster 7 × 256 → rund 26 KB/s; 12 288 B in ca. 1 s,
    // obwohl die Verbindung schon eine Stunde mit wenig Verkehr steht.
    const schnell = { rtt_base_ms: 50, rtt_per_byte_us: 10, window: 7, paclen: 256, tx_bytes: 1500, rx_bytes: 500 };
    const s = { ...sitzung(), since: Date.now() - 3_600_000, stats: schnell } as unknown as Session;
    const { target, app } = einhaengen(s);
    await bildDatei(target);
    expect(target.textContent).not.toContain("geschätzt bei");
    expect(est(target)).toContain("ca. 1 s");
    unmount(app);
    document.body.innerHTML = "";
    // 1200 Baud gemessen: 1,5 s + 8333 µs/Byte, Fenster 4 × 256 → ca. 97 B/s; 12 288 B ergeben 2 Min.
    const langsam = { rtt_base_ms: 1500, rtt_per_byte_us: 8333, window: 4, paclen: 256, tx_bytes: 0, rx_bytes: 0 };
    const s2 = { ...sitzung(), since: Date.now() - 2_000, stats: langsam } as unknown as Session;
    const e2 = einhaengen(s2);
    await bildDatei(e2.target);
    expect(est(e2.target)).toContain("ca. 2 Min.");
    unmount(e2.app);
  });

  it("sendet den aufbereiteten Pfad, bei „unverändert“ das Original", async () => {
    const { target, app } = einhaengen();
    await bildDatei(target);
    knopf(target).click();
    await warten();
    expect(sendFile).toHaveBeenLastCalledWith(3, "C:/tmp/foto-640.jpg", "none", "autobin");
    unmount(app);
    document.body.innerHTML = "";
    const e2 = einhaengen();
    await bildDatei(e2.target);
    (e2.target.querySelector('input[name="xf-img-size"][value="asis"]') as HTMLInputElement).click();
    await vi.advanceTimersByTimeAsync(300);
    await warten();
    expect((e2.target.querySelector('input[name="xf-img-q"][value="80"]') as HTMLInputElement).disabled).toBe(true);
    knopf(e2.target).click();
    await warten();
    expect(sendFile).toHaveBeenLastCalledWith(3, "C:/daten/foto.jpg", "none", "autobin");
    unmount(e2.app);
  });

  it("Senden erst nach der Aufbereitung freigegeben", async () => {
    const { target, app } = einhaengen();
    await datei(target, "foto.jpg", 500000, false);
    expect(knopf(target).disabled).toBe(true);
    await vi.advanceTimersByTimeAsync(300);
    await warten();
    expect(knopf(target).disabled).toBe(false);
    unmount(app);
  });
});

describe("Ablegen per Ziehen", () => {
  const ziehen = (paths: string[], type = "drop") => dropHandler!({ payload: { type, paths } });

  async function composer(state: Session["state"] = "Connected") {
    const target = document.body.appendChild(document.createElement("div"));
    const app = mount(Composer, { target, props: { session: sitzung(state) } });
    flushSync();
    await warten();
    return { target, app };
  }

  beforeEach(() => {
    vi.useRealTimers();
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    dropHandler = null;
    unlisten.mockReset();
    vi.mocked(fileInfo).mockReset();
  });

  it("Ablegen öffnet den Dialog mit der ersten Datei", async () => {
    vi.mocked(fileInfo).mockResolvedValueOnce({ name: "log.txt", size: 3072, suggest_zip: true });
    const { app } = await composer();
    expect(document.querySelector(".xfer-dialog")).toBeNull();
    ziehen(["C:/daten/log.txt", "C:/daten/zweite.txt"]);
    await warten();
    expect(fileInfo).toHaveBeenCalledWith("C:/daten/log.txt");
    expect(document.querySelector(".xfer-dialog")).not.toBeNull();
    expect(document.querySelector(".xf-name")?.textContent).toBe("log.txt");
    unmount(app);
    await warten();
    expect(unlisten).toHaveBeenCalled();
  });

  it("nur bei drop und nur bei verbundener Sitzung", async () => {
    const { app } = await composer();
    ziehen(["C:/daten/log.txt"], "enter");
    ziehen(["C:/daten/log.txt"], "over");
    await warten();
    expect(document.querySelector(".xfer-dialog")).toBeNull();
    unmount(app);
    document.body.innerHTML = "";
    const e2 = await composer("Disconnected");
    ziehen(["C:/daten/log.txt"]);
    await warten();
    expect(fileInfo).not.toHaveBeenCalled();
    expect(document.querySelector(".xfer-dialog")).toBeNull();
    unmount(e2.app);
  });
});

describe("Bild aus der Zwischenablage", () => {
  const BYTES = [0x89, 0x50, 0x4e, 0x47];
  const bild = { arrayBuffer: () => Promise.resolve(new Uint8Array(BYTES).buffer) } as unknown as Blob;

  function einfuegen(feld: HTMLTextAreaElement, items: { kind: string; type: string }[], text = "") {
    const e = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(e, "clipboardData", {
      value: { items: items.map((i) => ({ ...i, getAsFile: () => bild })), getData: (f: string) => (f === "text/plain" ? text : "") },
    });
    feld.dispatchEvent(e);
    return e;
  }

  async function composer(state: Session["state"] = "Connected") {
    const target = document.body.appendChild(document.createElement("div"));
    const app = mount(Composer, { target, props: { session: sitzung(state) } });
    flushSync();
    await warten();
    return { app, feld: target.querySelector("textarea") as HTMLTextAreaElement };
  }

  beforeEach(() => {
    vi.useRealTimers();
    setLang("de");
    resetTerminal();
    document.body.innerHTML = "";
    vi.mocked(fileInfo).mockReset();
    vi.mocked(savePastedImage).mockReset();
    vi.mocked(pasteClipboardImage).mockReset();
  });

  it("Strg+V mit Bild legt es ab und öffnet den Dialog damit vorgewählt", async () => {
    vi.mocked(savePastedImage).mockResolvedValueOnce("C:/cache/img/image-20261210-194500.png");
    vi.mocked(fileInfo).mockResolvedValueOnce({ name: "image-20261210-194500.png", size: 4, suggest_zip: false });
    const { app, feld } = await composer();
    const e = einfuegen(feld, [{ kind: "file", type: "image/png" }]);
    expect(e.defaultPrevented).toBe(true);
    await warten();
    expect(Array.from(vi.mocked(savePastedImage).mock.calls[0][0])).toEqual(BYTES);
    expect(fileInfo).toHaveBeenCalledWith("C:/cache/img/image-20261210-194500.png");
    expect(document.querySelector(".xf-name")?.textContent).toBe("image-20261210-194500.png");
    unmount(app);
  });

  it("Text geht vor; ohne Verbindung öffnet sich nichts", async () => {
    const { app, feld } = await composer();
    expect(einfuegen(feld, [{ kind: "string", type: "text/plain" }], "hallo").defaultPrevented).toBe(false);
    expect(einfuegen(feld, [{ kind: "file", type: "image/png" }], "hallo").defaultPrevented).toBe(false);
    await warten();
    expect(document.querySelector(".xfer-dialog")).toBeNull();
    unmount(app);
    document.body.innerHTML = "";
    const aus = await composer("Disconnected");
    einfuegen(aus.feld, [{ kind: "file", type: "image/png" }]);
    await warten();
    einfuegen(aus.feld, []);
    await warten();
    expect(savePastedImage).not.toHaveBeenCalled();
    expect(pasteClipboardImage).not.toHaveBeenCalled();
    expect(document.querySelector(".xfer-dialog")).toBeNull();
    unmount(aus.app);
  });

  it("ohne Bild im Einfügen (Linux) liest es die Zwischenablage des Systems", async () => {
    vi.mocked(pasteClipboardImage).mockResolvedValueOnce("/tmp/img/image-20261211-101500.png");
    vi.mocked(fileInfo).mockResolvedValueOnce({ name: "image-20261211-101500.png", size: 4, suggest_zip: false });
    const { app, feld } = await composer();
    expect(einfuegen(feld, [{ kind: "string", type: "text/html" }]).defaultPrevented).toBe(true);
    await warten();
    expect(pasteClipboardImage).toHaveBeenCalledTimes(1);
    expect(savePastedImage).not.toHaveBeenCalled();
    expect(fileInfo).toHaveBeenCalledWith("/tmp/img/image-20261211-101500.png");
    expect(document.querySelector(".xf-name")?.textContent).toBe("image-20261211-101500.png");
    unmount(app);
  });

  it("liegt auch im System kein Bild, öffnet sich nichts", async () => {
    vi.mocked(pasteClipboardImage).mockResolvedValueOnce(null);
    const { app, feld } = await composer();
    einfuegen(feld, []);
    await warten();
    expect(pasteClipboardImage).toHaveBeenCalledTimes(1);
    expect(document.querySelector(".xfer-dialog")).toBeNull();
    unmount(app);
  });

  it("Fehler beim Ablegen erscheint im Dialog", async () => {
    vi.mocked(savePastedImage).mockRejectedValueOnce("Bildformat nicht unterstützt (nur PNG und JPEG)");
    const { app, feld } = await composer();
    einfuegen(feld, [{ kind: "file", type: "image/gif" }]);
    await warten();
    expect(document.querySelector(".xfer-dialog")?.textContent).toContain("Bildformat nicht unterstützt");
    expect(fileInfo).not.toHaveBeenCalled();
    unmount(app);
  });
});

describe("TransferDialog: externes Modem", () => {
  const est = (t: HTMLElement) => t.querySelector('[data-testid="xf-img-est"]')?.textContent?.trim() ?? "";
  const mitModem = () =>
    settings.set({
      ports: [{ id: 1, name: "KW", kind: { type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515 }, link: { radio_baud: 1200 } }],
      ui: { lang: "de" },
    } as never);
  beforeEach(() => {
    vi.useFakeTimers();
    setLang("de");
    resetTerminal();
    mitModem();
    document.body.innerHTML = "";
    vi.mocked(open).mockReset();
    vi.mocked(fileInfo).mockReset();
    vi.mocked(prepareImage).mockReset().mockResolvedValue({ path: "C:/tmp/foto-640.jpg", bytes: 12288, width: 640, height: 480 });
  });
  afterEach(() => vi.useRealTimers());

  it("ohne Messwerte nur die Größe, keine Dauer", async () => {
    const { target, app } = einhaengen();
    await datei(target, "foto.jpg", 500000, false);
    await vi.advanceTimersByTimeAsync(300);
    await warten();
    expect(est(target)).toBe("ca. 12 KB");
    unmount(app);
  });
});
