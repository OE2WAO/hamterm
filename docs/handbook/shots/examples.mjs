// Beispieldaten für Mail und APRS: erfundene Stationen (OE0, nicht vergeben) und Orte.
const NOW = Date.now();
/** Text der Sprache aus den drei Fassungen. */
export const pick = (lang) => (de, en, it) => ({ de, en, it })[lang];
const MIN = 60_000;

const mailSettings = {
  tcp_enabled: true,
  host: "oe0xbb.example",
  user: "",
  pop3_port: 8110,
  smtp_port: 8025,
  nntp_port: 8119,
  home_bbs: "OE0XBB",
  interval_min: 15,
  charset: "latin1",
  radio: { enabled: true, port: 2, box_call: "OE0XBB-8", via: "", box_type: "auto", interval_min: 30, board_titles: 30 },
};

const mail = (id, o) => ({
  id, own_call: "OE0AAA", account: "prbox", folder: "inbox", board: "", remote_id: String(id), article_no: null,
  from_addr: "OE0BBB@OE0XBB", to_addr: "OE0AAA@OE0XBB", subject: "", date_ms: NOW - id * 97 * MIN, size: 900, lines: 12,
  body: null, unread: false, delete_pending: false, gone: false, error: null, created_ms: NOW, held: false, has_raw: false, ...o,
});

function mails(t) {
  return [
    mail(1, { subject: t("Treffen am Samstag", "Meeting on Saturday", "Incontro di sabato"), unread: true }),
    mail(2, { subject: t("Foto der neuen Antenne", "Photo of the new antenna", "Foto della nuova antenna"), unread: true, has_attachment: true }),
    mail(3, { subject: t("Re: Skedzeit am Abend", "Re: Evening sked", "Re: Sked della sera") }),
    mail(4, { from_addr: "OE0XBB@OE0XBB", subject: t("Willkommen in der Mailbox", "Welcome to the mailbox", "Benvenuto nella BBS") }),
  ];
}

const route = (state, last) => ({ configured: true, enabled: true, state, detail: null, last_ok_ms: last });

export function mailData(lang) {
  const t = pick(lang);
  const list = mails(t);
  const body = t("Hallo Max,\n\nwir treffen uns am Samstag um 14 Uhr beim Klubheim.\nBring bitte dein Handfunkgerät mit, wir probieren\ndie neue Strecke zu OE0XBB-8 aus.\n\n73 de Anna, OE0BBB\n", "Hello Max,\n\nwe meet on Saturday at 2 pm at the club house.\nPlease bring your handheld, we are going to try\nthe new path to OE0XBB-8.\n\n73 de Anna, OE0BBB\n", "Ciao Max,\n\nci vediamo sabato alle 14 in sezione.\nPorta per favore il tuo portatile, proviamo\nil nuovo percorso verso OE0XBB-8.\n\n73 de Anna, OE0BBB\n");
  return {
    commands: {
      mail_status: {
        call: "OE0AAA", running: false, last_ok_ms: NOW - 4 * MIN, last_report: null,
        counts: { inbox_unread: 2, outbox: 0, drafts: 1, boards: [["IT", 3], ["TECHNIK", 0]] },
        enabled: true, has_password: true, note: null, next_ms: NOW + 11 * MIN,
        tcp: route("active", NOW - 4 * MIN), radio: route("idle", null), radio_box: "OE0XBB-8",
      },
      mail_overview: [{ call: "OE0AAA", configured: true, unread: 2, running: false }],
      mail_list: list,
      winlink_status: { account: "winlink", call: "OE0AAA", running: false, enabled: false, has_password: false, last_ok_ms: null, last_report: null, counts: { inbox_unread: 0, outbox: 0, boards: [] }, note: null },
      render_text_preview: { text: "73 de Max, OE0AAA\n", unknown: [] },
      mail_get: { ...list[0], body, unread: false, attachments: [] },
      mail_mark_read: null,
      mail_gaps: [],
      mail_last_dist: "OE",
      mail_groups: [["ALLE", 412], ["ANTENNEN", 96], ["APRS", 58], ["DIGITAL", 133], ["IT", 204], ["TECHNIK", 187], ["WETTER", 75]].map(([name, n]) => ({
        name, subscribed: name === "IT" || name === "TECHNIK", since_ms: 0, max_age_days: 30, last_article: n, article_count: n, unread: name === "IT" ? 3 : 0,
      })),
      vault_status: { login: false, sysop: false, mail: true },
      station_logins: [],
    },
    mail: mailSettings,
  };
}

