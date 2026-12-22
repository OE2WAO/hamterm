import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../lib/api", () => ({
  send: vi.fn(() => Promise.resolve(1)),
}));

import Composer from "./Composer.svelte";
import { send } from "../lib/api";
import { setLang } from "../lib/i18n";
import { clearHistory } from "../lib/history";
import { applyEvent, delivered, drafts, resetTerminal, transcripts, type Session } from "../lib/stores";

const sitzungEvent = () =>
  applyEvent({ type: "SessionOpened", id: 7, local: "OE2WAO", remote: "OE1XBB-8", port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });
const sitzung: Session = {
  id: 7,
  local: "OE2WAO",
  remote: "OE1XBB-8",
  port: 1,
  via: [],
  incoming: false,
  ssidAuto: false,
  state: "Connected",
  reason: null,
  stats: null,
  since: null,
  hops: [],
  peer: null,
  peerBusy: false,
  hamterm: null,
};

function einhaengen(s: Session = sitzung) {
  const target = document.createElement("div");
  document.body.appendChild(target);
  const app = mount(Composer, { target, props: { session: s } });
  flushSync();
  const feld = target.querySelector("textarea") as HTMLTextAreaElement;
  return { target, app, feld };
}

/** jsdom misst nicht: Inhaltshöhe des Eingabefelds vorgeben. */
function hoehe(feld: HTMLTextAreaElement, px: number) {
  Object.defineProperty(feld, "scrollHeight", { configurable: true, get: () => px });
}

function tippen(feld: HTMLTextAreaElement, text: string) {
  feld.value = text;
  feld.dispatchEvent(new Event("input", { bubbles: true }));
}

function taste(feld: HTMLTextAreaElement, key: string, init: KeyboardEventInit = {}) {
  const e = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  feld.dispatchEvent(e);
  return e;
}

