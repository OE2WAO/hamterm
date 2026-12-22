import { describe, expect, it } from "vitest";
import { get } from "svelte/store";
import {
  addressCall,
  syncReportNotes,
  groupOfBoxDir,
  tcpUsable,
  airtimeMinutes,
  gapBefore,
  boardDraft,
  boardReplyDraft,
  boardShort,
  bulletinTo,
  fmtCountdown,
  splitBulletin,
  clampInterval,
  closeDraft,
  draftDirty,
  draftSession,
  startDraft,
  updateDraft,
  clampPort,
  deleteConfirmKey,
  deriveHomeBbs,
  displayAddress,
  effectiveMailUser,
  hasLongLines,
  isBulletinRecipient,
  looksLikeCall,
  newPersonalToNotify,
  parseAddress,
  quoteBody,
  replyDraft,
  forwardDraft,
  forwardSubject,
  replySubject,
  has7plusMarker,
  recipientValid,
  sevenplusLabel,
} from "./mail";
import { t, setLang } from "./i18n";
import type { MailMessage, MailStatus, Settings } from "./api";

const mail = (over: Partial<MailMessage> = {}): MailMessage => ({
  id: 1,
  own_call: "OE2WAO",
  folder: "inbox",
  board: "",
  remote_id: "X",
  article_no: null,
  from_addr: "oe2xzr@oe2xzr",
  to_addr: "oe2wao@oe2xzr",
  subject: "Treffen",
  date_ms: 0,
  size: 10,
  lines: 1,
  body: "Hallo\nMike\n\n",
  unread: true,
  delete_pending: false,
  gone: false,
  error: null,
  created_ms: 0,
  held: false,
  has_raw: false,
  ...over,
});

describe("Adressen", () => {
  it("Anzeige CALL @ BBS aus verschiedenen Schreibweisen", () => {
    expect(displayAddress("oe2xzr@oe2xzr")).toBe("OE2XZR @ OE2XZR");
    expect(displayAddress("<oe2xzr@oe2xzr>")).toBe("OE2XZR @ OE2XZR");
    expect(displayAddress("Franz <oe5def@oe5xbl.#oe5.aut.eu>")).toBe("OE5DEF @ OE5XBL.#OE5.AUT.EU");
    expect(displayAddress(" oe2wao ")).toBe("OE2WAO");
    expect(parseAddress("a@b")).toEqual({ call: "A", bbs: "B" });
  });

  it("Rufzeichen und Rubrik-Empfänger", () => {
    expect(looksLikeCall("OE2WAO")).toBe(true);
    expect(looksLikeCall("oe2wao-8")).toBe(true);
    expect(looksLikeCall("OEVSV")).toBe(false);
    expect(looksLikeCall("ALLE")).toBe(false);
    expect(isBulletinRecipient("OEVSV @ OE")).toBe(true);
    expect(isBulletinRecipient("OE2XZR @ OE2XZR")).toBe(false);
    expect(isBulletinRecipient("OEVSV")).toBe(false);
    expect(isBulletinRecipient("@ OE")).toBe(false);
  });

  it("Heimat-Box aus dem Host wie in Rust", () => {
    expect(deriveHomeBbs("prbox.oe2xzr.hamnet.radio")).toBe("OE2XZR");
    expect(deriveHomeBbs("box.example.org")).toBe("BOX");
    expect(deriveHomeBbs("44.143.1.2")).toBe("");
    expect(deriveHomeBbs("fe80::1")).toBe("");
    expect(deriveHomeBbs("")).toBe("");
    expect(deriveHomeBbs(" .db0xyz.ampr.org")).toBe("DB0XYZ");
  });

  it("effektiver Benutzer: Einstellung oder Rufzeichen ohne SSID", () => {
    const eintrag = (call: string) => ({ call, profiles: [{ id: 1, label: "", ssids: [0], ports: [] }] });
    const s = (user: string, call: string) =>
      ({ station: {}, calls: [{ ...eintrag(call), mail: { user } }, { ...eintrag("OE2XKL"), profiles: [] }] }) as unknown as Settings;
    expect(effectiveMailUser(s("", "oe2wao"))).toBe("OE2WAO");
    expect(effectiveMailUser(s("oe2abc", "OE2WAO"))).toBe("OE2ABC");
    expect(effectiveMailUser({ station: {}, calls: [eintrag("OE2WAO")] } as unknown as Settings)).toBe("OE2WAO");
    expect(effectiveMailUser(null)).toBe("");
  });
});

