import { beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  listStations: vi.fn(),
  stationInfo: vi.fn(),
  saveStation: vi.fn(),
  vaultStatus: vi.fn(() => Promise.resolve({ login: false, sysop: false })),
  setStationSecret: vi.fn(),
  revealStationSecret: vi.fn(),
  resetVault: vi.fn(),
  deleteStation: vi.fn(),
  storeStatus: vi.fn(),
  previewSsid: vi.fn(() => Promise.resolve({ call: "OE2WAO-1", auto: false })),
  connect: vi.fn(),
  queryLog: vi.fn(() => Promise.resolve([])),
  peerKeys: vi.fn(() => Promise.resolve([])),
  setPeerKeyStatus: vi.fn(),
  removePeerKey: vi.fn(),
}));

import StationsView, { resetStationsMemory } from "./StationsView.svelte";
import NewConnectionDialog from "../NewConnectionDialog.svelte";
import { connect, deleteStation, listStations, saveStation, stationInfo, storeStatus, type Station } from "../../lib/api";
import { setLang } from "../../lib/i18n";
import { applyEvent, dialog, logCallFilter, resetTerminal, settings, stationFocus, view } from "../../lib/stores";

const st = (call: string, kind: Station["kind"] = "User", extra: Partial<Station> = {}): Station => ({
  call,
  kind,
  name: "",
  qth: "",
  locator: "",
  email: "",
  website: "",
  notes: "",
  preferred_port: null,
  path: "",
  login_user: "",
  login_method: "none",
  login_auto: true,
  ...extra,
});

const ALLE = [
  st("OE1ABC", "User", { name: "Anna", qth: "Wien" }),
  st("OE1XBB-8", "Mailbox", { name: "Box Wien", preferred_port: 4 }),
];

async function warten() {
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
    await tick();
  }
}

