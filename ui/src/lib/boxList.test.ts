import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { isPrompt, lastLine, promptOf, scanList } from "./boxList";
import { listRows, markRows } from "./boxListView";
import type { Entry } from "./stores";

const FIX = "../crates/hamterm-app/src/mail/radio/fixtures/openbcm/";
const datei = (n: string): string => readFileSync(FIX + n, "utf8").replace(/\r/g, "");
const cmds = (text: string): string[] => scanList(text, null).rows.map((r) => r.cmd);

describe("Box-Listen erkennen", () => {
  it("OpenBCM: Rubrik und Fach, mit Verzeichnis im Befehl", () => {
    const rubrik = datei("dir_board.txt");
    expect(cmds(rubrik)).toEqual(["R VEREINE/OEVSV 74", "R VEREINE/OEVSV 75"]);
    for (const r of scanList(rubrik, null).rows) expect(r.cmd.endsWith(` ${rubrik.slice(r.start, r.ende)}`)).toBe(true);
    expect(cmds(datei("dir_personal.txt"))).toEqual(["R OE2WAO 117", "R OE2WAO 118", "R OE2WAO 125"]);
    expect(cmds("Directory of DX:\n  7  OE5ZYW > DX       10.09.24    5 #999 @OE  Titel\n")).toEqual(["R DX 7"]);
  });

  it("OpenBCM ohne Überschrift oder nach dem Prompt: keine Auswahl", () => {
    const zeile = "  74  OE5ZYW > OEVSV    10.09.24    5 #999 @OE     Titel\n";
    expect(cmds(zeile)).toEqual([]);
    expect(cmds(`Directory of DX:\n1(DX)-->\n${zeile}`)).toEqual([]);
  });

  it("BPQMail und FBB", () => {
    expect(cmds("12345  09-Dec PN      512 OE2WAO@DB0XYZ DL1ABC Test mail\n8 01-Dec PY 3 smtp:a@b.c       DL1ABC\n 9  01-Dec B$    3 ALL    @WW     DL1ABC Titel\n")).toEqual([
      "R 12345",
      "R 8",
      "R 9",
    ]);
    expect(cmds("Msg#   TSLD  Dim To\n4711   PN     345 OE2WAO@OE0BOX DL1ABC 1209/1742 Hallo\n4710   BF D  1345 ALL   @WW     DL1ABC 1209/1742 DX\n")).toEqual(["R 4711", "R 4710"]);
  });

  it("Binärmail gekennzeichnet; gewöhnlicher Text und unfertige Zeilen nicht erkannt", () => {
    const l = scanList("Directory of X:\n 5) OE5ZYX 29.11.26 16:38    2 #999 @OE2XZR (BIN) bild.jpg\n", null).rows;
    expect(l[0].binary).toBe(true);
    for (const x of ["12 Uhr passt gut\n", "2026 wird besser\n", "73 de OE2WAO 12.12.26\n", "4711   PN     345 OE2WAO@OE0BOX DL1ABC 1209/1742 Hal"])
      expect(cmds(x), x).toEqual([]);
  });

  it("gelesene Mails ergeben keine Listenzeilen", () => {
    for (const f of ["read_board.txt", "read_personal.txt", "read_range.txt"]) expect(cmds(datei(f)), f).toEqual([]);
  });

  it("Verzeichnis gilt über Blockgrenzen; Nummern herausgelöst, Text unverändert", () => {
    const e = (text: string): Entry => ({ k: "out", text, time: 0 });
    const a = "Directory of DX:\n  7  OE5ZYW > DX 10.09.24    5 #999 @OE  Eins\n";
    const b = "  8  OE5ZYW > DX 10.09.24    5 #999 @OE  Zwei\n";
    const rows = listRows([e(a), e(b)]);
    expect(rows.flat().map((r) => r.cmd)).toEqual(["R DX 7", "R DX 8"]);
    const teile = markRows(a, [{ kind: "text", value: a.slice(0, 22) }, { kind: "call", value: a.slice(22, 28) }, { kind: "text", value: a.slice(28) }], rows[0]);
    expect(teile.map((x) => x.value).join("")).toBe(a);
    expect(teile.filter((x) => x.kind === "msg").map((x) => x.value)).toEqual(["7"]);
  });
});

describe("Prompt der Box", () => {
  it("OpenBCM nach der Form, BPQ/FBB nach dem Wortlaut ohne Kanalzähler", () => {
    expect(promptOf("openbcm", lastLine(datei("dir_board.txt")))).toBe("");
    expect(isPrompt("openbcm", "", "2(OE2WAO)-->")).toBe(true);
    expect(isPrompt("openbcm", "", "Text ->")).toBe(false);
    const p = promptOf("mbl", "(3) OE0BOX BBS (H for help) >")!;
    expect(isPrompt("mbl", p, "(4) OE0BOX BBS (H for help) >")).toBe(true);
    expect(isPrompt("mbl", p, "> zitierte Zeile >")).toBe(false);
  });
  it("Seitenumbruch und laufender Text sind kein Prompt", () => {
    for (const x of ["ENTER = continue, A = Abort, N = Next, C = remove paging -->", "<A>bort, <CR> Continue..>", "Hallo", ""]) expect(promptOf("mbl", x), x).toBeNull();
    expect(promptOf("openbcm", "OE2WAO >")).toBeNull();
  });
});
