// Mail je Rufzeichen (0.8.1): Stand je Rufzeichen, abgeleiteter Stand der Mail-Ansicht, Funk-Tab-Beschriftung.
import { afterEach, describe, expect, it } from "vitest";
import { get } from "svelte/store";
import { mailState, mailStates, mailTabLabel, setMailState, winlinkTabLabel } from "./mail";
import { settings } from "./stores";
import type { MailStatus, Settings, WinlinkStatus } from "./api";

const eintrag = (call: string, box: string) => ({
  call,
  profiles: [{ id: call === "OE2WAO" ? 1 : 2, label: "", ssids: [0], ports: [] }],
  mail: { radio: { box_call: box } },
});
const zwei = (boxA: string, boxB: string) =>
  ({ station: { default_profile: 1 }, calls: [eintrag("OE2WAO", boxA), eintrag("OE2XKL", boxB)] }) as unknown as Settings;
const stand = (call: string, extra: Partial<MailStatus> = {}) =>
  ({ call, running: false, counts: { inbox_unread: 0, outbox: 0, boards: [] }, ...extra }) as unknown as MailStatus;
const tr = (k: string) => (k === "mail_tab" ? "Mail · {box}" : "Mail · {box} · {call}");

describe("Mail-Stand je Rufzeichen", () => {
  afterEach(() => {
    mailStates.set({});
    settings.set(null);
  });

  it("hält einen Stand je Rufzeichen; mailState zeigt das Standard-Rufzeichen", () => {
    settings.set(zwei("OE0BOX", "OE0BOX"));
    setMailState(stand("OE2XKL", { counts: { inbox_unread: 3, outbox: 0, boards: [] } }));
    expect(get(mailState)).toBeNull();
    setMailState(stand("OE2WAO", { counts: { inbox_unread: 1, outbox: 0, boards: [] } }));
    expect(Object.keys(get(mailStates)).sort()).toEqual(["OE2WAO", "OE2XKL"]);
    expect(get(mailState)?.counts.inbox_unread).toBe(1);
    // Ohne Rufzeichen (ältere Aufrufer): für das gezeigte Rufzeichen.
    mailState.set(stand("", { running: true }));
    expect(get(mailStates).OE2WAO.running).toBe(true);
    expect(get(mailStates).OE2XKL.counts.inbox_unread).toBe(3);
    mailState.set(null);
    expect(get(mailState)).toBeNull();
    expect(get(mailStates).OE2XKL).toBeDefined();
  });

  it("Funk-Tab: Box, bei gleicher Box zweier Rufzeichen mit Rufzeichen", () => {
    settings.set(zwei("OE0BOX-8", "OE0BOX-8"));
    const st = { OE2XKL: stand("OE2XKL", { radio_session: 7, radio_box: "OE0BOX-8" }) };
    expect(mailTabLabel(st, 7, tr)).toBe("Mail · OE0BOX-8 · OE2XKL");
    expect(mailTabLabel(st, 8, tr)).toBeNull();
    settings.set(zwei("OE0BOX-8", "OE9ZZZ"));
    expect(mailTabLabel(st, 7, tr)).toBe("Mail · OE0BOX-8");
  });

  it("Packet-Tab des Winlink-Kontos: „Winlink · <Gateway>“", () => {
    const st = { OE2WAO: { call: "OE2WAO", packet_session: 4, packet_gateway: "OE2XZR-11" } as unknown as WinlinkStatus };
    const wtr = (k: string) => (k === "wl_tab" ? "Winlink · {gateway}" : k);
    expect(winlinkTabLabel(st, 4, wtr)).toBe("Winlink · OE2XZR-11");
    expect(winlinkTabLabel(st, 5, wtr)).toBeNull();
  });

  it("Winlink über Funkmodem: Tab mit dem Gateway des Funkmodems", () => {
    const st = {
      OE2WAO: { packet_session: 4, packet_gateway: "OE2XZR-11", modem_gateway: "OE0RMS", routes: { modem: { state: "running" } } },
    } as unknown as Record<string, WinlinkStatus>;
    expect(winlinkTabLabel(st, 4, (k) => (k === "wl_tab" ? "Winlink · {gateway}" : k))).toBe("Winlink · OE0RMS");
  });
});
