// Liste der Bilder: `setup` bringt die Oberfläche in den gezeigten Zustand, `clip` (Element) oder `region` (Bereich) schneidet zu.

import { aprsBulletins, aprsData, aprsSonde, contactsData, mailData, mapSettings, ownBulletin, pick } from "./examples.mjs";

/** Beispieldaten für Mail in Antworten und Einstellungen eintragen. */
function withMail(data, lang) {
  const m = mailData(lang);
  Object.assign(data, m.commands);
  data.get_settings.calls[0].mail = m.mail;
}
/** Dasselbe für APRS samt Karte; die Kartenbilder nennen die erfundene Karte beim Namen. */
function withAprs(data, lang) {
  const a = aprsData(lang);
  Object.assign(data, a.commands);
  data.get_settings.aprs = a.aprs;
  data.get_settings.map = mapSettings(pick(lang)("Erfundene Beispielkarte", "Invented sample map", "Mappa di esempio inventata"));
}

const T0 = new Date(2026, 11, 26, 18, 40, 5).getTime();
/** Monitor-Eintrag: Art, Folgenummern, Poll/Final, Text. */
function frame(sec, dir, src, dst, kind, { ns = null, nr = null, pf = null, text = "", via = [] } = {}) {
  const data = kind === "I" || kind === "UI";
  const category = kind === "I" ? "Info" : kind === "UI" ? "Ui" : "Status";
  const summary = { src, dst, via, kind, category, ns, nr, pf, pid: data ? 0xf0 : null, len: text.length };
  return { type: "Monitor", time_ms: T0 + sec * 1000, port: 2, dir, summary, text, raw: [] };
}
const TALK = (lang) => pick(lang)(["Hallo Max, hörst du mich gut?", "Ja, sehr gut. Wie ist die neue Antenne?", "Besser als die alte!"], ["Hello Max, do you hear me well?", "Yes, very well. How is the new antenna?", "Better than the old one!"], ["Ciao Max, mi senti bene?", "Sì, benissimo. Com'è la nuova antenna?", "Meglio di quella vecchia!"]);
/** Eigene Verbindung, eine fremde und eine Bake. */
async function monitorTraffic(page, lang) {
  const c = TALK(lang);
  const [a, b, me, box] = ["OE0BBB", "OE0BBB-7", "OE0AAA", "OE0XBB-8"];
  const list = [
    frame(0, "Rx", "OE0XBB-10", "BEACON", "UI", { text: "OE0XBB-10 Digipeater JN68" }),
    frame(9, "Rx", a, b, "SABM", { pf: "P" }),
    frame(11, "Rx", b, a, "UA", { pf: "F" }),
    frame(14, "Rx", a, b, "I", { ns: 0, nr: 0, pf: "P", text: c[0] }),
    frame(16, "Rx", b, a, "RR", { nr: 1, pf: "F" }),
    frame(24, "Rx", b, a, "I", { ns: 0, nr: 1, pf: "P", text: c[1] }),
    frame(26, "Rx", a, b, "RR", { nr: 1, pf: "F" }),
    frame(31, "Tx", me, box, "SABM", { pf: "P", via: [["OE0XBB-10", false]] }),
    frame(33, "Rx", box, me, "UA", { pf: "F", via: [["OE0XBB-10", true]] }),
    frame(37, "Rx", box, me, "I", { ns: 0, nr: 0, pf: "P", text: "OpenBCM OE0XBB-8", via: [["OE0XBB-10", true]] }),
    frame(39, "Tx", me, box, "RR", { nr: 1, pf: "F", via: [["OE0XBB-10", false]] }),
    frame(45, "Rx", a, b, "I", { ns: 1, nr: 1, pf: "P", text: c[2] }),
    frame(47, "Rx", b, a, "RR", { nr: 2, pf: "F" }),
  ];
  await page.evaluate((l) => l.forEach((e) => window.__shots.emit("engine", e)), list);
}
function traceItems(lang) {
  const c = TALK(lang);
  const [a, b] = ["OE0BBB", "OE0BBB-7"];
  return [
    { kind: "sys", time_ms: T0 + 9000, sys: "start", from: a },
    { kind: "sys", time_ms: T0 + 9000, sys: "connect", from: a },
    { kind: "text", time_ms: T0 + 14000, from: a, text: c[0] + "\r" },
    { kind: "text", time_ms: T0 + 24000, from: b, text: c[1] + "\r" },
    { kind: "text", time_ms: T0 + 45000, from: a, text: c[2] + "\r" },
  ];
}