describe("Antworten", () => {
  it("Betreff bekommt genau ein Re:", () => {
    expect(replySubject("Treffen")).toBe("Re: Treffen");
    expect(replySubject("Re: Treffen")).toBe("Re: Treffen");
    expect(replySubject("RE: re:Treffen")).toBe("Re: Treffen");
    expect(replySubject("Re^2: Treffen")).toBe("Re: Treffen");
    expect(replySubject("Re[3]: Treffen")).toBe("Re: Treffen");
    expect(replySubject("Reise")).toBe("Re: Reise");
  });

  it("Zitat mit > und ohne Leerzeilen am Ende", () => {
    expect(quoteBody("a\r\n\r\nb\n\n")).toBe("> a\n>\n> b");
    expect(quoteBody("")).toBe("");
  });

  it("Antwort-Entwurf: An aus dem Absender, Betreff, Zitat", () => {
    const d = replyDraft(mail());
    expect(d).toEqual({ id: null, call: "OE2WAO", to: "OE2XZR @ OE2XZR", subject: "Re: Treffen", body: "> Hallo\n> Mike\n\n", replyTo: 1 });
    expect(replyDraft(mail({ subject: "x".repeat(80) })).subject.length).toBe(80);
    expect(replyDraft(mail({ body: null })).body).toBe("");
    // Verschlüsselte Mail: nie zitieren (Antwort könnte im Klartext hinausgehen).
    expect(replyDraft(mail({ encrypted: true })).body).toBe("");
    expect(boardReplyDraft(mail({ encrypted: true, board: "ampr.notfunk" }), "OE").body).toBe("");
  });

  it("Antwort auf eine Winlink-Mail: Konto Winlink, Adresse unverändert, Betreff bis 128", () => {
    const d = replyDraft(mail({ account: "winlink", from_addr: "x.y@example.org", subject: "s".repeat(140) }));
    expect(d.account).toBe("winlink");
    expect(d.to).toBe("x.y@example.org");
    expect(d.subject.length).toBe(128);
    expect(replyDraft(mail({ account: "winlink", from_addr: "SMTP:a@b.at" })).to).toBe("a@b.at");
    expect(replyDraft(mail({ account: "prbox" })).account).toBe("prbox");
  });
});

describe("Weiterleiten", () => {
  it("Betreff bekommt genau ein Fwd:", () => {
    expect(forwardSubject("Treffen")).toBe("Fwd: Treffen");
    expect(forwardSubject("Fwd: FW: WG: Treffen")).toBe("Fwd: Treffen");
    expect(forwardSubject("Re: Treffen")).toBe("Fwd: Re: Treffen");
  });

  it("Entwurf: An leer, Kopfblock, ganzer Text, Anhänge mit", () => {
    const att = { index: 0, name: "a.png", mime: "image/png", size: 10, image: "image/png" };
    const d = forwardDraft(mail({ id: 4, body: "Hallo\r\nMike\n\n", attachments: [att] }), "KOPF");
    expect(d.to).toBe("");
    expect(d.subject).toBe("Fwd: Treffen");
    expect(d.body).toBe("\n\nKOPF\n\nHallo\nMike\n");
    expect(d.fwd).toEqual({ id: 4, atts: [att] });
    expect(forwardDraft(mail({ body: null }), "K").fwd).toBeUndefined();
  });
});

