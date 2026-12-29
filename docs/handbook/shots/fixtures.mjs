// Beispieldaten der Bilder: nur OE0-Rufzeichen (nicht vergeben) und Dokumentationsadressen.
import { readFileSync } from "node:fs";

const VERSION = JSON.parse(readFileSync(new URL("../../../ui/package.json", import.meta.url), "utf8")).version;

const link = { paclen: 256, maxframe: 4, n2: 10, t1_init_ms: 3000, t1_min_ms: 1000, t1_max_ms: 30000, t3_ms: 180000, radio_baud: 1200 };
const tnc = (use_device, txtail_ms) => ({ use_device, txdelay_ms: 300, persist: 63, slottime_ms: 100, txtail_ms, full_duplex: false });

export const PORTS = [
  {
    id: 1,
    name: "HAMNET",
    enabled: true,
    kind: { type: "axudp", remote_host: "44.143.40.90", remote_port: 10094, local_port: 10094, keepalive: true },
    link,
    tx_charset: "Windows1252",
  },
  {
    id: 2,
    name: "Direwolf",
    enabled: true,
    kind: { type: "kiss_tcp", host: "127.0.0.1", port: 8001, channel: 0, tnc: tnc(true, 10) },
    link,
    tx_charset: "Windows1252",
  },
  {
    id: 3,
    name: "TH-D75",
    enabled: true,
    kind: {
      type: "kiss_serial",
      device: "COM5",
      baud: 9600,
      channel: 0,
      init: "kenwood_tn",
      init_lines: [],
      exit_kiss: false,
      data_band: 0,
      tnc: tnc(true, 10),
    },
    link,
    tx_charset: "Windows1252",
  },
  {
    id: 4,
    name: "IC-705",
    enabled: true,
    kind: {
      type: "soundcard",
      input_device: "USB Audio CODEC (IN)",
      output_device: "USB Audio CODEC (OUT)",
      channel: "mono",
      modem: { mode: "afsk", baud: 1200, afsk_mid_hz: 1700, afsk_shift_hz: 1000, scrambler: true, fx25: 0 },
      tx_level: 50,
      ptt: "civ",
      ptt_device: "COM7",
      civ_address: 0xa4,
      civ_baud: 115200,
      ptt_gpio: 3,
      tnc: tnc(false, 50),
    },
    link,
    tx_charset: "Windows1252",
  },
];

export function settings(lang, ports = PORTS) {
  const ids = ports.map((p) => p.id);
  return {
    station: { auto_ssid: true, send_sid: true, default_profile: 1 },
    calls: [
      {
        call: "OE0AAA",
        name: "",
        locator: "JN67",
        qth: "",
        email: "",
        website: "",
        note: "",
        profiles: [{ id: 1, label: "", ssids: [0, 1, 2, 3, 4], ports: ids }],
      },
    ],
    ports,
    ui: { theme: "light", accent: "", colors: {}, font: "IBM Plex Mono", size: 14, density: "normal", lang, date_format: "auto" },
    monitor: { time: true, hex: false, info: true, ui: true, status: true, debug: false, details: true, dock_open: true },
    diagnostics: { log_level: "info" },
    notify: { flash: true, toast: false, badge: false, sound: false },
    incoming: { accept: "all", focus_tab: false },
    texts: { ctext_known: { enabled: true, text: CTEXT_KNOWN }, ctext_unknown: { enabled: true, text: "" } },
  };
}

const contact = (call, kind, name, qth, locator) => ({
  station: { call, kind, name, qth, locator, email: "", website: "", notes: "", preferred_port: 1, path: "", login_user: "", login_method: "none", login_auto: false },
  stats: { last_ms: Date.UTC(2026, 10, 14, 17, 20), count: 12 },
  distance_km: 24.6,
  bearing_deg: 48,
  compass: "NE",
});
const MAILBOX_INFO = contact("OE0XBB-8", "Mailbox", "Testbox", "", "JN68");
const USER_INFO = contact("OE0BBB", "User", "Anna", "", "JN68");

/** Vorschau der Begrüßung, wie sie der Kern für bekannte Stationen liefert. */
const TEXT_PREVIEW = {
  text: `Hello Max, welcome to OE0AAA (hamterm ${VERSION}).\nLast connection: 14.11.2026 18:20\n`,
  unknown: [],
};
const CTEXT_KNOWN = "Hello %name%, welcome to %mycall% (hamterm %version%).\nLast connection: %last_conn%\n";

/** Antworten der Brücke je Tauri-Befehl. */
export function commands(lang, ports, dock = true) {
  const s = settings(lang, ports);
  s.monitor.dock_open = dock;
  return {
    get_settings: s,
    start_events: null,
    startup_notes: [],
    "plugin:event|unlisten": null,
    "plugin:app|version": VERSION,
    mail_status: {
      running: false,
      last_ok_ms: null,
      last_report: null,
      counts: { inbox_unread: 0, outbox: 0, boards: [] },
      enabled: false,
      has_password: false,
      note: null,
    },
    mail_overview: [],
    aprs_stations: [],
    aprs_messages: [],
    aprs_beacon_status: { state: "off" },
    aprs_bulletins: [],
    aprs_objects: [],
    aprs_routes: [],
    load_tabs: null,
    put_tabs: null,
    save_settings: null,
    station_key_info: { fingerprint: "4K7Q 9M2X WAHD 6TPA", created_ms: Date.UTC(2026, 0, 15) },
    preview_ssid: { call: "OE0AAA", auto: false },
    "station_info:OE0XBB-8": MAILBOX_INFO,
    "station_info:OE0BBB": USER_INFO,
    file_info: { name: "antenne.jpg", size: 2_411_724, suggest_zip: false },
    prepare_image: { path: "C:\\Temp\\antenne.jpg", bytes: 41_984 },
    render_text_preview: TEXT_PREVIEW,
    query_log: [],
    list_stations: [],
    serial_ports: [
      { name: "COM5", description: "TH-D75" },
      { name: "COM7", description: "IC-705 Serial Port A (CI-V)" },
    ],
    device_fingerprint: "a",
    update_status: { acknowledged: true, last_ok_ms: null, newer: null, skipped: false },
    audio_devices: {
      inputs: ["USB Audio CODEC (IN)", "USB PnP Sound Device (IN)"],
      outputs: ["USB Audio CODEC (OUT)", "USB PnP Sound Device (OUT)"],
    },
    cm108_devices: [{ id: "cm108-1", name: "USB PnP Sound Device" }],
  };
}