const HOME = { lat: 47.8, lon: 13.05 };
const at = (n, e) => ({ lat: HOME.lat + n, lon: HOME.lon + e });
const wx = (t, wind) => `!4748.00N/01303.00E_${wind}g012t${String(Math.round(t * 1.8 + 32)).padStart(3, "0")}r000p000P000h78b10132`;

/** Position wie im APRS-Paket (Grad, Minuten). */
function aprsPos({ lat, lon }, symbol) {
  const dm = (v, w) => String(Math.floor(v)).padStart(w, "0") + ((v % 1) * 60).toFixed(2).padStart(5, "0");
  return `=${dm(lat, 2)}N${symbol[0]}${dm(lon, 3)}E${symbol[1]}`;
}
const station = (key, symbol, pos, age, o = {}) => ({
  key, name: key, kind: { type: "Station" }, symbol: { table: symbol[0], code: symbol[1] }, pos, pos_implausible: false,
  track: [], speed_kmh: null, last_ms: NOW - age * MIN, port: 2, via: { type: "Direct" }, last_rf_ms: NOW - age * MIN, last_net_ms: null,
  path: "WIDE1-1", comment: "", status: "", weather: null, raw: [`${key}>APRS,WIDE1-1:${aprsPos(pos, symbol)}`], echo_by: null, ...o,
});
/** Stationen vom Server: Port-Kennung wie `NET_PORT` in ui/src/lib/aprs.ts. */
const net = (age) => ({ port: 4294967295, via: { type: "Net" }, last_rf_ms: null, last_net_ms: NOW - age * MIN, path: "TCPIP*" });
const track = (points) => points.map(([n, e], i) => ({ pos: at(n, e), ms: NOW - (points.length - i) * 4 * MIN }));

