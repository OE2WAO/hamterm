import { describe, expect, it } from "vitest";
import { get } from "svelte/store";
import { setLang, t } from "./i18n";
import {
  channelPorts,
  deviceText,
  modemOffReason,
  modemText,
  openSessionsOn,
  portAddress,
  portCallsText,
  portDetail,
  portFailed,
  portLabel,
  portReconnecting,
  extModemText,
  framePorts,
  soundBase,
  tncText,
} from "./portStatus";
import type { DeviceReport, PortKind, PortSettings } from "./api";

describe("Portstatus", () => {
  it("belegt: eigener Text mit Portnummer, übersetzt", () => {
    setLang("de");
    expect(portLabel({ Busy: 47101 }, get(t))).toBe("Belegt");
    expect(portDetail({ Busy: 47101 }, get(t))).toContain("47101 ist belegt oder gesperrt");
    setLang("en");
    expect(portDetail({ Busy: 47101 }, get(t))).toContain("47101 is in use or blocked");
    setLang("de");
  });
  it("Fehler: Text der Engine, bereit: leer", () => {
    expect(portLabel({ Error: "x" }, get(t))).toBe("Fehler");
    expect(portDetail({ Error: "Gegenstelle nicht auflösbar" }, get(t))).toBe("Gegenstelle nicht auflösbar");
    expect(portDetail("Up", get(t))).toBe("");
  });
  it("erneuter Versuch nur bei ausgefallenem Port", () => {
    expect(portFailed(undefined)).toBe(false);
    expect(portFailed("Up")).toBe(false);
    expect(portFailed({ Busy: 1 })).toBe(true);
    expect(portFailed({ Error: "x" })).toBe(true);
  });
  it("getrennt, verbinde neu: eigener Text, Grund als Detail, kein erneuter Versuch", () => {
    setLang("de");
    const st = { Reconnecting: "Gerät COM5 nicht gefunden" };
    expect(portLabel(st, get(t))).toBe("getrennt, verbinde neu …");
    expect(portDetail(st, get(t))).toBe("Gerät COM5 nicht gefunden");
    expect(portFailed(st)).toBe(false);
    expect(portReconnecting(st)).toBe(true);
    expect(portReconnecting("Up")).toBe(false);
    expect(portReconnecting({ Error: "x" })).toBe(false);
    setLang("en");
    expect(portLabel(st, get(t))).toBe("disconnected, reconnecting …");
    setLang("de");
  });
  it("Adresse je Art", () => {
    expect(portAddress({ type: "axudp", remote_host: "44.1.2.3", remote_port: 93, local_port: 94 })).toBe("44.1.2.3:93");
    expect(portAddress({ type: "kiss_tcp", host: "127.0.0.1", port: 8001, channel: 0 })).toBe("127.0.0.1:8001");
    expect(
      portAddress({ type: "kiss_serial", device: "/dev/ttyACM0", baud: 9600, channel: 0, init: "none", init_lines: [], exit_kiss: false }),
    ).toBe("/dev/ttyACM0");
  });
  it("Soundkarte und weiteres Modem: Adresse nennt Gerät bzw. Modem", () => {
    const m = { mode: "fsk" as const, baud: 9600, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 };
    expect(portAddress({ type: "soundcard_modem", base: 1, modem: m, tx_level: 50, txdelay_ms: 200, txtail_ms: 30 })).toBe("FSK 9600 Bd");
    expect(modemText("afsk1200")).toBe("AFSK 1200 Bd");
    expect(modemText({ ...m, mode: "afsk", baud: 300 })).toBe("AFSK 300 Bd");
  });
});

describe("Gerätemeldung und TNC-Parameter", () => {
  const leer: DeviceReport = { model: null, firmware: null, radio_baud: null, band: null, busy: null, tnc_on: null };
  it("Gerätemeldung TH-D75: alle Angaben, abgelehnt mit Hinweis", () => {
    setLang("de");
    const d: DeviceReport = { model: "TH-D75", firmware: "1.03", radio_baud: 9600, band: 0, busy: false, tnc_on: true };
    expect(deviceText(d, get(t))).toBe("TH-D75 1.03 · 9600 Bd · Band A · Kanal frei · TNC bereit");
    expect(deviceText({ ...d, band: 1, busy: true, tnc_on: false }, get(t))).toBe(
      "TH-D75 1.03 · 9600 Bd · Band B · Kanal belegt · TNC abgelehnt – Funkgerät neu starten",
    );
    expect(deviceText(leer, get(t))).toBe("");
    expect(deviceText(undefined, get(t))).toBe("");
  });
  it("TNC-Parameter: gesendete Werte oder Werte des Geräts", () => {
    setLang("de");
    const k: PortKind = {
      type: "kiss_tcp",
      host: "127.0.0.1",
      port: 8001,
      channel: 0,
      tnc: { use_device: false, txdelay_ms: 300, persist: 63, slottime_ms: 100, txtail_ms: 10, full_duplex: true },
    };
    expect(tncText(k, get(t))).toBe("TX-Delay 300 ms · P 63 · Slot 100 ms · Tail 10 ms · Vollduplex");
    expect(tncText({ ...k, tnc: undefined }, get(t))).toContain("Werte des Geräts");
    expect(tncText({ type: "axudp", remote_host: "h", remote_port: 1, local_port: 2 }, get(t))).toBe("");
  });
  it("TNC-Parameter des weiteren Modems: nur TXDELAY und TXTAIL", () => {
    setLang("de");
    const m = { mode: "fsk" as const, baud: 9600, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 };
    expect(tncText({ type: "soundcard_modem", base: 1, modem: m, tx_level: 50, txdelay_ms: 200, txtail_ms: 30 }, get(t))).toBe(
      "TX-Delay 200 ms · Tail 30 ms",
    );
  });
});