function tippen(el: HTMLInputElement | HTMLTextAreaElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

function waehlen(el: HTMLSelectElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

function abschicken(ziel: HTMLElement) {
  ziel.querySelector("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
}

function knopf(ziel: HTMLElement, text: string): HTMLButtonElement {
  const b = [...ziel.querySelectorAll<HTMLButtonElement>("button")].find((x) => x.textContent?.trim() === text);
  if (!b) throw new Error(`Knopf nicht gefunden: ${text}`);
  return b;
}

describe("StationsView", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | undefined;

  async function oeffnen() {
    app = mount(StationsView, { target: ziel });
    await warten();
  }

  beforeEach(() => {
    setLang("de");
    resetTerminal();
    resetStationsMemory();
    view.set("stations");
    stationFocus.set(null);
    logCallFilter.set("");
    settings.set({
      station: { auto_ssid: true, send_sid: true, default_profile: 1 }, calls: [{ call: "OE2WAO", name: "", locator: "", qth: "", email: "", website: "", note: "", profiles: [{ id: 1, label: "", ssids: [1], ports: [4, 5] }] }],
      ports: [
        { id: 4, name: "AXUDP HAMNET", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47100, local_port: 47101 } },
        { id: 5, name: "AXUDP Test", kind: { type: "axudp", remote_host: "127.0.0.1", remote_port: 47200, local_port: 47201 } },
      ],
      ui: { theme: "system", lang: "de" },
    } as never);
    for (const f of [listStations, stationInfo, saveStation, deleteStation, storeStatus, connect]) vi.mocked(f).mockReset();
    dialog.set({ open: false, remote: "" });
    vi.mocked(storeStatus).mockResolvedValue(null);
    vi.mocked(listStations).mockResolvedValue(ALLE);
    // Zuordnungsregel vereinfacht: genauer Eintrag, sonst der Eintrag ohne SSID.
    vi.mocked(stationInfo).mockImplementation(async (c) => ({
      station: ALLE.find((s) => s.call === c) ?? ALLE.find((s) => s.call === c.split("-")[0]) ?? null,
      stats: { last_ms: null, count: 0 },
      distance_km: null,
      bearing_deg: null,
      compass: null,
    }));
    vi.mocked(deleteStation).mockResolvedValue(undefined);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
    app = undefined;
  });

  it("zurück in die Kontakte: zuletzt gezeigter Kontakt ist wieder gewählt und fokussiert", async () => {
    await oeffnen();
    (ziel.querySelectorAll(".sitem")[1] as HTMLButtonElement).click();
    await warten();
    unmount(app!);
    app = undefined;
    await oeffnen();
    await warten();
    const aktiv = ziel.querySelector<HTMLButtonElement>('.sitem[aria-current="true"]');
    expect(aktiv?.textContent).toContain("OE1XBB-8");
    expect(document.activeElement).toBe(aktiv);
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1XBB-8");
    unmount(app!);
  });

  it("Sprung aus einer anderen Ansicht hat Vorrang vor dem gemerkten Kontakt", async () => {
    await oeffnen();
    (ziel.querySelectorAll(".sitem")[1] as HTMLButtonElement).click();
    await warten();
    unmount(app!);
    app = undefined;
    stationFocus.set({ call: "OE1ABC" });
    await oeffnen();
    await warten();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1ABC");
    unmount(app!);
  });

  it("lädt die Liste und zeigt die Einträge", async () => {
    await oeffnen();
    expect(listStations).toHaveBeenCalledWith("", null);
    const items = [...ziel.querySelectorAll(".sitem")];
    expect(items.map((i) => i.querySelector(".c")?.textContent)).toEqual(["OE1ABC", "OE1XBB-8"]);
    expect(items[0].textContent).toContain("Anna");
    unmount(app!);
  });

  it("Suche und Typfilter rufen listStations auf", async () => {
    await oeffnen();
    tippen(ziel.querySelector("input[type=search]") as HTMLInputElement, "wien");
    await warten();
    expect(listStations).toHaveBeenLastCalledWith("wien", null);
    knopf(ziel, "Mailbox").click();
    await warten();
    expect(listStations).toHaveBeenLastCalledWith("wien", "Mailbox");
    unmount(app!);
  });

  it("Neu öffnet das Formular; ungültiger Locator speichert nicht", async () => {
    await oeffnen();
    knopf(ziel, "Neu").click();
    await warten();
    tippen(ziel.querySelector("#sf-call") as HTMLInputElement, "oe5dxl-7");
    tippen(ziel.querySelector("#sf-loc") as HTMLInputElement, "JN6");
    abschicken(ziel);
    await warten();
    expect(saveStation).not.toHaveBeenCalled();
    expect(ziel.querySelector("[role=alert]")?.textContent).toContain("Locator");
    unmount(app!);
  });

  it("gültiges Formular speichert normalisiert und wählt die Station aus", async () => {
    const gespeichert = st("OE5DXL-7", "Digi", { name: "Dieter", locator: "JN67MW", preferred_port: 5 });
    vi.mocked(saveStation).mockResolvedValue(gespeichert);
    vi.mocked(listStations).mockResolvedValue([...ALLE, gespeichert]);
    await oeffnen();
    knopf(ziel, "Neu").click();
    await warten();
    tippen(ziel.querySelector("#sf-call") as HTMLInputElement, " oe5dxl-7 ");
    waehlen(ziel.querySelector("#sf-kind") as HTMLSelectElement, "Digi");
    tippen(ziel.querySelector("#sf-name") as HTMLInputElement, " Dieter ");
    tippen(ziel.querySelector("#sf-loc") as HTMLInputElement, "jn67mw");
    waehlen(ziel.querySelector("#sf-port") as HTMLSelectElement, "5");
    abschicken(ziel);
    await warten();
    expect(saveStation).toHaveBeenCalledWith(
      st("OE5DXL-7", "Digi", { name: "Dieter", locator: "JN67MW", preferred_port: 5 }),
      null,
    );
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE5DXL-7");
    expect(ziel.querySelector(".sitem[aria-current=true]")).not.toBeNull();
    unmount(app!);
  });

  it("zeigt Fehler des Backends im Formular", async () => {
    vi.mocked(saveStation).mockRejectedValue("Station OE1ABC existiert schon");
    await oeffnen();
    knopf(ziel, "Neu").click();
    await warten();
    tippen(ziel.querySelector("#sf-call") as HTMLInputElement, "OE1ABC");
    abschicken(ziel);
    await warten();
    expect(ziel.querySelector("[role=alert]")?.textContent).toContain("existiert schon");
    unmount(app!);
  });

  it("Bearbeiten übergibt das alte Rufzeichen", async () => {
    vi.mocked(saveStation).mockResolvedValue(st("OE1ABD", "User", { name: "Anna", qth: "Wien" }));
    await oeffnen();
    (ziel.querySelector(".sitem") as HTMLButtonElement).click();
    await warten();
    tippen(ziel.querySelector("#sf-call") as HTMLInputElement, "OE1ABD");
    abschicken(ziel);
    await warten();
    expect(vi.mocked(saveStation).mock.calls[0][1]).toBe("OE1ABC");
    unmount(app!);
  });

  it("stationFocus mit create öffnet das Formular mit Rufzeichen", async () => {
    stationFocus.set({ call: "OE5DXL-7", create: true });
    await oeffnen();
    expect((ziel.querySelector("#sf-call") as HTMLInputElement).value).toBe("OE5DXL-7");
    expect(get(stationFocus)).toBeNull();
    unmount(app!);
  });

  it("stationFocus mit Vorlage belegt die Felder vor, Rufzeichen aus dem Sprung", async () => {
    const vorlage = { ...st("OE5DXL", "Digi"), name: "Rudi", qth: "Linz", notes: "Knoten" };
    stationFocus.set({ call: "OE5DXL-7", create: true, template: vorlage });
    await oeffnen();
    expect((ziel.querySelector("#sf-call") as HTMLInputElement).value).toBe("OE5DXL-7");
    const werte = [...ziel.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea")].map((e) => e.value);
    expect(werte).toContain("Rudi");
    expect(werte).toContain("Linz");
    expect(werte).toContain("Knoten");
    unmount(app!);
  });

  it("stationFocus ohne create wählt die Station aus", async () => {
    stationFocus.set({ call: "OE1XBB-8" });
    await oeffnen();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1XBB-8");
    expect(ziel.querySelector(".sitem[aria-current=true] .c")?.textContent).toBe("OE1XBB-8");
    unmount(app!);
  });

  it("stationFocus ohne create folgt der Zuordnungsregel (OE5DXL-7 → OE5DXL)", async () => {
    vi.mocked(listStations).mockResolvedValue([st("OE5DXL", "Digi")]);
    vi.mocked(stationInfo).mockImplementation(async (c) => ({
      station: c === "OE5DXL" || c === "OE5DXL-7" ? st("OE5DXL", "Digi") : null,
      stats: { last_ms: null, count: 0 },
      distance_km: null,
      bearing_deg: null,
      compass: null,
    }));
    stationFocus.set({ call: "OE5DXL-7" });
    await oeffnen();
    expect(stationInfo).toHaveBeenCalledWith("OE5DXL-7");
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE5DXL");
    expect(ziel.querySelector(".sitem[aria-current=true] .c")?.textContent).toBe("OE5DXL");
    expect((ziel.querySelector("#sf-call") as HTMLInputElement).value).toBe("OE5DXL");
    unmount(app!);
  });

  it("ohne Datenbank: Hinweis über alle Spalten", async () => {
    vi.mocked(storeStatus).mockResolvedValue("C:/sehr/langer/pfad/hamterm.db");
    await oeffnen();
    const n = ziel.querySelector(".v-stationen > .note");
    expect(n?.classList.contains("sv-note")).toBe(true);
    expect(n?.textContent).toContain("hamterm.db");
    unmount(app!);
  });

  it("Löschen fragt im UI nach und löscht erst nach Bestätigung", async () => {
    const confirm = vi.spyOn(window, "confirm");
    await oeffnen();
    (ziel.querySelector(".sitem") as HTMLButtonElement).click();
    await warten();
    knopf(ziel, "Löschen").click();
    await warten();
    expect(deleteStation).not.toHaveBeenCalled();
    expect(ziel.querySelector("[role=alertdialog]")?.textContent).toContain("OE1ABC");
    knopf(ziel, "Endgültig löschen").click();
    await warten();
    expect(deleteStation).toHaveBeenCalledWith("OE1ABC");
    expect(confirm).not.toHaveBeenCalled();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    unmount(app!);
  });

  it("Escape verwirft die Rückfrage, der Fokus kehrt zurück", async () => {
    await oeffnen();
    (ziel.querySelector(".sitem") as HTMLButtonElement).click();
    await warten();
    knopf(ziel, "Löschen").click();
    await warten();
    const ask = ziel.querySelector("[role=alertdialog]") as HTMLElement;
    expect(ask.contains(document.activeElement)).toBe(true);
    ask.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    expect(document.activeElement?.textContent?.trim()).toBe("Löschen");
    expect(deleteStation).not.toHaveBeenCalled();
    unmount(app!);
  });

  it("Verbinden öffnet den Dialog hier; ins Terminal erst nach erfolgreichem Verbinden", async () => {
    vi.mocked(connect).mockResolvedValue(7);
    await oeffnen();
    (ziel.querySelectorAll(".sitem")[1] as HTMLButtonElement).click();
    await warten();
    knopf(ziel, "Verbinden").click();
    await warten();
    expect(get(dialog)).toEqual({ open: true, remote: "OE1XBB-8", port: 4 });
    expect(get(view)).toBe("stations");
    const d = ziel.querySelector("[role=dialog]") as HTMLElement;
    expect(d).not.toBeNull();
    d.querySelector("form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(connect).toHaveBeenCalledWith(4, 1, "OE1XBB-8", "");
    expect(get(view)).toBe("terminal");
    expect(get(dialog).open).toBe(false);
    unmount(app!);
  });

  it("Verbinden: Abbrechen im Dialog bleibt in der Stationsansicht", async () => {
    await oeffnen();
    (ziel.querySelectorAll(".sitem")[1] as HTMLButtonElement).click();
    await warten();
    knopf(ziel, "Verbinden").click();
    await warten();
    knopf(ziel.querySelector("[role=dialog]") as HTMLElement, "Abbrechen").click();
    await warten();
    expect(get(dialog).open).toBe(false);
    expect(get(view)).toBe("stations");
    expect(connect).not.toHaveBeenCalled();
    unmount(app!);
  });

  it("Verbinden: Fehler beim Verbinden bleibt im Dialog und in der Stationsansicht", async () => {
    vi.mocked(connect).mockRejectedValue("Port nicht bereit");
    await oeffnen();
    (ziel.querySelectorAll(".sitem")[1] as HTMLButtonElement).click();
    await warten();
    knopf(ziel, "Verbinden").click();
    await warten();
    ziel.querySelector("[role=dialog] form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await warten();
    expect(get(dialog).open).toBe(true);
    expect(get(view)).toBe("stations");
    unmount(app!);
  });

  it("Wechsel zu einem anderen Eintrag mit ungespeicherten Änderungen fragt nach", async () => {
    await oeffnen();
    const items = () => ziel.querySelectorAll<HTMLButtonElement>(".sitem");
    items()[0].click();
    await warten();
    tippen(ziel.querySelector("#sf-name") as HTMLInputElement, "Anna Maria");
    await warten();
    items()[1].click();
    await warten();
    const frage = ziel.querySelector("[role=alertdialog]");
    expect(frage?.textContent).toContain("verwerfen");
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1ABC");
    // Abbrechen: Eingabe bleibt.
    (ziel.querySelector("[data-action=unsaved-no]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    expect((ziel.querySelector("#sf-name") as HTMLInputElement).value).toBe("Anna Maria");
    // Neu: ebenfalls Rückfrage; Verwerfen öffnet das leere Formular.
    knopf(ziel, "Neu").click();
    await warten();
    (ziel.querySelector("[data-action=unsaved-yes]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("Neue Station");
    expect((ziel.querySelector("#sf-call") as HTMLInputElement).value).toBe("");
    unmount(app!);
  });

  it("ohne Änderungen wechselt der Eintrag ohne Rückfrage; zurückgesetzte Eingabe zählt nicht", async () => {
    await oeffnen();
    const items = () => ziel.querySelectorAll<HTMLButtonElement>(".sitem");
    items()[0].click();
    await warten();
    const n = ziel.querySelector("#sf-name") as HTMLInputElement;
    tippen(n, "X");
    tippen(n, "Anna");
    await warten();
    items()[1].click();
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1XBB-8");
    unmount(app!);
  });

  it("Rückfrage: Fokus auf Abbrechen, Escape schließt sie und behält die Eingabe", async () => {
    await oeffnen();
    const items = () => ziel.querySelectorAll<HTMLButtonElement>(".sitem");
    items()[0].click();
    await warten();
    tippen(ziel.querySelector("#sf-name") as HTMLInputElement, "Anna Maria");
    await warten();
    items()[1].click();
    await warten();
    const frage = ziel.querySelector("[role=alertdialog]") as HTMLElement;
    expect(document.activeElement).toBe(ziel.querySelector("[data-action=unsaved-no]"));
    frage.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1ABC");
    expect((ziel.querySelector("#sf-name") as HTMLInputElement).value).toBe("Anna Maria");
    unmount(app!);
  });

  it("nach dem Speichern einer bearbeiteten Station wechselt der Eintrag ohne Rückfrage", async () => {
    vi.mocked(saveStation).mockResolvedValue(st("OE1ABC", "User", { name: "Anna Maria", qth: "Wien" }));
    await oeffnen();
    const items = () => ziel.querySelectorAll<HTMLButtonElement>(".sitem");
    items()[0].click();
    await warten();
    tippen(ziel.querySelector("#sf-name") as HTMLInputElement, "Anna Maria");
    abschicken(ziel);
    await warten();
    expect(saveStation).toHaveBeenCalled();
    items()[1].click();
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1XBB-8");
    unmount(app!);
  });

  it("nach dem Speichern einer neuen Station wechselt der Eintrag ohne Rückfrage", async () => {
    const neu = st("OE5DXL", "User", { name: "Dieter" });
    vi.mocked(saveStation).mockResolvedValue(neu);
    vi.mocked(listStations).mockResolvedValue([...ALLE, neu]);
    await oeffnen();
    knopf(ziel, "Neu").click();
    await warten();
    tippen(ziel.querySelector("#sf-call") as HTMLInputElement, "OE5DXL");
    tippen(ziel.querySelector("#sf-name") as HTMLInputElement, "Dieter");
    abschicken(ziel);
    await warten();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE5DXL");
    (ziel.querySelectorAll<HTMLButtonElement>(".sitem")[0]).click();
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).toBeNull();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1ABC");
    unmount(app!);
  });

  it("Sprung aus einer anderen Ansicht fragt bei ungespeicherten Änderungen nach", async () => {
    await oeffnen();
    (ziel.querySelector(".sitem") as HTMLButtonElement).click();
    await warten();
    tippen(ziel.querySelector("#sf-qth") as HTMLInputElement, "Graz");
    await warten();
    stationFocus.set({ call: "OE1XBB-8" });
    await warten();
    expect(ziel.querySelector("[role=alertdialog]")).not.toBeNull();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1ABC");
    (ziel.querySelector("[data-action=unsaved-yes]") as HTMLButtonElement).click();
    await warten();
    expect(ziel.querySelector(".inf-call")?.textContent).toBe("OE1XBB-8");
    unmount(app!);
  });

  it("der Verbindungsdialog wählt den bevorzugten Port vor", async () => {
    dialog.set({ open: true, remote: "OE1XBB-8", port: 5 });
    const d = document.body.appendChild(document.createElement("div"));
    const a = mount(NewConnectionDialog, { target: d });
    await warten();
    expect((d.querySelector("#nc-port") as HTMLSelectElement).value).toBe("5");
    unmount(a);
  });

  it("Verbindungen im Logbuch setzt Filter und Ansicht", async () => {
    await oeffnen();
    (ziel.querySelector(".sitem") as HTMLButtonElement).click();
    await warten();
    knopf(ziel, "Verbindungen im Logbuch").click();
    expect(get(logCallFilter)).toBe("OE1ABC");
    expect(get(view)).toBe("log");
    unmount(app!);
  });

  it("storeStatus mit Fehlertext zeigt einen Hinweis statt der Liste", async () => {
    vi.mocked(storeStatus).mockResolvedValue("Datenbank gesperrt");
    await oeffnen();
    expect(ziel.querySelector(".note")?.textContent).toContain("Datenbank gesperrt");
    expect(ziel.querySelector(".sitem")).toBeNull();
    expect(listStations).not.toHaveBeenCalled();
    unmount(app!);
  });

  it("Ladefehler der Liste wird angezeigt", async () => {
    vi.mocked(listStations).mockRejectedValue("kaputt");
    await oeffnen();
    expect(ziel.querySelector(".note")?.textContent).toContain("kaputt");
    unmount(app!);
  });

  it("lädt die Liste neu, wenn Stationsdaten einer Gegenstelle übernommen wurden", async () => {
    await oeffnen();
    expect(listStations).toHaveBeenCalledTimes(1);
    vi.mocked(listStations).mockResolvedValue([...ALLE, st("OE5DXL", "User", { name: "Rudi" })]);
    applyEvent({ type: "PeerInfoResult", id: 1, call: "OE5DXL", outcome: { kind: "Merged", entry: "OE5DXL", created: true, changed: ["name"] } });
    await warten();
    expect(vi.mocked(listStations).mock.calls.length).toBeGreaterThan(1);
    expect([...ziel.querySelectorAll(".sitem .c")].map((c) => c.textContent)).toContain("OE5DXL");
    unmount(app!);
    // Geschlossene Ansicht lädt nicht mehr.
    const vorher = vi.mocked(listStations).mock.calls.length;
    applyEvent({ type: "PeerInfoResult", id: 1, call: "OE5DXL", outcome: { kind: "Merged", entry: "OE5DXL", created: false, changed: ["qth"] } });
    await warten();
    expect(vi.mocked(listStations).mock.calls.length).toBe(vorher);
  });
});