export function aprsData(lang) {
  const t = pick(lang);
  const car = track([[-0.09, -0.16], [-0.07, -0.12], [-0.055, -0.07], [-0.03, -0.045], [-0.012, 0.01], [0.02, 0.035], [0.045, 0.06], [0.05, 0.11]]);
  const stations = [
    station("OE0AAA", "/-", at(0, 0), 6, { comment: "hamterm", echo_by: "OE0XBB-10" }),
    station("OE0BBB-9", "/>", car.at(-1).pos, 2, { track: car, speed_kmh: 62, comment: t("Anna unterwegs", "Anna on the road", "Anna in viaggio"), via: { type: "Digi", call: "OE0XBB-10" } }),
    station("OE0BBB-7", "/[", at(-0.06, 0.09), 14, { comment: t("Wanderung", "Hiking", "Escursione") }),
    station("OE0XBB-10", "/#", at(0.085, -0.1), 9, { comment: "Digipeater" }),
    station("OE0XBB-6", "/_", at(-0.05, -0.2), 5, { weather: wx(4, "270/008"), ...net(5) }),
    station("OE0XBB-13", "/_", at(0.06, 0.21), 7, { weather: wx(-2, "310/014"), ...net(7) }),
    station("OE0BBB-6", "/_", at(-0.1, 0.18), 11, { weather: wx(7, "240/005"), ...net(11) }),
  ];
  const msg = (id, outgoing, text, age, o = {}) => ({
    id, own_call: "OE0AAA", peer: "OE0BBB-9", outgoing, text, number: String(id), state: outgoing ? "acked" : null, tries: outgoing ? 1 : 0,
    created_ms: NOW - age * MIN, last_tx_ms: outgoing ? NOW - age * MIN : null, done_ms: outgoing ? NOW - age * MIN + 9000 : null, port: 2, read: true, bulletin: false, ...o,
  });
  return {
    commands: {
      aprs_stations: stations,
      aprs_messages: [
        msg(1, true, t("Hallo Anna, wann bist du da?", "Hi Anna, when will you arrive?", "Ciao Anna, quando arrivi?"), 21),
        msg(2, false, t("In etwa 20 Minuten", "In about 20 minutes", "Tra circa 20 minuti"), 18),
        msg(3, true, t("Gut, ich warte beim Klubheim", "Good, I am waiting at the club house", "Bene, ti aspetto in sezione"), 2, { state: "waiting", tries: 2, done_ms: null }),
      ],
      aprs_bulletins_read: null,
      aprs_bulletins: [],
      aprs_objects: [],
      aprs_beacon_status: { state: "running", from: "OE0AAA", every_min: 30, last_ms: NOW - 6 * MIN, next_ms: NOW + 24 * MIN, ports: [2] },
      aprs_net_status: { state: "connected", addr: "aprs.example:14580", verified: true, retry_ms: null, missing: [], since_ms: NOW - 60 * MIN },
      aprs_passcode_check: true,
      reveal_station_secret: "00000",
      aprs_track_frames: car.map((p) => ({ ms: p.ms, raw: `OE0BBB-9>APRS,OE0XBB-10*:${aprsPos(p.pos, "/>")}` })),
      aprs_heard_paths: [],
      aprs_net_view: null,
      aprs_mark_read: null,
      aprs_elevation: null,
      aprs_elevations: [],
      aprs_wx_history: [],
      aprs_track_history: [],
      tile_status: { map: "standard", source: "karte.example", pending: 0, offline: false },
      tile_usage: 48_234_496,
      map_folders: { tiles: "C:\\hamterm\\tiles", srtm: "C:\\hamterm\\srtm", srtm_files: 0 },
      vault_status: { login: false, sysop: false, mail: true },
    },
    aprs: {
      enabled: true, profile: 1, ssid: 0, lat: HOME.lat, lon: HOME.lon, symbol: "/-", comment: "hamterm", path: "WIDE2-1", interval_min: 30,
      rx_ports: [2], tx_ports: [2], keep_hours: 24, net_enabled: true,
      net_servers: [{ addr: "aprs.oe2xzr.hamnet.radio:14580", enabled: true }, { addr: "euro.aprs2.net:14580", enabled: true }],
      net_radius_km: 150, net_filter: "", net_beacon: true, answer_queries: true, emergency_alert: true,
    },
  };
}

/** Radiosonde (erfunden): Aufstieg, Platzen in 31 km Höhe, Abstieg am Fallschirm. */
export function aprsSonde() {
  const samples = Array.from({ length: 111 }, (_, i) => {
    const up = i <= 90;
    const alt = up ? 600 + i * 338 : Math.max(1200, 31_020 - (i - 90) * 2600 + (i - 90) ** 2 * 62);
    const jet = Math.exp(-(((alt - 11_000) / 5000) ** 2));
    const temp = alt < 11_000 ? 6 - alt * 0.0058 : -58 + (alt - 11_000) * 0.0008;
    return {
      ts_ms: NOW - (111 - i) * MIN,
      pos: at(-0.13 + i * 0.0017 + Math.sin(i / 14) * 0.012, -0.24 + i * 0.0043),
      alt_m: Math.round(alt),
      speed_kmh: Math.round(18 + 105 * jet + 6 * Math.sin(i / 3)),
      climb_ms: up ? 5.6 + Math.sin(i / 5) * 0.5 : -(2600 - (i - 90) * 124) / 60,
      temp_c: Math.round(temp * 10) / 10,
      hum_pct: Math.round(12 + 70 * Math.exp(-alt / 4000)),
    };
  });
  const last = samples.at(-1);
  return {
    samples,
    station: station("obj:X1234567", "/O", last.pos, 1, {
      name: "X1234567", kind: { type: "Object", from: "OE0XBB-11" }, speed_kmh: last.speed_kmh, comment: "Clb=-3.0m/s t=-1.0C h=64% Type=RS41",
      track: samples.map((s) => ({ pos: s.pos, ms: s.ts_ms })), ...net(1),
    }),
  };
}

