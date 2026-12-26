// Liste der Bilder: `setup` bringt die Oberfläche in den gezeigten Zustand, `clip` (Element) oder `region` (Bereich) schneidet zu.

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
      // Die Beispiele im Hinweistext der Oberfläche enthalten echte Rufzeichen.
      await page.evaluate(() => {
        const own = (s) => s.replace(/\bDB0[A-Z]{3}\b/g, "OE0BBB").replace(/\bOE2X[A-Z]{2}\b/g, "OE0XBB");
        for (const f of document.querySelectorAll("input")) f.placeholder = own(f.placeholder);
        const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        while (walk.nextNode()) {
          const s = own(walk.currentNode.data);
          if (s !== walk.currentNode.data) walk.currentNode.data = s;
        }
      });
    },
  },
];