describe("Rufzeichen auf dem Port", () => {
  const s = (ports: number[]) =>
    ({ station: { default_profile: 1 }, calls: [{ call: "OE2WAO", profiles: [{ id: 1, label: "", ssids: [0, 1], ports }] }] }) as never;
  it("Port ohne Unterkonfiguration zeigt Hinweis", () => {
    setLang("de");
    expect(portCallsText(s([2]), 1, get(t))).toBe("kein Rufzeichen zugeordnet");
  });
  it("Kurzliste der Unterkonfigurationen", () => {
    setLang("de");
    expect(portCallsText(s([1]), 1, get(t))).toBe("OE2WAO (0–1)");
  });
});

describe("Soundkanal", () => {
  const link = { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 };
  const sc = (id: number, enabled = true): PortSettings => ({
    id,
    name: `SC${id}`,
    enabled,
    kind: {
      type: "soundcard",
      input_device: "In",
      output_device: "Out",
      channel: "mono",
      modem: "afsk1200",
      tx_level: 50,
      ptt: "none",
      ptt_device: "",
      civ_address: 164,
      civ_baud: 115200,
    },
    link,
    tx_charset: "Utf8",
  });
  const md = (id: number, base: number): PortSettings => ({
    id,
    name: `M${id}`,
    kind: { type: "soundcard_modem", base, modem: { mode: "fsk", baud: 9600, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 }, tx_level: 50, txdelay_ms: 200, txtail_ms: 30 },
    link,
    tx_charset: "Utf8",
  });
  const udp: PortSettings = { id: 9, name: "U", kind: { type: "axudp", remote_host: "h", remote_port: 1, local_port: 2 }, link, tx_charset: "Utf8" };

  it("Ports eines Kanals und offene Verbindungen darauf", () => {
    const alle = [sc(1), md(2, 1), md(3, 1), sc(4), md(5, 4), udp];
    expect(channelPorts(alle[1], alle).sort()).toEqual([1, 2, 3]);
    expect(channelPorts(alle[0], alle).sort()).toEqual([1, 2, 3]);
    expect(channelPorts(udp, alle)).toEqual([9]);
    expect(soundBase(alle[4])).toBe(4);
    expect(soundBase(udp)).toBeNull();
    const sitzungen = [
      { port: 1, state: "Connected" },
      { port: 3, state: "Connecting" },
      { port: 3, state: "Disconnected" },
      { port: 4, state: "Connected" },
    ];
    expect(openSessionsOn([1, 2, 3], sitzungen)).toBe(2);
  });

  it("Grund, warum ein weiteres Modem aus ist", () => {
    setLang("de");
    const tr = get(t);
    expect(modemOffReason(md(2, 1), [sc(1, false), md(2, 1)], tr)).toBe("Grundport „SC1“ ist ausgeschaltet");
    expect(modemOffReason(md(2, 1), [md(2, 1)], tr)).toBe("Grundport 1 fehlt");
    expect(modemOffReason(md(2, 1), [sc(1), md(2, 1)], tr)).toBe("");
    expect(modemOffReason({ ...md(2, 1), enabled: false }, [sc(1, false)], tr)).toBe("");
    expect(modemOffReason(sc(1, false), [sc(1, false)], tr)).toBe("");
  });
});

describe("externes Modem", () => {
  const kind: PortKind = {
    type: "external_modem", modem: "ardop", host: "127.0.0.1", port: 8515, bandwidth: 500, attempts: 5, listen: false,
    ptt: "none", ptt_device: "", civ_address: 164, civ_baud: 115200, ptt_gpio: 3, program: "", args: "",
  };

  it("Adresse mit Modemtyp, keine TNC-Parameter", () => {
    expect(portAddress(kind)).toBe("ARDOP 127.0.0.1:8515");
    expect(portAddress({ ...kind, modem: "vara_fm" })).toBe("VARA FM 127.0.0.1:8515");
    expect(tncText(kind, get(t))).toBe("");
  });

  it("Zustand als Zeile", () => {
    setLang("de");
    const tr = get(t);
    expect(extModemText({ remote: "N1CALL", bandwidth: 500, busy: true, buffer: 12 }, tr)).toBe(
      "Verbunden mit N1CALL · 500 Hz · Kanal belegt · Sendepuffer 12 Byte",
    );
    expect(extModemText({ remote: null, bandwidth: null, busy: false, buffer: 0 }, tr)).toBe("Kanal frei · Sendepuffer 0 Byte");
  });

  it("APRS über Funk zählt keine Modemports", () => {
    const ports = [{ id: 1, kind }, { id: 2, kind: { type: "axudp" } }] as never;
    expect(framePorts([1], ports)).toEqual([]);
    expect(framePorts([1, 2], ports)).toEqual([2]);
  });
});
