import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mount, tick, unmount } from "svelte";
import { get } from "svelte/store";

vi.mock("../../lib/api", () => ({
  saveSettings: vi.fn(() => Promise.resolve()),
  aprsPasscodeCheck: vi.fn(() => Promise.resolve(null)),
  setStationSecret: vi.fn(() => Promise.resolve()),
  revealStationSecret: vi.fn(() => Promise.resolve(null)),
  aprsNetStatus: vi.fn(() => Promise.resolve({ state: "off", addr: null, verified: false, retry_ms: null, missing: [] })),
  aprsNetRelogin: vi.fn(() => Promise.resolve()),
  renderTextPreview: vi.fn((t: string) => Promise.resolve({ text: t.replace("%myname%", "Jürgen"), unknown: [] })),
}));

import AprsConnPanel from "./AprsConnPanel.svelte";
import { aprsNetRelogin, aprsPasscodeCheck, revealStationSecret, saveSettings, setStationSecret, type Settings } from "../../lib/api";
import { aprsDefaults, aprsPickPosition } from "../../lib/aprs";
import { setLang } from "../../lib/i18n";
import { aprsNet, loadSettings, view } from "../../lib/stores";
import type { AprsNetStatus } from "../../lib/api";
import { readFileSync } from "node:fs";

const basis = (aprs: Partial<NonNullable<Settings["aprs"]>> = {}): Settings =>
  ({
    station: { auto_ssid: true, send_sid: true, default_profile: 1 },
    calls: [
      {
        call: "OE2WAO",
        name: "",
        locator: "",
        qth: "",
        email: "",
        website: "",
        note: "",
        profiles: [{ id: 1, label: "", ssids: [0, 9], ports: [1] }],
      },
    ],
    ports: [
      { id: 1, name: "2m", kind: { type: "kiss_tcp", host: "localhost", port: 8001, channel: 0 } },
      { id: 2, name: "HAMNET", kind: { type: "axudp", remote_host: "x", remote_port: 93, local_port: 93 } },
    ],
    ui: { theme: "system", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang: "de", date_format: "auto" },
    monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
    diagnostics: { log_level: "info" },
    notify: { flash: true, toast: false, badge: false, sound: false },
    incoming: { accept: "all", focus_tab: false },
    texts: { ctext_known: { enabled: true, text: "" }, ctext_unknown: { enabled: true, text: "" } },
    aprs: { ...aprsDefaults(), profile: 1, ...aprs },
  }) as unknown as Settings;

async function warten() {
  for (let i = 0; i < 8; i++) {
    await Promise.resolve();
    await tick();
  }
}
function aendern(el: HTMLInputElement | HTMLSelectElement, v: string) {
  el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
}
const q = <T extends Element = HTMLInputElement>(sel: string) => document.querySelector(sel) as T;
const gespeichert = () => vi.mocked(saveSettings).mock.calls.at(-1)![0] as Settings;