const src = (url) => ({ url, enabled: true });
/** Vorgaben des Programms (ui/src/lib/aprs.ts `defaultMaps`), Karten heller für die Bilder. */
export const mapSettings = (attribution = "© OpenStreetMap-Mitwirkende") => ({
  maps: [
    { id: "standard", name: "Standard", ext: "png", max_zoom: 19, attribution, sources: [src("http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png"), src("https://tile.openstreetmap.org/{z}/{x}/{y}.png")] },
    { id: "topo", name: "Topo", ext: "png", max_zoom: 16, attribution, sources: [src("http://osm.oe2xzr.hamnet.radio/osm/tiles_topo/{z}/{x}/{y}.png")] },
    { id: "sat", name: "Satellit", ext: "jpg", max_zoom: 14, attribution, sources: [src("http://osm.oe2xzr.hamnet.radio/osm/tiles_sat/{z}/{x}/{y}.jpg")] },
  ],
  active: "standard",
  cache_max_mb: 1024,
  refresh_days: 0,
  track_filter: true,
});

/** Kontakte, Schlüssel und Logbuch. */
export function contactsData(lang) {
  const t = pick(lang);
  const contact = (call, kind, name, qth, locator, o = {}) => ({
    call, kind, name, qth, locator, email: "", website: "", notes: "", preferred_port: 2, path: "", login_user: "", login_method: "none", login_auto: true, ...o,
  });
  const at = (day, h, m) => new Date(2026, 11, day, h, m, 12).getTime();
  let id = 100;
  const entry = (remote, started, min, end, o = {}) => ({
    id: id--, started_ms: started, connected_ms: min === null ? null : started + 3000, ended_ms: end === null ? null : started + (min ?? 0.7) * 60_000,
    local: "OE0AAA", remote, via: [], visits: [], incoming: false, port_id: 2, port_name: "Direwolf", rx_bytes: 0, tx_bytes: 0, end, ...o,
  });
  return {
    list_stations: [
      contact("OE0BBB", "User", "Anna", t("Musterdorf", "Sampleville", "Borgo Esempio"), "JN68", { notes: t("Meist abends ab 19 Uhr erreichbar", "Usually on the air after 7 pm", "Di solito in aria dopo le 19") }),
      contact("OE0XBB-8", "Mailbox", "Testbox", "", "JN68", { path: "V OE0XBB-10" }),
      contact("OE0XBB-10", "Digi", "Digipeater", "", "JN68"),
    ],
    peer_keys: [
      { pubkey: "00", fingerprint: "7HRD 2KQ9 XM4C 8VTE", status: "confirmed", first_seen_ms: at(2, 19, 12), last_seen_ms: at(23, 20, 4), check_code: "4821 0937 5516 2204 7718 3390 6152 8847", check_codes: [{ own_call: "OE0AAA", code: "4821 0937 5516 2204 7718 3390 6152 8847" }] },
    ],
    station_logins: [{ call: "OE0XBB-8", own_call: "OE0AAA", login_user: "", login_method: "numbers", login_auto: true }],
    vault_status: { login: true, sysop: false, mail: false },
    store_status: null,
    query_log: [
      entry("OE0XBB-8", at(26, 18, 31), 14, "Local", { rx_bytes: 6240, tx_bytes: 310 }),
      entry("OE0BBB", at(23, 19, 58), 26, "Remote", { incoming: true, rx_bytes: 2914, tx_bytes: 3377 }),
      entry("OE0XBB-10", at(22, 20, 15), 9, "Local", { visits: ["OE0XBB-8"], rx_bytes: 4108, tx_bytes: 188 }),
      entry("OE0BBB-7", at(21, 17, 40), null, "Timeout"),
      entry("OE0BBB", at(20, 19, 5), null, "Refused"),
      entry("OE0XBB-8", at(18, 21, 22), 6, "Local", { port_id: 1, port_name: "HAMNET", rx_bytes: 11_870, tx_bytes: 96 }),
    ],
  };
}

