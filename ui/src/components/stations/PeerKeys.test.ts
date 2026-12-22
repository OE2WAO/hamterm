import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";

vi.mock("../../lib/api", () => ({
  peerKeys: vi.fn(),
  setPeerKeyStatus: vi.fn(),
  removePeerKey: vi.fn(),
}));

import PeerKeys from "./PeerKeys.svelte";
import { peerKeys, removePeerKey, setPeerKeyStatus, type PeerKey } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { settings } from "../../lib/stores";

const key = (pubkey: string, status: PeerKey["status"], extra: Partial<PeerKey> = {}): PeerKey => ({
  pubkey,
  fingerprint: `fp-${pubkey}`,
  status,
  first_seen_ms: Date.UTC(2026, 10, 20, 12, 0),
  last_seen_ms: Date.UTC(2026, 10, 28, 12, 0),
  check_code: "1234 5678 9012 3456 7890 1234 5678 9012",
  ...extra,
});

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

describe("PeerKeys", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | undefined;

  async function oeffnen(call = "OE2ABC") {
    app = mount(PeerKeys, { target: ziel, props: { call } });
    await warten();
  }

  const aktion = (name: string, i = 0) => ziel.querySelectorAll<HTMLButtonElement>(`[data-action=${name}]`)[i];

  beforeEach(() => {
    setLang("de");
    settings.set({ ui: { date_format: "iso", lang: "de" } } as never);
    vi.mocked(peerKeys).mockReset();
    vi.mocked(setPeerKeyStatus).mockReset().mockResolvedValue(undefined);
    vi.mocked(removePeerKey).mockReset().mockResolvedValue(undefined);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    app = undefined;
  });

  it("zeigt Fingerabdruck, Status, Zeiten und Prüfcode", async () => {
    vi.mocked(peerKeys).mockResolvedValue([key("aa", "confirmed")]);
    await oeffnen();
    expect(peerKeys).toHaveBeenCalledWith("OE2ABC");
    expect(ziel.querySelector("[data-role=pk-fp]")?.textContent).toBe("fp-aa");
    expect(ziel.querySelector("[data-role=pk-status]")?.textContent).toBe("bestätigt");
    expect(ziel.querySelector("[data-role=pk-check]")?.textContent).toBe("1234 5678 9012 3456 7890 1234 5678 9012");
    expect(ziel.textContent).toContain("2026-11-20");
    // Bestätigter Schlüssel: nur Entfernen.
    expect(aktion("pk-confirm")).toBeUndefined();
    expect(aktion("pk-remove")).toBeDefined();
    unmount(app!);
  });

  it("mehrere eigene Rufzeichen: Prüfcode je Rufzeichen beschriftet", async () => {
    vi.mocked(peerKeys).mockResolvedValue([
      key("aa", "unconfirmed", {
        check_code: "1111 2222",
        check_codes: [
          { own_call: "OE2WAO", code: "1111 2222" },
          { own_call: "OE2XKL", code: "3333 4444" },
        ],
      }),
    ]);
    await oeffnen();
    const zeilen = [...ziel.querySelectorAll("[data-role=pk-check-line]")].map((x) => x.textContent?.replace(/\s+/g, " ").trim());
    expect(zeilen).toEqual(["Prüfcode mit OE2WAO: 1111 2222", "Prüfcode mit OE2XKL: 3333 4444"]);
    expect(aktion("pk-confirm")).toBeDefined();
    unmount(app!);
  });

  it("ein eigenes Rufzeichen: Prüfcode ohne Beschriftung wie bisher", async () => {
    vi.mocked(peerKeys).mockResolvedValue([key("aa", "confirmed", { check_codes: [{ own_call: "OE2WAO", code: "1234 5678 9012 3456 7890 1234 5678 9012" }] })]);
    await oeffnen();
    expect(ziel.querySelector("[data-role=pk-check-line]")).toBeNull();
    expect(ziel.querySelector("[data-role=pk-check]")?.textContent).toBe("1234 5678 9012 3456 7890 1234 5678 9012");
    unmount(app!);
  });

  it("ohne Schlüssel erscheint ein Hinweis; ohne eigenen Schlüssel kein Prüfcode", async () => {
    vi.mocked(peerKeys).mockResolvedValue([]);
    await oeffnen();
    expect(ziel.querySelector("[data-role=pk-none]")).not.toBeNull();
    unmount(app!);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    vi.mocked(peerKeys).mockResolvedValue([key("aa", "unconfirmed", { check_code: null })]);
    await oeffnen();
    expect(ziel.querySelector("[data-role=pk-check]")).toBeNull();
    expect(ziel.textContent).toContain("nicht verfügbar");
    // Ohne Prüfcode kein Bestätigen (auch nicht bei strittigem Schlüssel).
    expect(aktion("pk-confirm")).toBeUndefined();
    unmount(app!);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    vi.mocked(peerKeys).mockResolvedValue([key("bb", "disputed", { check_code: null })]);
    await oeffnen();
    expect(aktion("pk-confirm")).toBeUndefined();
    unmount(app!);
  });

  it("Bestätigen ruft den Befehl auf und lädt neu", async () => {
    vi.mocked(peerKeys).mockResolvedValueOnce([key("aa", "unconfirmed")]).mockResolvedValue([key("aa", "confirmed")]);
    await oeffnen();
    aktion("pk-confirm").click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenCalledWith("OE2ABC", "aa", "confirm");
    expect(ziel.querySelector("[data-role=pk-status]")?.textContent).toBe("bestätigt");
    unmount(app!);
  });

  it("strittiger Schlüssel: Warnung und alle Entscheidungen", async () => {
    vi.mocked(peerKeys).mockResolvedValue([key("aa", "confirmed"), key("bb", "disputed")]);
    await oeffnen();
    const zeile = ziel.querySelector("[data-status=disputed]")!;
    expect(zeile.querySelector("[role=alert]")).not.toBeNull();
    aktion("pk-add-also").click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenCalledWith("OE2ABC", "bb", "add_also");
    aktion("pk-replace").click();
    await warten();
    expect(setPeerKeyStatus).toHaveBeenCalledWith("OE2ABC", "bb", "replace");
    unmount(app!);
  });

  it("Entfernen fragt zuerst nach", async () => {
    vi.mocked(peerKeys).mockResolvedValue([key("aa", "unconfirmed")]);
    await oeffnen();
    aktion("pk-remove").click();
    await warten();
    expect(removePeerKey).not.toHaveBeenCalled();
    aktion("pk-remove-no").click();
    await warten();
    expect(aktion("pk-remove-yes")).toBeUndefined();
    aktion("pk-remove").click();
    await warten();
    aktion("pk-remove-yes").click();
    await warten();
    expect(removePeerKey).toHaveBeenCalledWith("OE2ABC", "aa");
    unmount(app!);
  });

  it("Fehler einer Aktion wird angezeigt", async () => {
    vi.mocked(peerKeys).mockResolvedValue([key("aa", "unconfirmed")]);
    vi.mocked(setPeerKeyStatus).mockRejectedValue("kaputt");
    await oeffnen();
    aktion("pk-confirm").click();
    await warten();
    expect(ziel.textContent).toContain("kaputt");
    unmount(app!);
  });
});