describe("AprsConnPanel", () => {
  let ziel: HTMLElement;
  let app: ReturnType<typeof mount> | null = null;
  const einhaengen = () => (app = mount(AprsConnPanel, { target: ziel }));
  afterEach(() => {
    aprsPickPosition.set(false);
    view.set("settings");
  });
  beforeEach(() => {
    if (app) unmount(app);
    app = null;
    setLang("de");
    for (const f of [saveSettings, aprsPasscodeCheck, setStationSecret, revealStationSecret, aprsNetRelogin]) vi.mocked(f).mockClear();
    vi.mocked(revealStationSecret).mockImplementation(() => Promise.resolve(null));
    vi.mocked(saveSettings).mockImplementation(() => Promise.resolve());
    vi.mocked(aprsPasscodeCheck).mockImplementation(() => Promise.resolve(null));
    aprsPickPosition.set(false);
    document.body.innerHTML = "";
    ziel = document.body.appendChild(document.createElement("div"));
  });

  it("Ports: Empfangen/Senden je Port, Hinweis bei nicht zugeordnetem Sendeport", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("#aprs-rx-2").click();
    await warten();
    expect(gespeichert().aprs?.rx_ports).toEqual([2]);
    expect(q("[data-hint='aprs-port-unassigned']")).toBeNull();
    q("#aprs-tx-2").click();
    await warten();
    expect(gespeichert().aprs?.tx_ports).toEqual([2]);
    expect(q("[data-hint='aprs-port-unassigned']")?.textContent).toContain("HAMNET");
  });

  it("net section edits servers", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("[data-net-up='1']").click();
    await warten();
    expect(gespeichert().aprs?.net_servers.map((x) => x.addr)).toEqual(["euro.aprs2.net:14580", "aprs.oe2xzr.hamnet.radio:14580"]);
    q("[data-net-switch='1']").click();
    await warten();
    expect(gespeichert().aprs?.net_servers.map((x) => x.enabled)).toEqual([true, false]);
    aendern(q("#aprs-net-new"), "rotate.aprs2.net");
    await warten();
    expect(gespeichert().aprs?.net_servers.map((x) => x.addr)).toEqual(["euro.aprs2.net:14580", "aprs.oe2xzr.hamnet.radio:14580", "rotate.aprs2.net"]);
    q("[data-net-remove='0']").click();
    await warten();
    expect(gespeichert().aprs?.net_servers).toHaveLength(2);
    // Knopf „Hinzufügen“ übernimmt das Feld; leeres Feld fügt nichts hinzu.
    const n = vi.mocked(saveSettings).mock.calls.length;
    q<HTMLButtonElement>("[data-net-add]").click();
    await warten();
    expect(vi.mocked(saveSettings).mock.calls.length).toBe(n);
    q("#aprs-net-new").value = " austria.aprs2.net ";
    q<HTMLButtonElement>("[data-net-add]").click();
    await warten();
    expect(gespeichert().aprs?.net_servers.map((x) => x.addr).at(-1)).toBe("austria.aprs2.net");
    expect(q("#aprs-net-new").value).toBe("");
    expect(q("[data-net-add]").textContent).toBe("Hinzufügen");
  });

  it("net fields save switch, radius, filter and beacon", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    q("#aprs-net-on").click();
    await warten();
    expect(gespeichert().aprs?.net_enabled).toBe(true);
    aendern(q("#aprs-net-radius"), "300");
    await warten();
    expect(gespeichert().aprs?.net_radius_km).toBe(300);
    aendern(q("#aprs-net-filter"), "p/OE");
    await warten();
    expect(gespeichert().aprs?.net_filter).toBe("p/OE");
    q("#aprs-net-beacon").click();
    await warten();
    expect(gespeichert().aprs?.net_beacon).toBe(false);
  });

  it("net radius outside 1-2000 or empty is not saved", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    for (const v of ["", "0", "2001", "1.5"]) {
      aendern(q("#aprs-net-radius"), v);
      await warten();
      expect(saveSettings, v).not.toHaveBeenCalled();
      expect(q("[data-error='aprs-net-radius']"), v).not.toBeNull();
    }
    aendern(q("#aprs-net-radius"), "2000");
    await warten();
    expect(gespeichert().aprs?.net_radius_km).toBe(2000);
  });

  it("net status texts", async () => {
    loadSettings(basis());
    einhaengen();
    await warten();
    const status = (s: Partial<AprsNetStatus>) => {
      aprsNet.set({ state: "off", addr: null, verified: false, retry_ms: null, missing: [], ...s });
      return tick().then(() => q<HTMLElement>("[data-net-status]").textContent!.trim());
    };
    expect(await status({})).toBe("NET: aus");
    expect(await status({ state: "connecting", addr: "euro.aprs2.net:14580" })).toBe("NET: verbinde euro.aprs2.net…");
    expect(await status({ state: "connected", addr: "euro.aprs2.net:14580", verified: true })).toBe("NET: euro.aprs2.net verbunden");
    expect(await status({ state: "connected", addr: "euro.aprs2.net:14580", verified: false })).toBe("NET: euro.aprs2.net verbunden, nur Empfang (Passcode)");
    expect(await status({ state: "waiting", retry_ms: 30000 })).toBe("NET: kein Server erreichbar, nächster Versuch in 30 s");
    expect(await status({ state: "missing", missing: ["call", "position_or_filter"] })).toBe("NET: noch nicht eingerichtet (Rufzeichen, Position oder Filter)");
  });

  it("no net text mentions Internet", () => {
    for (const lg of ["de", "en", "it", "es", "fr"]) {
      const d = JSON.parse(readFileSync(`src/lib/i18n/${lg}.json`, "utf8")) as Record<string, string>;
      const keys = Object.keys(d).filter((k) => /^(aps|aprs)_net/.test(k));
      expect(keys.length).toBeGreaterThan(10);
      for (const k of keys) expect(d[k], `${lg}.${k}`).not.toMatch(/internet/i);
    }
  });
});

describe("AprsConnPanel: Modemports", () => {
  const mitModem = (aprs: Partial<NonNullable<Settings["aprs"]>> = {}): Settings => {
    const s = basis(aprs);
    s.ports.push({ id: 3, name: "KW", kind: { type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515 } } as never);
    return s;
  };
  let app: ReturnType<typeof mount> | null = null;
  beforeEach(() => {
    if (app) unmount(app);
    setLang("de");
    vi.mocked(saveSettings).mockClear();
    document.body.innerHTML = "";
  });
  const einhaengen = () => (app = mount(AprsConnPanel, { target: document.body.appendChild(document.createElement("div")) }));

  it("Empfangen und Senden sind für Modemports nicht wählbar", async () => {
    loadSettings(mitModem());
    einhaengen();
    await warten();
    expect(q("#aprs-rx-3").disabled).toBe(true);
    expect(q("#aprs-tx-3").disabled).toBe(true);
    expect(q("[data-port-row='3']").textContent).toContain("Externes Modem");
    expect(q("[data-hint='aprs-port-modem']")).toBeNull();
  });

  it("gespeicherter Modemport: Hinweis, Haken nur noch entfernbar", async () => {
    loadSettings(mitModem({ tx_ports: [3] }));
    einhaengen();
    await warten();
    expect(q("#aprs-tx-3").disabled).toBe(false);
    expect(q("#aprs-rx-3").disabled).toBe(true);
    expect(q("[data-hint='aprs-port-modem']").textContent).toContain("KW");
    expect(q("[data-hint='aprs-port-unassigned']")).toBeNull();
    q("#aprs-tx-3").click();
    await warten();
    expect(gespeichert().aprs?.tx_ports).toEqual([]);
  });
});
