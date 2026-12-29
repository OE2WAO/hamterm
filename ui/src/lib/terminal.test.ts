import { beforeEach, describe, expect, it, vi } from "vitest";
import { get } from "svelte/store";
import {
  activateWhenOpen,
  activeSession,
  addCommand,
  addSendError,
  applyEvent,
  BLOCK_MAX_CHARS,
  delivered,
  ERROR_CLEAR_MS,
  lastError,
  muted,
  toggleMute,
  setCommandSend,
  TRANSCRIPT_MAX_ENTRIES,
  closeSession,
  notice,
  replaceSession,
  resetTerminal,
  reconnectTarget,
  sessionPath,
  sessions,
  drafts,
  target,
  transcripts,
  unread,
  logTick,
  settings,
  view,
} from "./stores";

const offen = (id: number, incoming = false) =>
  applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote: "OE1XBB-8", port: 1, via: [], incoming, ssid_auto: false, port_name: "" });

describe("Terminal-Zustand aus Ereignissen", () => {
  beforeEach(resetTerminal);

  it("Daten vor SessionOpened gehen nicht verloren", () => {
    applyEvent({ type: "SessionData", id: 2, text: "Hallo" });
    offen(2);
    const l = get(transcripts)[2];
    expect(l[0]).toMatchObject({ k: "out", text: "Hallo" });
    expect(l.some((e) => e.k === "sys" && e.key === "sys_connecting")).toBe(true);
  });

  it("fortlaufende Ausgabe bleibt ein Block", () => {
    offen(1);
    applyEvent({ type: "SessionData", id: 1, text: "a" });
    applyEvent({ type: "SessionData", id: 1, text: "b" });
    expect(get(transcripts)[1].filter((e) => e.k === "out")).toHaveLength(1);
  });

  it("Weiterverbindung über einen Knoten ändert das angezeigte Ziel", () => {
    offen(3);
    expect(target(get(sessions)[0])).toBe("OE1XBB-8");
    applyEvent({ type: "SessionHops", id: 3, hops: ["OE1XBB-1", "OE5DXL"] });
    expect(get(sessions)[0].hops).toEqual(["OE1XBB-1", "OE5DXL"]);
    expect(target(get(sessions)[0])).toBe("OE5DXL");
    applyEvent({ type: "SessionHops", id: 3, hops: [] });
    expect(target(get(sessions)[0])).toBe("OE1XBB-8");
  });

  it("eingehende Verbindung erzeugt Tab und Hinweis", () => {
    offen(5, true);
    expect(get(sessions)).toHaveLength(1);
    expect(get(notice)?.key).toBe("notice_incoming");
  });

  it("Ungelesen zählt nur für inaktive Tabs", () => {
    offen(1);
    offen(2);
    expect(get(activeSession)).toBe(1);
    applyEvent({ type: "SessionData", id: 2, text: "x" });
    applyEvent({ type: "SessionData", id: 1, text: "y" });
    expect(get(unread)).toEqual({ 2: 1 });
  });

  it("Verbunden und Getrennt erscheinen einmal im Verlauf", () => {
    offen(1);
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    applyEvent({ type: "SessionState", id: 1, state: "TimerRecovery", reason: null });
    applyEvent({ type: "SessionState", id: 1, state: "Connected", reason: null });
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: "Remote" });
    const keys = get(transcripts)[1].flatMap((e) => (e.k === "sys" ? [e.key] : []));
    expect(keys).toEqual(["sys_connecting", "sys_connected", "sys_disconnected_reason"]);
    expect(get(sessions)[0].since).not.toBeNull();
  });

  it("Schließen aktiviert den Nachbarn, Neu verbinden übernimmt den Verlauf", () => {
    offen(1);
    offen(2);
    closeSession(1);
    expect(get(activeSession)).toBe(2);
    applyEvent({ type: "SessionData", id: 2, text: "alt" });
    offen(3);
    replaceSession(2, 3);
    expect(get(sessions).map((s) => s.id)).toEqual([3]);
    expect(get(activeSession)).toBe(3);
    expect(get(transcripts)[3].some((e) => e.k === "out" && e.text === "alt")).toBe(true);
  });

  it("Neu verbinden: der neue Tab bleibt an der Stelle des alten (vor und nach SessionOpened)", () => {
    offen(1);
    offen(2);
    offen(3);
    // SessionOpened vor dem connect-Ergebnis
    offen(4);
    replaceSession(2, 4);
    expect(get(sessions).map((s) => s.id)).toEqual([1, 4, 3]);
    // connect-Ergebnis vor SessionOpened
    replaceSession(1, 5);
    expect(get(sessions).map((s) => s.id)).toEqual([4, 3]);
    offen(5);
    expect(get(sessions).map((s) => s.id)).toEqual([5, 4, 3]);
  });

  it("Anruf derselben Gegenstelle: der getrennte Tab nimmt die Verbindung auf", () => {
    offen(1);
    offen(2);
    applyEvent({ type: "SessionData", id: 2, text: "vorher" });
    applyEvent({ type: "SessionState", id: 2, state: "Disconnected", reason: null });
    drafts.update((d) => ({ ...d, 2: "angefangen" }));
    activeSession.set(2);
    offen(3, true);
    expect(get(sessions).map((s) => s.id)).toEqual([1, 3]);
    expect(get(activeSession)).toBe(3);
    const l = get(transcripts)[3];
    expect(l.some((e) => e.k === "out" && e.text === "vorher")).toBe(true);
    expect(l[l.length - 1]).toMatchObject({ k: "sys", key: "sys_incoming" });
    expect(get(drafts)[3]).toBe("angefangen");
  });

  it("Anruf: verbundene Tabs, andere SSID, anderes eigenes Rufzeichen und Knoten-Tabs bleiben", () => {
    const an = (id: number, local: string, remote: string, incoming = false) =>
      applyEvent({ type: "SessionOpened", id, local, remote, port: 1, via: [], incoming, ssid_auto: false, port_name: "" });
    const weg = (id: number) => applyEvent({ type: "SessionState", id, state: "Disconnected", reason: null });
    an(1, "OE2WAO-1", "OE1XBB-8"); // verbunden
    an(2, "OE2WAO-1", "OE1XBB-7");
    weg(2); // andere SSID
    an(3, "OE5ABC-1", "OE1XBB-8");
    weg(3); // anderes eigenes Rufzeichen
    an(4, "OE2WAO-1", "OE1XBB-8");
    applyEvent({ type: "SessionHops", id: 4, hops: ["OE1XYZ"] });
    weg(4); // sprach zuletzt über den Knoten mit einer anderen Station
    activeSession.set(1);
    an(5, "OE2WAO-2", "OE1XBB-8", true);
    expect(get(sessions).map((s) => s.id)).toEqual([1, 2, 3, 4, 5]);
    expect(get(activeSession)).toBe(1);
  });

  it("Anruf in einen getrennten Hintergrund-Tab: der aktive Tab bleibt aktiv", () => {
    offen(1);
    offen(2);
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: null });
    activeSession.set(2);
    offen(3, true);
    expect(get(sessions).map((s) => s.id)).toEqual([3, 2]);
    expect(get(activeSession)).toBe(2);
  });

  it("Pfad aus der Sitzung für einen neuen Kontakt", () => {
    const an = (id: number, remote: string, via: string[], incoming = false) =>
      applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote, port: 1, via, incoming, ssid_auto: false, port_name: "" });
    const s = (id: number) => get(sessions).find((x) => x.id === id)!;
    an(1, "OE1XBB-8", ["DB0ABC"]);
    expect(sessionPath(s(1))).toBe("V DB0ABC");
    an(2, "OE2XGR", ["DB0ABC"]);
    applyEvent({ type: "SessionHops", id: 2, hops: ["OE2XZR", "OE2XZR-8"] });
    expect(target(s(2))).toBe("OE2XZR-8");
    expect(sessionPath(s(2))).toBe("V DB0ABC, OE2XGR, OE2XZR");
    an(3, "OE1XBB-8", ["DB0ABC"], true);
    expect(sessionPath(s(3))).toBe("");
    an(4, "OE2XGR", []);
    const info = { target: "OE2XZR-8", path: "OE2XGR, V DB0XYZ, OE2XZR", step: 3, total: 3, state: { kind: "Done" as const } };
    applyEvent({ type: "Path", id: 4, info });
    applyEvent({ type: "SessionHops", id: 4, hops: ["OE2XZR", "OE2XZR-8"] });
    expect(sessionPath(s(4))).toBe("OE2XGR, V DB0XYZ, OE2XZR");
    // Danach von Hand weiter: der Knoten am Ende des Pfads kommt dazu.
    applyEvent({ type: "SessionHops", id: 4, hops: ["OE2XZR", "OE2XZR-8", "OE5XBL"] });
    expect(sessionPath(s(4))).toBe("OE2XGR, V DB0XYZ, OE2XZR, OE2XZR-8");
  });

  it("Neu verbinden nimmt von Hand verbundene Knoten mit", () => {
    const an = (id: number, remote: string, via: string[], incoming = false) =>
      applyEvent({ type: "SessionOpened", id, local: "OE2WAO-1", remote, port: 1, via, incoming, ssid_auto: false, port_name: "" });
    const ziel = (id: number) => reconnectTarget(get(sessions).find((x) => x.id === id)!);
    an(1, "OE2XGR", ["DB0ABC"]);
    expect(ziel(1)).toEqual({ remote: "OE2XGR", path: "V DB0ABC" });
    applyEvent({ type: "SessionHops", id: 1, hops: ["OE2XZR", "OE2XZR-8"] });
    expect(ziel(1)).toEqual({ remote: "OE2XZR-8", path: "V DB0ABC, OE2XGR, OE2XZR" });
    // Zurück beim Knoten: nur noch bis dorthin.
    applyEvent({ type: "SessionHops", id: 1, hops: [] });
    expect(ziel(1)).toEqual({ remote: "OE2XGR", path: "V DB0ABC" });
    // Über einen Pfad, danach von Hand weiter.
    const pfad = (id: number, path: string) => applyEvent({ type: "Path", id, info: { target: "OE2XZR-8", path, step: 2, total: 2, state: { kind: "Done" } } });
    an(2, "OE2XGR", []);
    pfad(2, "OE2XGR");
    applyEvent({ type: "SessionHops", id: 2, hops: ["OE2XZR-8"] });
    expect(ziel(2)).toEqual({ remote: "OE2XZR-8", path: "OE2XGR" });
    applyEvent({ type: "SessionHops", id: 2, hops: ["OE2XZR-8", "OE5XBL"] });
    expect(ziel(2)).toEqual({ remote: "OE5XBL", path: "OE2XGR, OE2XZR-8" });
    // Hinter einem Befehl am Knoten lässt sich der Pfad nicht verlängern.
    pfad(2, "OE2XGR, !BBS");
    expect(ziel(2)).toEqual({ remote: "OE2XZR-8", path: "OE2XGR, !BBS" });
  });

  it("Verlauf und Ausgabeblöcke sind begrenzt", () => {
    offen(1);
    const zeile = "x".repeat(79) + String.fromCharCode(10);
    for (let i = 0; i < 400; i++) applyEvent({ type: "SessionData", id: 1, text: zeile.repeat(10) });
    const l = get(transcripts)[1];
    expect(l.length).toBeLessThanOrEqual(TRANSCRIPT_MAX_ENTRIES);
    for (const e of l) if (e.k === "out") expect(e.text.length).toBeLessThanOrEqual(BLOCK_MAX_CHARS);
    // nichts geht innerhalb der Grenze verloren, Blöcke enden an Zeilenenden
    const out = l.filter((e) => e.k === "out");
    expect(out.slice(0, -1).every((e) => e.k === "out" && e.text.endsWith(String.fromCharCode(10)))).toBe(true);
    // lange einzelne Ereignisse werden zerlegt
    applyEvent({ type: "SessionData", id: 1, text: "y".repeat(BLOCK_MAX_CHARS * 2 + 5) });
    for (const e of get(transcripts)[1]) if (e.k === "out") expect(e.text.length).toBeLessThanOrEqual(BLOCK_MAX_CHARS);
  });

  it("Delivered-Einträge verschwinden mit dem Tab", () => {
    offen(1);
    offen(2);
    applyEvent({ type: "Delivered", id: 1, send: 3 });
    applyEvent({ type: "Delivered", id: 2, send: 3 });
    closeSession(1);
    expect(Object.keys(get(delivered))).toEqual(["2:3"]);
  });

  it("Stummschaltung gilt je Tab, wandert beim Neuverbinden mit und verschwindet mit dem Tab", () => {
    offen(1);
    offen(2);
    toggleMute(1);
    expect(get(muted)).toEqual({ 1: true });
    toggleMute(2);
    toggleMute(2);
    expect(get(muted)).toEqual({ 1: true });
    offen(3);
    replaceSession(1, 3);
    expect(get(muted)).toEqual({ 3: true });
    closeSession(3);
    expect(get(muted)).toEqual({});
  });

  it("neuer Tab wird aktiv: SessionOpened vor und nach dem connect-Ergebnis", () => {
    offen(1);
    // Ereignis zuerst
    offen(2);
    activateWhenOpen(2);
    expect(get(activeSession)).toBe(2);
    // Ergebnis zuerst
    activateWhenOpen(3);
    expect(get(activeSession)).toBe(2);
    offen(3);
    expect(get(activeSession)).toBe(3);
  });

  it("Neu verbinden: neuer Tab wird aktiv, egal in welcher Reihenfolge", () => {
    offen(1);
    offen(2);
    replaceSession(1, 5);
    offen(5);
    // an der Stelle des alten Tabs (vorne), nicht ganz rechts
    expect(get(sessions).map((s) => s.id)).toEqual([5, 2]);
    expect(get(activeSession)).toBe(5);
    offen(6);
    offen(7);
    replaceSession(6, 7);
    expect(get(activeSession)).toBe(7);
  });

  it("Sendefehler markiert den Befehl; geschlossene Sitzung bleibt ohne Reste", () => {
    offen(1);
    const uid = addCommand(1, "L");
    addSendError(1, uid, "kaputt");
    const l = get(transcripts)[1];
    expect(l.find((e) => e.k === "cmd")).toMatchObject({ failed: true });
    closeSession(1);
    setCommandSend(1, uid, 9);
    addSendError(1, uid, "spät");
    expect(Object.keys(get(transcripts))).toEqual([]);
  });
  it("Neu verbinden friert den Zustellstatus alter Befehle ein", () => {
    offen(1);
    const a = addCommand(1, "L");
    setCommandSend(1, a, 0);
    const b = addCommand(1, "R 5");
    setCommandSend(1, b, 1);
    applyEvent({ type: "Delivered", id: 1, send: 0 });
    applyEvent({ type: "SessionState", id: 1, state: "Disconnected", reason: "Remote" });
    offen(2);
    replaceSession(1, 2);
    // Neue Sitzung vergibt dieselben Sendekennungen; nur 1 wird zugestellt.
    applyEvent({ type: "Delivered", id: 2, send: 1 });
    const cmds = get(transcripts)[2].filter((e) => e.k === "cmd");
    expect(cmds).toEqual([
      expect.objectContaining({ text: "L", send: null, acked: true }),
      expect.objectContaining({ text: "R 5", send: null, acked: false }),
    ]);
    // ein zweites Neu verbinden ändert den eingefrorenen Zustand nicht
    offen(3);
    replaceSession(2, 3);
    expect(get(transcripts)[3].filter((e) => e.k === "cmd").map((e) => e.k === "cmd" && e.acked)).toEqual([true, false]);
  });
  it("letzte Fehlermeldung verschwindet nach einiger Zeit", () => {
    vi.useFakeTimers();
    try {
      lastError.set("eins");
      vi.advanceTimersByTime(ERROR_CLEAR_MS - 1000);
      // neue Meldung startet die Frist neu
      lastError.set("zwei");
      vi.advanceTimersByTime(ERROR_CLEAR_MS - 1);
      expect(get(lastError)).toBe("zwei");
      vi.advanceTimersByTime(1);
      expect(get(lastError)).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("eingehende Verbindungen: Begrüßung, Abweisung, Tab-Fokus", () => {
  beforeEach(resetTerminal);

  it("remote_answer_is_not_marked_as_greeting", () => {
    offen(1, true);
    applyEvent({ type: "Greeting", id: 1, text: "73\n", send: 8, reply: true });
    const e = get(transcripts)[1].find((x) => x.k === "cmd");
    expect(e).toMatchObject({ k: "cmd", text: "73", send: 8, reply: true });
    expect(e).not.toHaveProperty("greeting");
  });

  it("greeting_appears_as_marked_own_entry", () => {
    offen(1, true);
    applyEvent({ type: "Greeting", id: 1, text: "Hallo\nzweite Zeile\n", send: 7 });
    const e = get(transcripts)[1].find((x) => x.k === "cmd");
    // Anzeige wie bei eigener Eingabe: ohne abschließendes Zeilenende.
    expect(e).toMatchObject({ k: "cmd", text: "Hallo\nzweite Zeile", send: 7, greeting: true });
    expect(get(delivered)["1:7"]).toBeUndefined();
    applyEvent({ type: "Delivered", id: 1, send: 7 });
    expect(get(delivered)["1:7"]).toBe(true);
  });

  it("incoming_rejected_only_bumps_log", () => {
    const vorher = get(logTick);
    applyEvent({ type: "IncomingRejected", local: "OE2WAO-1", remote: "OE1XBB-8", port: 1, port_name: "", via: [] });
    expect(get(logTick)).toBe(vorher + 1);
    expect(get(sessions)).toHaveLength(0);
    expect(get(notice)).toBeNull();
    expect(get(transcripts)).toEqual({});
  });

  it("focus_tab_selects_incoming_tab", () => {
    const setze = (focus: boolean) =>
      settings.set({ incoming: { accept: "all", focus_tab: focus } } as never);
    setze(true);
    offen(1);
    view.set("monitor");
    offen(2, true);
    expect(get(activeSession)).toBe(2);
    expect(get(view)).toBe("terminal");
    resetTerminal();
    setze(false);
    offen(1);
    view.set("monitor");
    offen(2, true);
    expect(get(activeSession)).toBe(1);
    expect(get(view)).toBe("monitor");
  });
});

describe("Tabs verschieben", () => {
  it("moveSession ordnet um und bleibt in den Grenzen", async () => {
    const { applyEvent, moveSession, sessions, resetTerminal } = await import("./stores");
    resetTerminal();
    for (const id of [1, 2, 3]) {
      applyEvent({ type: "SessionOpened", id, local: "OE2WAO", remote: `OE1AB-${id}`, port: 1, via: [], incoming: false, ssid_auto: false, port_name: "" });
    }
    const ids = () => get(sessions).map((s) => s.id);
    expect(ids()).toEqual([1, 2, 3]);
    moveSession(1, 2);
    expect(ids()).toEqual([2, 3, 1]);
    moveSession(1, 0);
    expect(ids()).toEqual([1, 2, 3]);
    moveSession(3, -5);
    expect(ids()).toEqual([3, 1, 2]);
    moveSession(3, 99);
    expect(ids()).toEqual([1, 2, 3]);
    moveSession(42, 0);
    expect(ids()).toEqual([1, 2, 3]);
  });
});
