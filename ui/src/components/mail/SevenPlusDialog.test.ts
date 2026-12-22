import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  sevenplusPlan: vi.fn(),
  sevenplusSend: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

import SevenPlusDialog from "./SevenPlusDialog.svelte";
import { open } from "@tauri-apps/plugin-dialog";
import { sevenplusPlan, sevenplusSend } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { mailCall } from "../../lib/mail";
import { settings } from "../../lib/stores";

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function einhaengen() {
  const onclose = vi.fn();
  const onqueued = vi.fn();
  const target = document.body.appendChild(document.createElement("div"));
  const app = mount(SevenPlusDialog, { target, props: { onclose, onqueued } });
  flushSync();
  return { target, app, onclose, onqueued };
}

const knopf = (t: HTMLElement) => t.querySelector('[data-testid="sp-send"]') as HTMLButtonElement;
const q = <T extends Element = HTMLElement>(t: HTMLElement, sel: string) => t.querySelector(sel) as T | null;

function tippen(el: HTMLInputElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

async function datei(t: HTMLElement, plan: { name: string; size: number; lines: number; parts: number; too_big: boolean }) {
  vi.mocked(open).mockResolvedValueOnce("C:/daten/bild.jpg");
  vi.mocked(sevenplusPlan).mockResolvedValueOnce(plan);
  q<HTMLButtonElement>(t, '[data-testid="sp-choose"]')!.click();
  await warten();
}

const PLAN = { name: "BILD.JPG", size: 100_000, lines: 138, parts: 12, too_big: false };

describe("SevenPlusDialog", () => {
  beforeEach(() => {
    setLang("de");
    document.body.innerHTML = "";
    vi.mocked(open).mockReset();
    vi.mocked(sevenplusPlan).mockReset();
    vi.mocked(sevenplusSend).mockReset().mockResolvedValue({ name: "BILD.JPG", parts: 12, mail_ids: [1, 2] });
  });

  it("Dateiwahl ruft sevenplusPlan und zeigt die Teile; Hinweis auf 8-Bit; Standard 138 Zeilen", async () => {
    const { target, app } = einhaengen();
    expect(knopf(target).disabled).toBe(true);
    expect(target.textContent).toContain("8-Bit");
    expect(q<HTMLInputElement>(target, "#sp-lines")!.value).toBe("138");
    await datei(target, PLAN);
    expect(sevenplusPlan).toHaveBeenCalledWith("C:/daten/bild.jpg", undefined);
    expect(q(target, '[data-testid="sp-preview"]')!.textContent).toContain("12 Teile = 12 Mails");
    expect(target.textContent).toContain("BILD.JPG");
    unmount(app);
  });

  it("too_big sperrt „In den Postausgang“", async () => {
    const { target, app } = einhaengen();
    tippen(q<HTMLInputElement>(target, "#sp-to")!, "OE2XZR @ OE2XZR");
    await datei(target, { name: "GROSS.BIN", size: 9_000_000, lines: 0, parts: 0, too_big: true });
    flushSync();
    expect(q(target, '[data-testid="sp-too-big"]')).not.toBeNull();
    expect(knopf(target).disabled).toBe(true);
    unmount(app);
  });

  it("ungültige Adresse sperrt, gültige gibt frei", async () => {
    const { target, app } = einhaengen();
    await datei(target, PLAN);
    const to = q<HTMLInputElement>(target, "#sp-to")!;
    tippen(to, "OE 2XZR");
    flushSync();
    expect(knopf(target).disabled).toBe(true);
    expect(q(target, '[data-testid="sp-to-error"]')).not.toBeNull();
    tippen(to, "OE2XZR @ OE2XZR");
    flushSync();
    expect(knopf(target).disabled).toBe(false);
    expect(q(target, '[data-testid="sp-to-error"]')).toBeNull();
    unmount(app);
  });

  it("über 20 Teile verlangt das Häkchen", async () => {
    const { target, app } = einhaengen();
    tippen(q<HTMLInputElement>(target, "#sp-to")!, "OE2XZR");
    await datei(target, { ...PLAN, parts: 21 });
    flushSync();
    const haken = q<HTMLInputElement>(target, '[data-testid="sp-confirm"]')!;
    expect(haken).not.toBeNull();
    expect(knopf(target).disabled).toBe(true);
    haken.click();
    flushSync();
    expect(knopf(target).disabled).toBe(false);
    unmount(app);
  });

  it("geänderte Zeilen je Teil planen neu und werden mitgesendet", async () => {
    const { target, app } = einhaengen();
    await datei(target, PLAN);
    vi.mocked(sevenplusPlan).mockResolvedValueOnce({ ...PLAN, lines: 300, parts: 6 });
    tippen(q<HTMLInputElement>(target, "#sp-lines")!, "300");
    await warten();
    expect(sevenplusPlan).toHaveBeenLastCalledWith("C:/daten/bild.jpg", 300);
    expect(q(target, '[data-testid="sp-preview"]')!.textContent).toContain("6 Teile = 6 Mails");
    tippen(q<HTMLInputElement>(target, "#sp-to")!, "OE2XZR");
    flushSync();
    knopf(target).click();
    await warten();
    expect(sevenplusSend).toHaveBeenCalledWith("", "C:/daten/bild.jpg", "OE2XZR", 300);
    unmount(app);
  });

  it("Rufzeichen beim Öffnen gilt, auch wenn die Mail-Ansicht danach wechselt", async () => {
    const ruf = (call: string, id: number) => ({ call, profiles: [{ id, label: "", ssids: [0], ports: [] }] });
    settings.set({ station: { default_profile: 1 }, calls: [ruf("OE2WAO", 1), ruf("OE2XKL", 2)], ports: [] } as never);
    mailCall.set("OE2XKL");
    const { target, app } = einhaengen();
    mailCall.set("OE2WAO");
    await datei(target, PLAN);
    tippen(q<HTMLInputElement>(target, "#sp-to")!, "OE2XZR");
    flushSync();
    knopf(target).click();
    await warten();
    expect(sevenplusSend).toHaveBeenCalledWith("OE2XKL", "C:/daten/bild.jpg", "OE2XZR", undefined);
    mailCall.set("");
    settings.set(null as never);
    unmount(app);
  });

  it("Klick ruft sevenplusSend(call, pfad, to, undefined) und schließt; Fehler bleibt sichtbar", async () => {
    const { target, app, onclose, onqueued } = einhaengen();
    await datei(target, PLAN);
    tippen(q<HTMLInputElement>(target, "#sp-to")!, "  oe2xzr @ oe2xzr ");
    flushSync();
    vi.mocked(sevenplusSend).mockRejectedValueOnce("Empfänger ungültig");
    knopf(target).click();
    await warten();
    expect(target.textContent).toContain("Empfänger ungültig");
    expect(onclose).not.toHaveBeenCalled();
    knopf(target).click();
    await warten();
    expect(sevenplusSend).toHaveBeenLastCalledWith("", "C:/daten/bild.jpg", "oe2xzr @ oe2xzr", undefined);
    expect(onqueued).toHaveBeenCalledWith({ name: "BILD.JPG", parts: 12, mail_ids: [1, 2] });
    expect(onclose).toHaveBeenCalled();
    unmount(app);
  });

  it("Fehler bei der Planung (leere Datei) wird angezeigt und sperrt", async () => {
    const { target, app } = einhaengen();
    tippen(q<HTMLInputElement>(target, "#sp-to")!, "OE2XZR");
    vi.mocked(open).mockResolvedValueOnce("C:/daten/leer.txt");
    vi.mocked(sevenplusPlan).mockRejectedValueOnce("7plus: leere Datei");
    q<HTMLButtonElement>(target, '[data-testid="sp-choose"]')!.click();
    await warten();
    expect(target.textContent).toContain("leere Datei");
    expect(knopf(target).disabled).toBe(true);
    unmount(app);
  });
});
