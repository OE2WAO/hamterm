import { beforeEach, describe, expect, it } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";
import Rail from "./Rail.svelte";
import { setLang } from "../lib/i18n";
import { mailState, mailStates, setMailState } from "../lib/mail";
import { aprsMessages } from "../lib/aprs";
import { activeSession, applyEvent, loadSettings, unread, view } from "../lib/stores";
import type { EngineEvent, MailStatus, Settings } from "../lib/api";

const status = (inbox_unread: number): MailStatus => ({
  running: false,
  last_ok_ms: null,
  last_report: null,
  counts: { inbox_unread, outbox: 0, boards: [["OEVSV", 9]] },
  enabled: true,
  has_password: true,
  note: null,
});

describe("Rail", () => {
  beforeEach(() => {
    setLang("de");
    mailState.set(null);
    view.set("terminal");
  });

  it("Mail ist aktiv und zeigt ungelesene persönliche Mails", async () => {
    const target = document.createElement("div");
    const c = mount(Rail, { target });
    const mail = () => [...target.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.includes("Mail"))!;
    expect(mail().disabled).toBe(false);
    expect(target.querySelector('[data-testid="mail-badge"]')).toBeNull();
    mailState.set(status(3));
    await tick();
    expect(target.querySelector('[data-testid="mail-badge"]')?.textContent).toBe("3");
    expect(mail().getAttribute("aria-label")).toBe("Mail (3 ungelesen)");
    mailState.set(status(0));
    await tick();
    expect(target.querySelector('[data-testid="mail-badge"]')).toBeNull();
    mail().click();
    expect(get(view)).toBe("mail");
    unmount(c);
  });

  it("Terminal zeigt neue Ausgaben, auch des aktiven Tabs außerhalb des Terminals", async () => {
    unread.set({});
    activeSession.set(7);
    view.set("mail");
    const target = document.createElement("div");
    const c = mount(Rail, { target });
    expect(target.querySelector('[data-testid="term-badge"]')).toBeNull();
    const daten = (id: number) => applyEvent({ type: "SessionData", id, text: "<OE2WAO>: hallo\r", unverified: false } as EngineEvent);
    daten(7);
    daten(7);
    daten(8);
    await tick();
    expect(target.querySelector('[data-testid="term-badge"]')?.textContent).toBe("3");
    // Zurück im Terminal: der sichtbare Tab ist gelesen, der andere zählt weiter.
    view.set("terminal");
    await tick();
    expect(target.querySelector('[data-testid="term-badge"]')?.textContent).toBe("1");
    // Im Terminal zählt der aktive Tab nicht.
    daten(7);
    await tick();
    expect(target.querySelector('[data-testid="term-badge"]')?.textContent).toBe("1");
    expect(get(unread)[7]).toBe(0);
    unmount(c);
  });

  it("Ungelesene eines gelöschten Rufzeichens zählen nicht mehr", async () => {
    const mit = (...calls: string[]) =>
      ({
        station: { default_profile: 1 },
        calls: calls.map((c, i) => ({ call: c, profiles: [{ id: i + 1, label: "", ssids: [0], ports: [] }] })),
        ports: [],
        ui: { theme: "system" },
      }) as unknown as Settings;
    mailStates.set({});
    loadSettings(mit("OE2WAO", "OE2XKL"));
    setMailState({ ...status(2), call: "OE2WAO" });
    setMailState({ ...status(4), call: "OE2XKL" });
    const target = document.createElement("div");
    const c = mount(Rail, { target });
    await tick();
    expect(target.querySelector('[data-testid="mail-badge"]')?.textContent).toBe("6");
    loadSettings(mit("OE2WAO"));
    await tick();
    expect(target.querySelector('[data-testid="mail-badge"]')?.textContent).toBe("2");
    unmount(c);
    mailStates.set({});
  });

  it("APRS steht nach Mail und zeigt ungelesene APRS-Nachrichten (ohne Bulletins)", async () => {
    aprsMessages.set([]);
    const target = document.createElement("div");
    const c = mount(Rail, { target });
    const namen = [...target.querySelectorAll("button")].map((b) => b.textContent?.trim());
    expect(namen.indexOf("APRS")).toBe(namen.indexOf("Mail") + 1);
    const row = (id: number, bulletin: boolean) => ({
      id, own_call: "OE2WAO-9", peer: bulletin ? "BLN1/OE2XZR" : "OE2ABC-7", outgoing: false, text: "x", number: null,
      state: null, tries: 0, created_ms: id, last_tx_ms: null, done_ms: null, port: 1, read: false, bulletin,
    });
    applyEvent({ type: "AprsMessage", msg: row(1, false) });
    applyEvent({ type: "AprsMessage", msg: row(2, true) });
    await tick();
    expect(target.querySelector('[data-testid="aprs-badge"]')?.textContent).toBe("1");
    unmount(c);
    aprsMessages.set([]);
  });
});
