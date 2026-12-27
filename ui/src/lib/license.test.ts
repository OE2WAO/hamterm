// Lizenztexte, die mit dem Programm und den Paketen ausgeliefert werden.
import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// Zeilenenden hängen unter Windows von der git-Einstellung ab.
const lies = (pfad: string) => readFileSync(pfad, "utf8").replaceAll("\r\n", "\n");

interface LinuxPaket {
  files: Record<string, string>;
}
const linux = (JSON.parse(lies("../src-tauri/tauri.conf.json")) as { bundle: { linux: { deb: LinuxPaket; rpm: LinuxPaket } } }).bundle.linux;

describe("Lizenztexte", () => {
  it("der GPL-Text im Programm ist genau die Datei LICENSE", () => {
    expect(existsSync("public/gpl-3.0.txt")).toBe(true);
    expect(lies("public/gpl-3.0.txt")).toBe(lies("../LICENSE"));
  });

  it.each([
    ["deb", linux.deb, "/usr/share/doc/hamterm"],
    ["rpm", linux.rpm, "/usr/share/licenses/hamterm"],
  ])("das %s-Paket enthält Copyright-Angabe, GPL und Lizenzen Dritter", (_name, paket, ordner) => {
    expect(paket.files).toMatchObject({
      [`${ordner}/copyright`]: "linux/copyright",
      [`${ordner}/LICENSE`]: "../LICENSE",
      [`${ordner}/third-party-licenses.txt`]: "../ui/public/third-party-licenses.txt",
    });
    for (const quelle of Object.values(paket.files)) expect(existsSync(`../src-tauri/${quelle}`), quelle).toBe(true);
  });
});