/** Bereich über seinen Eintrag in der Hauptleiste öffnen. */
const openView = (page, index) => page.locator("nav.rail button").nth(index).click();
const MONITOR = 1;
const MAIL = 2;
const APRS = 3;
const CONTACTS = 4;
const LOG = 5;

/** Portzustände wie von der Engine gemeldet, dazu „gerade empfangen“. */
async function portsUp(page) {
  await page.evaluate(() => {
    for (const id of [1, 2, 3, 4]) window.__shots.emit("engine", { type: "Port", id, status: "Up" });
  });
}

/** Optionen › Ports & Anbindung. */
async function openPorts(page) {
  await page.locator("nav.rail button").last().click();
  await page.locator('[data-panel="ports"]').click();
  await page.waitForSelector("form.port-form");
}

const FORM = "form.port-form";

/** Optionen-Seite öffnen. */
async function openPanel(page, id) {
  await page.locator("nav.rail button").last().click();
  await page.locator(`[data-panel="${id}"]`).click();
}

const STATS = {
  tx_frames: 14, rx_frames: 31, retries: 0, rtt_ms: 412, tx_bytes: 96, rx_bytes: 2210,
  t1_ms: 1450, t1_running: false, t2_ms: 300, t2_running: false, t3_ms: 180000, tries: 0, n2: 10,
  unacked: 0, queued: 0, maxframe: 4, window: 4, paclen: 256, peer_busy: false,
  rtt_base_ms: 310, rtt_per_byte_us: 420, rtt_dev_ms: 40,
};

/** Verbundene Sitzung mit Ereignissen wie von der Engine. */
async function session(page, id, remote, { port = 1, events = [] } = {}) {
  await page.evaluate(
    ([id, remote, port, stats, events]) => {
      const emit = (e) => window.__shots.emit("engine", { id, ...e });
      emit({ type: "SessionOpened", local: "OE0AAA", remote, port, via: [], incoming: false, ssid_auto: false, port_name: "" });
      emit({ type: "SessionState", state: "Connected", reason: null });
      emit({ type: "SessionStats", stats });
      for (const e of events) emit(e);
    },
    [id, remote, port, STATS, events],
  );
}

/** Zeile eintippen und senden; gilt danach als bestätigt. */
async function type(page, id, text) {
  await page.fill("#composer-input", text);
  await page.keyboard.press("Enter");
  await page.evaluate(([id, send]) => window.__shots.emit("engine", { type: "Delivered", id, send }), [id, SEND]);
}
/** Sendekennung, die die nachgebildete Brücke für jede Zeile liefert. */
const SEND = 1;
const say = (page, id, text) => page.evaluate(([id, text]) => window.__shots.emit("engine", { type: "SessionData", id, text }), [id, text]);

const BOX_HELLO = `OpenBCM OE0XBB-8
Hello Max, last login 14.11.26 17:20z.
You have 2 new messages.
1(OE0AAA)-->`;
const BOX_LIST = `
Directory of OE0AAA:
 Nr From      Date     Time    Lines Title
  1 OE0BBB    14.11.26 16:02z     12 Treffen am Samstag
  2 OE0XBB    15.11.26 08:41z     34 Wartung am Digipeater
1(OE0AAA)-->`;
const CHAT = {
  de: ["Hallo Max, hörst du mich gut?\n", "Ja, sehr gut. Bei mir S9 am Digipeater.", "Fein, dann schicke ich dir das Bild der Antenne.\n"],
  en: ["Hello Max, can you hear me well?\n", "Yes, very well. S9 here at the digipeater.", "Great, then I will send you the picture of the antenna.\n"],
  it: ["Ciao Max, mi senti bene?\n", "Sì, benissimo. Qui S9 al digipeater.", "Bene, allora ti mando la foto dell'antenna.\n"],
};