describe("Sonstiges", () => {
  it("lange Zeilen", () => {
    expect(hasLongLines("x".repeat(79))).toBe(false);
    expect(hasLongLines(`kurz\n${"x".repeat(80)}`)).toBe(true);
  });

  it("Intervall und Ports begrenzen", () => {
    expect(clampInterval("0")).toBe(0);
    expect(clampInterval("-3")).toBe(0);
    expect(clampInterval("2")).toBe(5);
    expect(clampInterval("15")).toBe(15);
    expect(clampInterval("99999")).toBe(1440);
    expect(clampInterval("abc")).toBeNull();
    expect(clampInterval(" ")).toBeNull();
    expect(clampPort("8110")).toBe(8110);
    expect(clampPort("0")).toBeNull();
    expect(clampPort("70000")).toBeNull();
  });

  it("Löschbestätigung je Ordner", () => {
    expect(deleteConfirmKey("inbox")).toBe("mail_confirm_inbox");
    expect(deleteConfirmKey("board")).toBe("mail_confirm_board");
  });

  it("Hinweis nur für neu abgeschlossene Abgleiche mit neuen persönlichen Mails", () => {
    const st = (running: boolean, finished: number, n: number): MailStatus => ({
      running,
      last_ok_ms: null,
      last_report: { new_personal: n, new_board: 0, sent: 0, deleted: 0, errors: [], finished_ms: finished },
      counts: { inbox_unread: 0, outbox: 0, boards: [] },
      enabled: true,
      has_password: true,
      note: null,
    });
    expect(newPersonalToNotify(null, st(false, 10, 2))).toBe(2);
    expect(newPersonalToNotify(10, st(false, 10, 2))).toBe(0);
    expect(newPersonalToNotify(5, st(false, 10, 3))).toBe(3);
    expect(newPersonalToNotify(5, st(true, 10, 3))).toBe(0);
    expect(newPersonalToNotify(null, { ...st(false, 1, 1), last_report: null })).toBe(0);
  });
});

describe("Offener Entwurf", () => {
  it("geändert erst nach Eingaben; nur der aktuelle Entwurf nimmt sie an", () => {
    expect(draftDirty(null)).toBe(false);
    startDraft({ id: null, to: "OE1ABC", subject: "", body: "" });
    const s1 = get(draftSession)!;
    expect(draftDirty(s1)).toBe(false);
    updateDraft(s1.seq, { to: "OE1ABC", subject: "", body: "" });
    expect(draftDirty(get(draftSession))).toBe(false);
    updateDraft(s1.seq, { to: "OE1ABC", subject: "Hallo", body: "" });
    expect(draftDirty(get(draftSession))).toBe(true);
    startDraft({ id: 3, to: "X", subject: "Y", body: "Z", held: true });
    const s2 = get(draftSession)!;
    expect(s2.seq).toBeGreaterThan(s1.seq);
    expect(s2.current.held).toBe(true);
    updateDraft(s1.seq, { to: "alt", subject: "alt", body: "alt" });
    expect(get(draftSession)?.current.to).toBe("X");
    closeDraft();
    expect(get(draftSession)).toBeNull();
  });

  it("Kontowechsel im Entwurf zählt als Änderung", () => {
    startDraft({ id: null, to: "", subject: "", body: "", account: "prbox" });
    const s = get(draftSession)!;
    updateDraft(s.seq, { to: "", subject: "", body: "", account: "prbox" });
    expect(draftDirty(get(draftSession))).toBe(false);
    updateDraft(s.seq, { to: "", subject: "", body: "", account: "winlink" });
    expect(draftDirty(get(draftSession))).toBe(true);
    closeDraft();
  });
});

