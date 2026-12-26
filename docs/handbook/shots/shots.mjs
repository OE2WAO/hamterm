// Liste der Bilder: `setup` bringt die Oberfläche in den gezeigten Zustand, `clip` schneidet zu.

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

export const SHOTS = [
  {
    name: "ports-overview",
    async setup(page) {
      await portsUp(page);
      await openPorts(page);
    },
  },
];