async function warten() {
  for (let i = 0; i < 4; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("Composer", () => {
  beforeEach(() => {
    setLang("de");
    resetTerminal();
    clearHistory();
    vi.mocked(send).mockReset();
    vi.mocked(send).mockImplementation(() => Promise.resolve(1));
    document.body.innerHTML = "";
  });

  it("Enter sendet, Feld leer und fokussiert; Shift+Enter sendet nicht", async () => {
    const { app, feld } = einhaengen();
    tippen(feld, "L");
    const sh = taste(feld, "Enter", { shiftKey: true });
    expect(sh.defaultPrevented).toBe(false);
    expect(send).not.toHaveBeenCalled();
    const e = taste(feld, "Enter");
    expect(e.defaultPrevented).toBe(true);
    await warten();
    expect(send).toHaveBeenCalledWith(7, "L\n");
    expect(feld.value).toBe("");
    expect(document.activeElement).toBe(feld);
    unmount(app);
  });

  it("mehrzeiliger Text wird als Ganzes gesendet", async () => {
    const { app, feld } = einhaengen();
    tippen(feld, "a\nb\n");
    taste(feld, "Enter");
    await warten();
    expect(send).toHaveBeenCalledWith(7, "a\nb\n");
    unmount(app);
  });

  it("leere Eingabe sendet nur das Zeilenende (weiter mit Return)", async () => {
    sitzungEvent();
    const { app, feld } = einhaengen();
    taste(feld, "Enter");
    await warten();
    expect(send).toHaveBeenCalledWith(7, "\n");
    // im Verlauf als leere Befehlszeile
    expect(get(transcripts)[7].find((x) => x.k === "cmd")).toMatchObject({ text: "" });
    unmount(app);
  });

  it("nur Leerzeichen werden wie getippt gesendet", async () => {
    const { app, feld } = einhaengen();
    tippen(feld, "  ");
    taste(feld, "Enter");
    await warten();
    expect(send).toHaveBeenCalledWith(7, "  \n");
    unmount(app);
  });

  it("Strg+Z sendet mit Endmarke, Strg+X mit Abbruch; Historie ohne Steuerzeichen", async () => {
    sitzungEvent();
    const { app, feld } = einhaengen();
    tippen(feld, "73");
    const z = taste(feld, "z", { ctrlKey: true });
    expect(z.defaultPrevented).toBe(true);
    await warten();
    expect(send).toHaveBeenLastCalledWith(7, "73\x1a\n");
    expect(feld.value).toBe("");
    expect(get(transcripts)[7].find((x) => x.k === "cmd")).toMatchObject({ text: "73\x1a" });
    taste(feld, "x", { ctrlKey: true });
    await warten();
    expect(send).toHaveBeenLastCalledWith(7, "\x18\n");
    // Gehaltene Taste wiederholt nichts.
    taste(feld, "z", { ctrlKey: true, repeat: true });
    await warten();
    expect(send).toHaveBeenCalledTimes(2);
    taste(feld, "ArrowUp");
    expect(feld.value).toBe("73");
    unmount(app);
  });

  it("Strg+X mit markiertem Text schneidet aus statt zu senden", async () => {
    const { app, feld } = einhaengen();
    tippen(feld, "abc");
    feld.setSelectionRange(0, 2);
    const x = taste(feld, "x", { ctrlKey: true });
    expect(x.defaultPrevented).toBe(false);
    await warten();
    expect(send).not.toHaveBeenCalled();
    unmount(app);
  });

  it("ohne Verbindung sendet auch Enter auf leerem Feld nichts", async () => {
    const { app, feld } = einhaengen({ ...sitzung, state: "Connecting" });
    taste(feld, "Enter");
    await warten();
    expect(send).not.toHaveBeenCalled();
    unmount(app);
  });

  it("Entwurf bleibt erhalten, wenn Daten eintreffen", async () => {
    const { app, feld } = einhaengen();
    tippen(feld, "Hal");
    applyEvent({ type: "SessionData", id: 7, text: "OE1XBB-8 BBS >" });
    await warten();
    expect(feld.value).toBe("Hal");
    expect(get(drafts)[7]).toBe("Hal");
    unmount(app);
  });

  it("Zustellung vor Auflösen von send wird trotzdem zugeordnet", async () => {
    let fertig!: (n: number) => void;
    vi.mocked(send).mockImplementation(() => new Promise<number>((r) => (fertig = r)));
    const { app, feld } = einhaengen();
    tippen(feld, "B");
    taste(feld, "Enter");
    await warten();
    applyEvent({ type: "Delivered", id: 7, send: 5 });
    fertig(5);
    await warten();
    const e = get(transcripts)[7].find((x) => x.k === "cmd");
    expect(e && e.k === "cmd" && e.send).toBe(5);
    expect(get(delivered)["7:5"]).toBe(true);
    unmount(app);
  });

  it("Sendefehler erscheint im Verlauf", async () => {
    sitzungEvent();
    vi.mocked(send).mockImplementation(() => Promise.reject("zu lang"));
    const { app, feld } = einhaengen();
    tippen(feld, "X");
    taste(feld, "Enter");
    await warten();
    expect(get(transcripts)[7].some((x) => x.k === "sys" && x.key === "sys_senderr")).toBe(true);
    expect(get(transcripts)[7].find((x) => x.k === "cmd")).toMatchObject({ failed: true });
    // der Entwurf kommt zurück, damit nichts verloren geht
    expect(feld.value).toBe("X");
    expect(get(drafts)[7]).toBe("X");
    unmount(app);
  });

  it("ohne Verbindung ist das Feld schreibgeschützt und sendet nicht", async () => {
    const { app, feld } = einhaengen({ ...sitzung, state: "Disconnected" });
    expect(feld.readOnly).toBe(true);
    tippen(feld, "L");
    taste(feld, "Enter");
    await warten();
    expect(send).not.toHaveBeenCalled();
    unmount(app);
  });

  it("Pfeil oben/unten holt frühere Eingaben zurück, Enter sendet sie erneut", async () => {
    sitzungEvent();
    const { app, feld } = einhaengen();
    tippen(feld, "L");
    taste(feld, "Enter");
    await warten();
    tippen(feld, "R 12");
    taste(feld, "Enter");
    await warten();
    tippen(feld, "halb");
    expect(taste(feld, "ArrowUp").defaultPrevented).toBe(true);
    expect(feld.value).toBe("R 12");
    taste(feld, "ArrowUp");
    expect(feld.value).toBe("L");
    expect(taste(feld, "ArrowUp").defaultPrevented).toBe(false);
    taste(feld, "ArrowDown");
    expect(feld.value).toBe("R 12");
    taste(feld, "ArrowDown");
    expect(feld.value).toBe("halb");
    expect(get(drafts)[7]).toBe("halb");
    taste(feld, "ArrowUp");
    taste(feld, "Enter");
    await warten();
    expect(vi.mocked(send).mock.calls.at(-1)?.[1]).toBe("R 12\n");
    unmount(app);
  });

  it("in mehrzeiligem Text bewegt Pfeil oben die Schreibmarke statt zu blättern", async () => {
    sitzungEvent();
    const { app, feld } = einhaengen();
    tippen(feld, "L");
    taste(feld, "Enter");
    await warten();
    tippen(feld, "a\nb");
    feld.setSelectionRange(3, 3);
    expect(taste(feld, "ArrowUp").defaultPrevented).toBe(false);
    expect(feld.value).toBe("a\nb");
    feld.setSelectionRange(1, 1);
    expect(taste(feld, "ArrowUp").defaultPrevented).toBe(true);
    expect(feld.value).toBe("L");
    unmount(app);
  });
});

describe("Emoji-Auswahl", () => {
  beforeEach(() => {
    document.body.innerHTML = "";
    setLang("de");
  });

  it("fügt das Emoji an der Schreibmarke ein; Hinweis auf Textform ohne UTF-8", async () => {
    const { app, feld, target } = einhaengen();
    tippen(feld, "Hallo  OM");
    feld.setSelectionRange(6, 6);
    (target.querySelector("[data-testid='emoji-open']") as HTMLButtonElement).click();
    flushSync();
    const picker = document.querySelector("[data-testid='emoji-picker']") as HTMLElement;
    expect(picker).not.toBeNull();
    // Ohne Port-Einstellung mit UTF-8: Textform im Tooltip und Hinweis.
    const smile = picker.querySelector("button[data-emoji='🙂']") as HTMLButtonElement;
    expect(smile.title).toContain(":-)");
    expect(picker.textContent).toContain("Textform");
    smile.click();
    flushSync();
    expect(feld.value).toBe("Hallo 🙂 OM");
    expect(get(drafts)[7]).toBe("Hallo 🙂 OM");
    expect(document.querySelector("[data-testid='emoji-picker']")).toBeNull();
    // Escape schließt ohne Einfügen.
    (target.querySelector("[data-testid='emoji-open']") as HTMLButtonElement).click();
    flushSync();
    document
      .querySelector("[data-testid='emoji-picker']")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    flushSync();
    expect(document.querySelector("[data-testid='emoji-picker']")).toBeNull();
    expect(feld.value).toBe("Hallo 🙂 OM");
    unmount(app);
  });

  it("im hamterm-Modus gehen Emojis als solche", async () => {
    const { app, target } = einhaengen({ ...sitzung, hamterm: { state: "active" } as never });
    (target.querySelector("[data-testid='emoji-open']") as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector("[data-testid='emoji-picker']")!.textContent).toContain("überträgt Emojis");
    unmount(app);
  });
});

describe("Composer: Höhe des Eingabefelds", () => {
  beforeEach(() => {
    resetTerminal();
    sitzungEvent();
    setLang("de");
  });

  it("kein Rollbalken bei Rundungsüberlauf, erst über der Höchsthöhe", () => {
    const { app, feld } = einhaengen();
    hoehe(feld, 35);
    tippen(feld, "eine Zeile");
    expect(feld.style.height).toBe("35px");
    expect(feld.style.overflowY).toBe("hidden");
    hoehe(feld, 200);
    tippen(feld, "viele\nZeilen");
    expect(feld.style.height).toBe("120px");
    expect(feld.style.overflowY).toBe("auto");
    unmount(app);
  });
});