describe("Rubriken und Countdown", () => {
  it("Kurzname, Empfänger, Zerlegen", () => {
    expect(boardShort("ampr.bbs.oevsv")).toBe("OEVSV");
    expect(boardShort("ampr.bbs.vereine.oevsv")).toBe("OEVSV");
    expect(boardShort("OEVSV")).toBe("OEVSV");
    expect(bulletinTo(" oevsv ", "oe2")).toBe("OEVSV @ OE2");
    expect(splitBulletin("OEVSV @ OE")).toEqual({ board: "OEVSV", dist: "OE" });
    expect(splitBulletin("OE2XZR @ OE2XZR")).toBeNull();
    expect(splitBulletin("OEVSV")).toBeNull();
    expect(addressCall("<oe2xzr@oe2xzr.aut.eu>")).toBe("OE2XZR");
    expect(addressCall("OE5XYZ")).toBe("OE5XYZ");
  });

  it("Beitrag und Antwort in die Rubrik", () => {
    expect(boardDraft("OEVSV", "OE")).toEqual({ id: null, to: "OEVSV @ OE", subject: "", body: "", board: "OEVSV", dist: "OE" });
    const d = boardReplyDraft(mail({ folder: "board", board: "ampr.bbs.oevsv", subject: "Treffen", body: "a\n" }), "WW");
    expect(d).toMatchObject({ to: "OEVSV @ WW", subject: "Re: Treffen", body: "> a\n\n", board: "OEVSV", dist: "WW" });
  });

  it("Entwurf: Änderung an Rubrik oder Verteiler gilt als geändert", () => {
    startDraft(boardDraft("OEVSV", "OE"));
    const seq = get(draftSession)!.seq;
    expect(draftDirty(get(draftSession))).toBe(false);
    updateDraft(seq, { to: "OEVSV @ WW", subject: "", body: "", board: "OEVSV", dist: "WW" });
    expect(draftDirty(get(draftSession))).toBe(true);
    closeDraft();
  });

  it("Countdown", () => {
    expect(fmtCountdown(15 * 60_000)).toBe("15:00");
    expect(fmtCountdown(61_500)).toBe("1:02");
    expect(fmtCountdown(3_725_000)).toBe("1:02:05");
    expect(fmtCountdown(-5)).toBe("0:00");
  });
});

describe("7plus", () => {
  it("has7plusMarker: nur bei „ go_7+. “ im Text", () => {
    expect(has7plusMarker(null)).toBe(false);
    expect(has7plusMarker("")).toBe(false);
    expect(has7plusMarker("Hallo go_7+ ohne Punkt")).toBe(false);
    expect(has7plusMarker("go_7+. am Zeilenanfang ohne Leerzeichen")).toBe(false);
    expect(has7plusMarker("Vorspann\n go_7+. 001 of 005 TEST.ZIP")).toBe(true);
    expect(has7plusMarker(" go_7+. 001 of 001")).toBe(true);
  });

  it("sevenplusLabel: Teil, Teile, vorhanden; Fehler mit Grund", () => {
    setLang("de");
    const tr = get(t);
    const info = { name: "TEST.ZIP", part: 2, parts: 5, have: 3, complete: false, path: null, message: null };
    expect(sevenplusLabel(info, tr)).toBe("7plus: Teil 2 von 5 – 3 von 5 Teilen vorhanden");
    expect(sevenplusLabel({ ...info, have: 0, message: "CRC falsch" }, tr)).toBe("7plus-Fehler: CRC falsch");
    // Fertig mit Hinweis (Satzordner nicht gelöscht): kein Fehler.
    const fertig = { ...info, part: 5, have: 5, complete: true, path: "D:/dl/test.zip", message: "Satzordner nicht gelöscht: x" };
    expect(sevenplusLabel(fertig, tr)).toBe("7plus: Teil 5 von 5 – 5 von 5 Teilen vorhanden");
    setLang("en");
    expect(sevenplusLabel(info, get(t))).toBe("7plus: part 2 of 5 – 3 of 5 parts present");
    setLang("de");
  });

  it("recipientValid: wie die Prüfung in Rust (CALL bzw. CALL @ BOX)", () => {
    for (const ok of ["OE2XZR", "oe2xzr @ oe2xzr", "OE2XZR@OE2XZR.AUT.EU", "7PLUS @ OE", "dl1abc-5 @ db0abc.#bay.deu.eu"]) expect(recipientValid(ok), ok).toBe(true);
    for (const bad of ["", "  ", "OE 2XZR", "OE2XZR @", "@ OE2XZR", "OE2XZR @ BOX!", "Ä1ABC", "OE2XZR @ A @ B"]) expect(recipientValid(bad), bad).toBe(false);
  });
});