/** Neues Port-Formular mit Anbindung und Namen; `fields` füllt Felder (Kennung → Wert). */
function form(name, kind, title, fields = {}, after = async () => {}) {
  return {
    name,
    height: 1700,
    clip: FORM,
    async setup(page) {
      await portsUp(page);
      await openPorts(page);
      await page.selectOption("#p-kind", kind);
      await page.fill("#p-name", title);
      for (const [id, value] of Object.entries(fields)) {
        const el = page.locator(`#${id}`);
        if ((await el.evaluate((e) => e.tagName)) === "SELECT") await el.selectOption(value);
        else await el.fill(value);
      }
      await after(page);
    },
  };
}

export const SHOTS = [
  {
    name: "terminal",
    height: 720,
    dock: false,
    commands: { send: SEND },
    async setup(page) {
      await portsUp(page);
      await session(page, 1, "OE0XBB-8");
      await say(page, 1, BOX_HELLO);
      await type(page, 1, "L");
      await say(page, 1, BOX_LIST);
      await session(page, 2, "OE0BBB", { port: 4 });
      await say(page, 2, "73\n");
    },
  },
  {
    name: "hamterm-mode",
    height: 720,
    dock: false,
    commands: { send: SEND },
    async setup(page, lang) {
      await portsUp(page);
      const hs = {
        blocks_tx: 6, blocks_rx: 9, payload_tx: 121, payload_rx: 164, wire_tx: 205, wire_rx: 290,
        chat_raw_tx: 112, chat_sent_tx: 49, chat_raw_rx: 148, chat_sent_rx: 63,
      };
      const security = {
        peer_call: "OE0BBB", peer_fingerprint: "7D3M WHQA 2XHT 5RWE", peer_pubkey: "00", trust: "confirmed",
        check_code: "4821 0937 5516 2204 7718 3390 6152 8847", tag_failures: 0, encryption: null,
        keychange: false, new_key: false, other_keys: false,
      };
      const info = { state: "active", protocol: 3, peer_version: "0.9.8", peer_caps: "H", reason: null, stats: hs, dict: 1, security };
      await session(page, 1, "OE0BBB", { port: 4, events: [{ type: "PeerDetected", call: "OE0BBB", version: "0.9.8" }, { type: "Hamterm", info }] });
      await say(page, 1, CHAT[lang][0]);
      await type(page, 1, CHAT[lang][1]);
      await say(page, 1, CHAT[lang][2]);
      await page.evaluate(() => {
        const transfer = {
          protocol: "hamterm", direction: "rx", name: "antenne.zip", path: "", size: 42000, done: 17640,
          state: "running", crc_ok: null, message: null, resumable: false,
        };
        window.__shots.emit("engine", { type: "Transfer", id: 1, transfer });
      });
    },
  },
  {
    name: "transfer",
    height: 1200,
    clip: ".xfer-dialog",
    commands: { "plugin:dialog|open": "C:\\Bilder\\antenne.jpg" },
    async setup(page) {
      await portsUp(page);
      await session(page, 1, "OE0XBB-8");
      await page.locator('[data-testid="xfer-open"]').click();
      await page.locator('[data-testid="xf-choose"]').click();
      await page.waitForSelector('[data-testid="xf-send"]:not([disabled])');
    },
  },
  {
    name: "incoming",
    height: 740,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "incoming");
    },
  },
  {
    name: "texts",
    height: 800,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "texts");
      await page.waitForFunction(() => document.querySelector(".text-preview")?.textContent);
    },
  },
  {
    name: "ports-overview",
    async setup(page) {
      await portsUp(page);
      await openPorts(page);
    },
  },
  {
    name: "port-menu",
    region: { x: 600, y: 0, width: 680, height: 290 },
    height: 640,
    async setup(page) {
      await portsUp(page);
      await page.evaluate(() => {
        const device = { model: "TH-D75", firmware: "1.03", radio_baud: 1200, band: 0, busy: false, tnc_on: true };
        window.__shots.emit("engine", { type: "PortDevice", id: 3, device });
      });
      await page.locator('.titlebar [data-port="3"]').click();
      await page.waitForSelector('[data-action="port-reconnect"]');
    },
  },
  form("form-axudp", "axudp", "HAMNET", { "p-host": "44.143.40.90", "p-port": "10094", "p-lport": "10094" }),
  form("form-kiss-tcp", "kiss_tcp", "Direwolf"),
  form("form-ardop", "external_modem", "ARDOP 80 m", { "p-em-program": "C:\\ardop\\ardopcf.exe", "p-em-args": "{port} 1 1" }),
  form("form-vara", "external_modem", "VARA HF", { "p-em-modem": "vara_hf" }),
  form("form-kiss-serial", "kiss_serial", "TNC", { "p-device": "COM5" }),
  form("form-kenwood", "kiss_serial", "TH-D75", { "p-device": "COM5", "p-init": "kenwood_tn" }),
  form("form-soundcard", "soundcard", "IC-705", {
    "p-sc-input": "USB Audio CODEC (IN)",
    "p-sc-output": "USB Audio CODEC (OUT)",
    "p-sc-ptt": "none",
  }),
  {
    ...form("form-ptt", "soundcard", "USB-Interface", {
      "p-sc-input": "USB PnP Sound Device (IN)",
      "p-sc-output": "USB PnP Sound Device (OUT)",
      "p-sc-ptt": "cm108",
    }),
  },
  form("form-modem", "soundcard_modem", "IC-705 9600", { "p-md-mode": "fsk", "p-md-baud": "9600" }),
  form("form-advanced", "axudp", "HAMNET", { "p-host": "44.143.40.90", "p-port": "10094", "p-lport": "10094" }, async (page) => {
    await page.locator(`${FORM} details.adv summary`).click();
  }),
  {
    name: "level",
    height: 1500,
    clip: "#p-sc-meter",
    async setup(page) {
      await portsUp(page);
      await openPorts(page);
      await page.locator('[data-edit="4"]').click();
      await page.evaluate(() => {
        const send = () => window.__shots.emit("engine", { type: "PortAudio", id: 4, level_dbfs: -12, dcd: true });
        send();
        setInterval(send, 200);
      });
      await page.waitForSelector("[data-audio-level]");
    },
  },
  {
    name: "callsign",
    height: 1000,
    async setup(page) {
      await portsUp(page);
      await page.locator("nav.rail button").last().click();
      await page.locator('[data-panel="station"]').click();
      await page.locator('[data-edit-call="OE0AAA"]').click();
    },
  },
  {
    name: "new-connection",
    height: 640,
    async setup(page) {
      await portsUp(page);
      await page.keyboard.press("Control+n");
      await page.fill("#nc-call", "OE0XBB-8");
    },
  },
  {
    name: "mail",
    dock: false,
    adjust: withMail,
    async setup(page) {
      await portsUp(page);
      await openView(page, MAIL);
      await page.locator('[data-mail="1"]').click();
      await page.waitForSelector(".mbody");
    },
  },
  {
    name: "mail-compose",
    height: 1000,
    dock: false,
    adjust: withMail,
    async setup(page, lang) {
      await portsUp(page);
      await openView(page, MAIL);
      await page.locator('[data-action="compose"]').click();
      await page.fill("#mc-to", "OE0BBB @ OE0XBB");
      await page.fill("#mc-subject", pick(lang)("Treffen am Samstag", "Meeting on Saturday", "Incontro di sabato"));
      await page.fill("#mc-body", pick(lang)("Hallo Anna,\n\nich komme gern und bringe das Funkgerät mit.", "Hello Anna,\n\nI will be there and bring the radio.", "Ciao Anna,\n\nvengo volentieri e porto la radio."));
    },
  },
  {
    name: "mail-boards",
    dock: false,
    adjust: withMail,
    async setup(page) {
      await portsUp(page);
      await openView(page, MAIL);
      await page.locator('[data-action="groups"]').click();
      await page.waitForFunction(() => document.body.innerText.includes("ANTENNEN"));
    },
  },
  {
    name: "mail-setup",
    height: 920,
    dock: false,
    adjust: withMail,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "mail");
      await page.waitForTimeout(300);
      // Nur Gemeinsames und TCP: Der Hinweistext beim Funkweg nennt ein echtes Rufzeichen.
      await page.evaluate(() => [...document.querySelectorAll("small")].filter((e) => /OE2XZR/.test(e.textContent)).forEach((e) => e.closest("section").remove()));
    },
  },
  {
    name: "aprs",
    dock: false,
    adjust: withAprs,
    async setup(page) {
      await portsUp(page);
      await openView(page, APRS);
      await page.locator(".leaflet-marker-icon").filter({ hasText: "OE0BBB-9" }).first().click({ position: { x: 12, y: 12 } });
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-emergency",
    dock: false,
    commands: { request_attention: null },
    adjust: withAprs,
    async setup(page, lang) {
      await portsUp(page);
      await openView(page, APRS);
      await page.waitForSelector(".leaflet-marker-icon");
      await page.evaluate((text) => {
        window.__shots.emit("engine", {
          type: "AprsEmergency",
          alert: {
            key: "OE0BBB-7", name: "OE0BBB-7", from: "OE0BBB-7", kind: "Emergency", sign: "MicE", text, pos: null, symbol: null, port: 2,
            port_name: "Direwolf", via: "OE0XBB-10", local: "OE0AAA", time_ms: Date.now() - 8000, first: true,
          },
        });
      }, pick(lang)("Fuss gebrochen, brauche Hilfe", "Broken foot, need help", "Piede rotto, serve aiuto"));
      await page.waitForSelector('[data-testid="aprs-emergency"]');
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-track",
    height: 980,
    dock: false,
    adjust(data, lang) {
      withAprs(data, lang);
      const s = aprsSonde();
      data.aprs_stations.push(s.station);
      data.aprs_track_history = s.samples;
    },
    async setup(page) {
      await portsUp(page);
      await openView(page, APRS);
      await page.locator(".leaflet-marker-icon").filter({ hasText: "X1234567" }).first().click({ position: { x: 12, y: 12 } });
      const plot = page.locator('[data-testid="aprs-tr-chart"] svg').first();
      await plot.hover({ position: { x: 170, y: 60 } });
      await page.waitForSelector(".aprs-graph-point");
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-weather",
    dock: false,
    adjust: withAprs,
    async setup(page) {
      await portsUp(page);
      await openView(page, APRS);
      await page.waitForSelector(".leaflet-marker-icon");
      await page.keyboard.press("w");
      await page.keyboard.press("w");
      await page.waitForSelector('[data-testid="aprs-temp-legend"]');
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-messages",
    dock: false,
    adjust: withAprs,
    async setup(page) {
      await portsUp(page);
      await openView(page, APRS);
      await page.locator('[data-testid="aprs-tab-messages"]').click();
      await page.locator('[data-testid="aprs-conv"]').first().click();
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-bulletins",
    dock: false,
    adjust(data, lang) {
      withAprs(data, lang);
      data.aprs_messages.push(...aprsBulletins(lang));
      data.aprs_bulletins = [ownBulletin(lang).row];
    },
    async setup(page) {
      await portsUp(page);
      await openView(page, APRS);
      await page.locator('[data-testid="aprs-tab-bulletins"]').click();
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-bulletin-send",
    height: 900,
    dock: false,
    adjust(data, lang) {
      withAprs(data, lang);
      data.aprs_bulletin_preview = ownBulletin(lang).lines;
    },
    async setup(page, lang) {
      await portsUp(page);
      await openView(page, APRS);
      await page.locator('[data-testid="aprs-tab-bulletins"]').click();
      await page.locator('[data-testid="aprs-bln-new"]').click();
      await page.locator('[data-kind="group"]').click();
      await page.locator("#bln-group").fill("CLUB");
      await page.locator("#bln-text").fill(ownBulletin(lang).text);
      await page.locator("#bln-exercise").check();
      await page.locator('[data-way="both"]').click();
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-object",
    height: 1100,
    dock: false,
    adjust(data, lang) {
      withAprs(data, lang);
      const t = pick(lang);
      data.aprs_object_preview = { info: `;${t("SAMMELPL ", "ASSEMBLY ", "RACCOLTA ")}*251200z4751.22N\\01307.14E?UEBUNG: ${t("Tor 2", "Gate 2", "Cancello 2")}`, cut: false };
    },
    async setup(page, lang) {
      await portsUp(page);
      await openView(page, APRS);
      await page.locator('[data-testid="aprs-obj-new"]').click();
      await page.locator('[data-tpl="meet"]').click();
      const map = await page.locator(".mapwrap .map").boundingBox();
      await page.mouse.click(map.x + map.width * 0.62, map.y + map.height * 0.38);
      await page.locator("#obj-text").fill(pick(lang)("Tor 2", "Gate 2", "Cancello 2"));
      await page.locator("#obj-exercise").check();
      await page.waitForLoadState("networkidle");
    },
  },
  {
    name: "aprs-setup",
    height: 1280,
    dock: false,
    adjust: withAprs,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "aprs");
      await page.waitForTimeout(300);
    },
  },
  {
    name: "aprs-connectivity",
    height: 1060,
    dock: false,
    adjust: withAprs,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "aprs_conn");
      await page.waitForTimeout(300);
    },
  },
  {
    name: "aprs-filter",
    height: 800,
    dock: false,
    adjust: withAprs,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "aprs_filter");
      await page.fill("#aprs-ign-new", "OE0XBB OE0BBB-9");
      await page.click("[data-ign-add]");
      await page.waitForTimeout(300);
    },
  },
  {
    name: "map-sources",
    height: 1200,
    dock: false,
    adjust(data, lang) {
      withAprs(data, lang);
      data.get_settings.map = mapSettings();
    },
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "map");
      await page.waitForTimeout(300);
    },
  },
  {
    name: "monitor",
    async setup(page, lang) {
      await portsUp(page);
      await session(page, 1, "OE0XBB-8", { port: 2 });
      await monitorTraffic(page, lang);
      await openView(page, MONITOR);
    },
  },
  {
    name: "trace",
    height: 640,
    commands: { trace_start: 1 },
    async setup(page, lang) {
      await portsUp(page);
      await monitorTraffic(page, lang);
      await openView(page, MONITOR);
      await page.locator(".v-monitor .fr").filter({ hasText: "I00" }).first().click({ button: "right" });
      await page.locator('[data-action="trace"]').click();
      await page.waitForSelector("[data-trace-id]");
      await page.evaluate((items) => window.__shots.emit("engine", { type: "Trace", id: 1, items }), traceItems(lang));
      await page.waitForSelector(".bub, .tl");
    },
  },
  {
    name: "beacon",
    region: { x: 72, y: 52, width: 900, height: 250 },
    adjust(data) {
      data.get_settings.beacon = { open: true, port: 2, profile: 1, ssid: 0, dest: "BEACON", via: "", text: "%mycall% %mylocator% hamterm", interval_min: 30 };
      data.render_text_preview = { text: "OE0AAA JN67 hamterm", unknown: [] };
    },
    async setup(page, lang) {
      await portsUp(page);
      await monitorTraffic(page, lang);
      await openView(page, MONITOR);
      await page.waitForFunction(() => document.querySelector(".bc-len")?.textContent?.startsWith("19"));
    },
  },
  {
    name: "contacts",
    height: 1180,
    dock: false,
    adjust: (data, lang) => Object.assign(data, contactsData(lang)),
    async setup(page) {
      await portsUp(page);
      await openView(page, CONTACTS);
      await page.locator(".sitem").filter({ hasText: "OE0BBB" }).click();
      await page.waitForSelector('[data-role="pk-fp"]');
    },
  },
  {
    name: "contacts-login",
    height: 1300,
    dock: false,
    clip: ".login-sec",
    adjust: (data, lang) => Object.assign(data, contactsData(lang)),
    async setup(page) {
      await portsUp(page);
      await openView(page, CONTACTS);
      await page.locator(".sitem").filter({ hasText: "OE0XBB-8" }).click();
      await page.waitForSelector(".pw-state");
      // Der Hinweistext nennt ein echtes Rufzeichen.
      await page.evaluate(() => document.querySelector(".lg-hint").remove());
    },
  },
  {
    name: "log",
    height: 520,
    dock: false,
    adjust: (data, lang) => Object.assign(data, contactsData(lang)),
    async setup(page) {
      await portsUp(page);
      await openView(page, LOG);
      await page.waitForSelector(".v-protokoll tbody tr");
    },
  },
  {
    name: "appearance",
    height: 860,
    dock: false,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "appearance");
      await page.waitForTimeout(300);
    },
  },
  {
    name: "notify",
    height: 560,
    dock: false,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "notify");
      await page.waitForTimeout(300);
    },
  },
  {
    name: "backup",
    height: 1080,
    dock: false,
    commands: { vault_available: true, list_safety_backups: [] },
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "backup");
      await page.waitForTimeout(300);
    },
  },
  {
    name: "diagnostics",
    height: 820,
    dock: false,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "diagnostics");
      await page.waitForTimeout(300);
    },
  },
];
