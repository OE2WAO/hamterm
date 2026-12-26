// Liste der Bilder: `setup` bringt die Oberfläche in den gezeigten Zustand, `clip` (Element) oder `region` (Bereich) schneidet zu.

import { aprsData, mailData, mapSettings } from "./examples.mjs";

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
  data.get_settings.map = mapSettings(lang === "de" ? "Erfundene Beispielkarte" : "Invented sample map");
}

/** Bereich über seinen Eintrag in der Hauptleiste öffnen. */
const openView = (page, index) => page.locator("nav.rail button").nth(index).click();
const MAIL = 2;
const APRS = 3;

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
      await page.fill("#mc-subject", lang === "de" ? "Treffen am Samstag" : "Meeting on Saturday");
      await page.fill("#mc-body", lang === "de" ? "Hallo Anna,\n\nich komme gern und bringe das Funkgerät mit." : "Hello Anna,\n\nI will be there and bring the radio.");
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
    name: "aprs-setup",
    height: 1960,
    dock: false,
    adjust: withAprs,
    async setup(page) {
      await portsUp(page);
      await openPanel(page, "aprs");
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
];