/** Formular „Neues Bulletin“: Eingabe, Antwort der Vorschau und ein schon laufendes eigenes. */
export function ownBulletin(lang) {
  const t = pick(lang);
  const text = t(["Übungsrunde heute ab 19 Uhr auf 145,500 MHz.", "Treffpunkt ist das Klubheim."], ["Practice net today from 7 pm on 145.500 MHz.", "Meet at the club house."], ["Ruota di esercitazione oggi dalle 19 su 145,500 MHz.", "Ritrovo in sezione."]);
  const lines = ["BLN0CLUB", "BLN1CLUB"].map((addr, i) => ({ addr, text: `UEBUNG: ${text[i].replace("Ü", "Ue")}` }));
  const spec = { content: { kind: "group", group: "CLUB", first: "0", text: text.join("\n"), exercise: true }, repeat: "min20", way: "both" };
  return {
    text: text.join("\n"),
    lines,
    row: { id: 1, own_call: "OE0AAA", spec, lines, state: "running", created_ms: NOW - 20 * MIN, until_ms: NOW + 220 * MIN, next_ms: NOW + 12 * MIN, last_ms: NOW - 8 * MIN, sent_rf: true, sent_net: true, waiting: false },
  };
}

/** Bulletins: Warnung, Rundspruch mit geänderter Zeile, Ankündigung, Gruppe (alle Rufzeichen erfunden). */
export function aprsBulletins(lang) {
  const t = pick(lang);
  const bln = (id, peer, text, age, o = {}) => ({
    id, own_call: "OE0AAA", peer, outgoing: false, text, number: null, state: null, tries: 0,
    created_ms: NOW - age * MIN, last_tx_ms: null, done_ms: NOW - Math.min(age, 9) * MIN, port: 2, read: true, bulletin: true, ...o,
  });
  return [
    bln(101, "BLN1WXN/OE0XBB-10", t("Sturmböen bis 22:00", "Storm gusts until 22:00", "Raffiche fino alle 22:00"), 9, { read: false }),
    bln(102, "BLN1WXS/OE0XBB-10", t("Schneefall bis morgen 06:00", "Snowfall until 06:00 tomorrow", "Neve fino a domani alle 06:00"), 40),
    bln(103, "BLN1/OE0AAA", t("Funkrunde heute 19:00 auf 145,500", "Radio net today 19:00 on 145.500", "Ruota radio oggi 19:00 su 145,500"), 90, { done_ms: NOW - 60 * MIN }),
    bln(104, "BLN1/OE0AAA", t("Funkrunde heute 20:00 auf 145,500", "Radio net today 20:00 on 145.500", "Ruota radio oggi 20:00 su 145,500"), 12, { read: false }),
    bln(105, "BLN2/OE0AAA", t("Danach Technikabend im Klubheim", "Then a technical evening at the club house", "Poi serata tecnica in sezione"), 90),
    bln(106, "BLNA/OE0XBB-10", t("Fieldday am Samstag, Aufbau ab 9 Uhr", "Field day on Saturday, set-up from 9", "Field day sabato, montaggio dalle 9"), 300),
    bln(107, "BLN1EQ/OE0XBB-6", "EQ 15:39Z ML 3.0", 20),
  ];
}