describe("Funk holen: Hilfen", () => {
  it("groupOfBoxDir wie in Rust", () => {
    expect(groupOfBoxDir("OEVSV")).toBe("ampr.bbs.oevsv");
    expect(groupOfBoxDir(" VEREINE/OEVSV ")).toBe("ampr.bbs.vereine.oevsv");
    expect(groupOfBoxDir("/a//b/")).toBe("ampr.bbs.a.b");
    expect(groupOfBoxDir("  ")).toBe("");
  });

  it("tcpUsable: ein, eingerichtet und nicht gescheitert; ohne Angabe wie bisher", () => {
    const r = (enabled: boolean, configured: boolean, state: "idle" | "active" | "running" | "failed") => ({ enabled, configured, state, detail: null });
    expect(tcpUsable(null)).toBe(true);
    expect(tcpUsable({} as never)).toBe(true);
    expect(tcpUsable({ tcp: r(true, true, "active") } as never)).toBe(true);
    expect(tcpUsable({ tcp: r(true, true, "idle") } as never)).toBe(true);
    expect(tcpUsable({ tcp: r(false, true, "idle") } as never)).toBe(false);
    expect(tcpUsable({ tcp: r(true, false, "idle") } as never)).toBe(false);
    expect(tcpUsable({ tcp: r(true, true, "failed") } as never)).toBe(false);
  });

  it("airtimeMinutes rundet auf, mindestens 1", () => {
    expect(airtimeMinutes(720)).toBe(12);
    expect(airtimeMinutes(721)).toBe(13);
    expect(airtimeMinutes(5)).toBe(1);
  });

  it("gapBefore: Lücke nach den höheren Nummern, sonst am Ende", () => {
    const it = (n: number | null) => ({ article_no: n }) as never;
    const gaps = [{ board: "B", lo: 10, hi: 19, want: 0 }];
    expect(gapBefore([it(30), it(25), it(5)], gaps[0])).toBe(2);
    expect(gapBefore([it(30), it(null), it(5)], gaps[0])).toBe(2);
    expect(gapBefore([it(30)], gaps[0])).toBe(1);
    expect(gapBefore([], gaps[0])).toBe(0);
  });
});

describe("syncReportNotes", () => {
  const t = (k: string) =>
    (({
      mail_report_radio_box: "über Funk ({box})",
      mail_report_skipped_old: "ältere Nachrichten übersprungen",
      mail_report_debug_hint: "Für die Fehlersuche: Mitschnitt einschalten und den Abgleich wiederholen",
    }) as Record<string, string>)[k] ?? k;
  const base = { new_personal: 0, new_board: 0, sent: 0, deleted: 0, errors: [] as string[], finished_ms: 1, route: "radio" as const };

  it("ohne Box-Angabe nichts (bisherige Anzeige)", () => {
    expect(syncReportNotes(null, t)).toEqual([]);
    expect(syncReportNotes(base, t)).toEqual([]);
  });

  it("Box-Angabe, übersprungene ältere Nachrichten, Hinweise", () => {
    expect(syncReportNotes({ ...base, box_info: "BPQMail 6.0.24.1" }, t)).toEqual(["über Funk (BPQMail 6.0.24.1)"]);
    expect(
      syncReportNotes({ ...base, box_info: "FBB 7.05f", radio_skipped_old: true, hints: ["Funk: Rubrikenfilter"] }, t),
    ).toEqual(["über Funk (FBB 7.05f), ältere Nachrichten übersprungen", "Funk: Rubrikenfilter"]);
  });

  it("Fehler eines BPQ/FBB-Laufs: Hinweis zur Fehlersuche", () => {
    expect(syncReportNotes({ ...base, box_info: "BPQMail 6.0.24.1", errors: ["Funk: x"] }, t)).toEqual([
      "über Funk (BPQMail 6.0.24.1)",
      "Für die Fehlersuche: Mitschnitt einschalten und den Abgleich wiederholen",
    ]);
    // OpenBCM (ohne Box-Angabe): kein Zusatz.
    expect(syncReportNotes({ ...base, errors: ["Funk: x"] }, t)).toEqual([]);
    // Boxtyp nicht erkannt bzw. anders als eingestellt: Hinweis auch ohne Box-Angabe.
    expect(syncReportNotes({ ...base, errors: ["Funk: Boxtyp nicht erkannt: x"], radio_detect_failed: true }, t)).toEqual([
      "Für die Fehlersuche: Mitschnitt einschalten und den Abgleich wiederholen",
    ]);
  });
});
