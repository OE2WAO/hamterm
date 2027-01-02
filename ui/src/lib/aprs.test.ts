import { beforeEach, describe, expect, it } from "vitest";
import { get } from "svelte/store";
import type { AprsMsgRow, AprsNetStatus, AprsStation } from "./api";
import {
  aprsRouteMap,
  netRouteHint,
  applyMessage,
  applyStations,
  markReadLocal,
  removeConversation,
  aprsIgnored,
  aprsMessages,
  aprsShownMessages,
  isIgnored,
  aprsStations,
  aprsUnread,
  compass,
  conversations,
  isNewIncoming,
  msgStateLabel,
  retryDelaySec,
  filterStations,
  sortStations,
  groupAt,
  listWindow,
  LABEL_H,
  LABEL_MAX_SHIFT,
  placeLabels,
  centerLabels,
  trackColor,
  fadeLevel,
  trackWindow,
  LOOK_DEFAULT,
  mapBright,
  mapLumFactor,
  hasWeather,
  ViewHistory,
  TRACK_COLORS,
  aprsAscii,
  weatherTempC,
  weatherWind,
  windBarbSvg,
  tempClass,
  durText,
  symbolHtml,
  symbolName,
  symbolSprite,
  tileRange,
  aprsDefaults,
  beaconPreview,
  commentValid,
  defaultMaps,
  encodePosition,
  parseLatLon,
  pathValid,
} from "./aprs";

const st = (key: string, last_ms: number, lat: number | null = null, lon = 0): AprsStation => ({
  key,
  name: key.replace(/^obj:/, ""),
  kind: { type: "Station" },
  symbol: { table: "/", code: ">" },
  pos: lat === null ? null : { lat, lon },
  pos_implausible: false,
  track: [],
  last_ms,
  port: 1,
  via: { type: "Direct" },
  path: "",
  comment: "",
  status: "",
  weather: null,
  raw: [],
  echo_by: null,
});

const msg = (id: number, over: Partial<AprsMsgRow> = {}): AprsMsgRow => ({
  id,
  own_call: "OE2WAO-9",
  peer: "OE2ABC-7",
  outgoing: false,
  text: "Hallo",
  number: "1",
  state: null,
  tries: 0,
  created_ms: id,
  last_tx_ms: null,
  done_ms: null,
  port: 1,
  read: false,
  bulletin: false,
  ...over,
});

const own = { lat: 47.8, lon: 13.04 };

describe("aprs", () => {
  beforeEach(() => {
    aprsStations.set(new Map());
    aprsMessages.set([]);
  });

  it("sortStations nach Entfernung: nächste zuerst, ohne Position zuletzt", () => {
    const l = [st("FERN", 3, 48.8, 13.04), st("OHNE", 2), st("NAH", 1, 47.81, 13.04)];
    expect(sortStations(l, "dist", own).map((s) => s.key)).toEqual(["NAH", "FERN", "OHNE"]);
  });

  it("sortStations nach Zeit: neueste zuerst; nach Rufzeichen alphabetisch", () => {
    const l = [st("B", 1), st("C", 3), st("A", 2)];
    expect(sortStations(l, "time", null).map((s) => s.key)).toEqual(["C", "A", "B"]);
    expect(sortStations(l, "call", null).map((s) => s.key)).toEqual(["A", "B", "C"]);
  });

  it("filterStations: Teilstring ohne Groß/klein", () => {
    const l = [st("OE2XZR-10", 1), st("OE5DXL-9", 2), st("XZR-WX", 3)];
    expect(filterStations(l, "xzr").map((s) => s.key)).toEqual(["OE2XZR-10", "XZR-WX"]);
    expect(filterStations(l, "  ").length).toBe(3);
  });

  it("markReadLocal senkt den Zähler ungelesener Nachrichten", () => {
    aprsMessages.set([
      msg(1),
      msg(2),
      msg(3, { peer: "DL1XYZ" }),
      msg(4, { own_call: "OE2WAO-5" }),
      msg(5, { outgoing: true, read: true, state: "waiting" }),
    ]);
    expect(get(aprsUnread)).toBe(4);
    markReadLocal("OE2WAO-9", "OE2ABC-7");
    expect(get(aprsUnread)).toBe(2);
    expect(get(aprsMessages).filter((m) => m.read).map((m) => m.id)).toEqual([1, 2, 5]);
  });

  it("removeConversation entfernt nur das Gespräch dieses Rufzeichens", () => {
    aprsMessages.set([msg(1), msg(2, { outgoing: true }), msg(3, { peer: "DL1XYZ" }), msg(4, { own_call: "OE2WAO-5" })]);
    removeConversation("OE2WAO-9", "OE2ABC-7");
    expect(get(aprsMessages).map((m) => m.id)).toEqual([3, 4]);
  });

  it("removeConversation nimmt den Umschalter nur beim Rufzeichen der Umschalter zurück", () => {
    aprsRouteMap.set({ call: "OE2WAO-9", routes: { "OE2ABC-7": "rf", DL1XYZ: "net" } });
    removeConversation("OE2WAO-5", "OE2ABC-7");
    expect(get(aprsRouteMap).routes).toEqual({ "OE2ABC-7": "rf", DL1XYZ: "net" });
    removeConversation("OE2WAO-9", "oe2abc-7");
    expect(get(aprsRouteMap)).toEqual({ call: "OE2WAO-9", routes: { DL1XYZ: "net" } });
  });

  it("netRouteHint: Hinweis nach Zustand von NET", () => {
    const tr = (k: string) => k;
    const fmt = (tpl: string, v: Record<string, string>) => `${tpl}(${Object.values(v).join(",")})`;
    const net = (over: Partial<AprsNetStatus>): AprsNetStatus => ({ state: "off", addr: null, verified: false, retry_ms: null, missing: [], ...over });
    expect(netRouteHint(net({}), true, tr, fmt)).toBe("aprs_route_net_off");
    expect(netRouteHint(net({ state: "connected", addr: "x:14580", verified: true }), false, tr, fmt)).toBe("aprs_route_net_off");
    expect(netRouteHint(net({ state: "connecting", addr: "x:14580" }), true, tr, fmt)).toBe("aps_net_connecting(x)");
    expect(netRouteHint(net({ state: "missing", missing: ["server"] }), true, tr, fmt)).toBe("aps_net_missing(aps_net_miss_server)");
    expect(netRouteHint(net({ state: "waiting", retry_ms: 30_000 }), true, tr, fmt)).toBe("aps_net_waiting(aps_net_secs(30))");
    expect(netRouteHint(net({ state: "connected", addr: "x:14580" }), true, tr, fmt)).toBe("aprs_route_net_hint");
    expect(netRouteHint(net({ state: "connected", addr: "x:14580", verified: true }), true, tr, fmt)).toBe("");
  });

  it("Objekte: Sortieren und Suchen nach dem Namen ohne Präfix obj:", () => {
    const l = [st("obj:ZELT", 1), st("BAKE", 2), st("obj:AAA", 3)];
    expect(sortStations(l, "call", null).map((s) => s.key)).toEqual(["obj:AAA", "BAKE", "obj:ZELT"]);
    expect(filterStations(l, "obj").length).toBe(0);
    expect(filterStations(l, "zel").map((s) => s.key)).toEqual(["obj:ZELT"]);
  });

  it("compass auf Deutsch", () => {
    expect(compass(48)).toBe("NO");
    expect(compass(0)).toBe("N");
    expect(compass(359)).toBe("N");
    expect(compass(90)).toBe("O");
    expect(compass(225)).toBe("SW");
    expect(compass(-45)).toBe("NW");
  });

  it("symbolSprite: Feld in der Symbolzeile, Überlagerung bei Alternativsymbolen", () => {
    expect(symbolSprite({ table: "/", code: "!" })).toEqual({ index: 1, overlay: "" });
    expect(symbolSprite({ table: "/", code: "-" })).toEqual({ index: 13, overlay: "" });
    expect(symbolSprite({ table: "\\", code: "!" })).toEqual({ index: 97, overlay: "" });
    expect(symbolSprite({ table: "S", code: "#" })).toEqual({ index: 99, overlay: "S" });
    expect(symbolSprite({ table: "/", code: "~" })).toEqual({ index: 94, overlay: "" });
    expect(symbolSprite(null)).toBeNull();
    expect(symbolSprite({ table: "/", code: " " })).toBeNull();
    expect(symbolSprite({ table: "/", code: "" })).toBeNull();
    expect(symbolSprite({ table: "a", code: "#" })).toBeNull();
    expect(symbolSprite({ table: "/", code: "ä" })).toBeNull();
  });

  it("symbolName: Name nach Feld der Symbolzeile, unbekannt null", () => {
    expect(symbolName({ table: "/", code: "-" })).toBe("House QTH (VHF)");
    expect(symbolName({ table: "/", code: ">" })).toBe("Car");
    expect(symbolName({ table: "\\", code: "!" })).toBe("Emergency (!)");
    expect(symbolName({ table: "S", code: "#" })).toBe("Numbered Star (Green)");
    expect(symbolName({ table: "/", code: "(" })).toBeNull();
    expect(symbolName(null)).toBeNull();
  });

  it("placeLabels: gleicher Standort → Beschriftungen untereinander, frei → unverschoben", () => {
    const at = (key: string, x: number, y: number) => ({ key, x, y, w: 60 });
    const r = placeLabels([at("A", 100, 100), at("B", 100, 100), at("C", 100, 100), at("D", 400, 100)]);
    expect([r.get("A"), r.get("B"), r.get("C"), r.get("D")]).toEqual([0, 1, 2, 0]);
    // Leicht versetzt (weiter hineingezoomt): nur so weit wie nötig.
    const s = placeLabels([at("A", 100, 100), at("B", 100, 100 + LABEL_H)]);
    expect([s.get("A"), s.get("B")]).toEqual([0, 0]);
  });

  it("placeLabels: mehr als LABEL_MAX_SHIFT Ausweichzeilen → Überlappung statt Wanderung", () => {
    const items = Array.from({ length: LABEL_MAX_SHIFT + 3 }, (_, i) => ({ key: `K${i}`, x: 0, y: 0, w: 50 }));
    const r = placeLabels(items);
    expect(Math.max(...r.values())).toBe(LABEL_MAX_SHIFT);
    expect([...r.values()].filter((k) => k === 0).length).toBe(1);
    expect([...r.values()].filter((k) => k === LABEL_MAX_SHIFT).length).toBe(3);
  });

  it("durText: Sekunden, Minuten, Stunden mit Minuten, Tage mit Stunden", () => {
    expect(durText(45_000)).toBe("45 s");
    expect(durText(12 * 60_000 + 30_000)).toBe("12 min");
    expect(durText(60 * 60_000)).toBe("1 h");
    expect(durText(72 * 60_000)).toBe("1 h 12 min");
    expect(durText(51 * 3600_000)).toBe("2 d 3 h");
    expect(durText(-5)).toBe("0 s");
  });

  it("placeLabels: fremde Station weicht nicht aus, sondern bleibt am Symbol (Überdeckung erlaubt)", () => {
    const at = (key: string, x: number, y: number) => ({ key, x, y, w: 80 });
    // Zwei Stationen am selben Standort, eine dritte 20 px tiefer, deren Zeile belegt ist.
    const r = placeLabels([at("A", 100, 100), at("B", 100, 100), at("C", 110, 100 + 20)]);
    expect([r.get("A"), r.get("B"), r.get("C")]).toEqual([0, 1, 0]);
    // Belegt durch eine Station in der Nähe (nicht am selben Standort): kein Wandern.
    const s = placeLabels([at("A", 100, 100), at("B", 130, 105)]);
    expect([s.get("A"), s.get("B")]).toEqual([0, 0]);
  });

  it("groupAt: Stationen am Standort, geklickte zuerst, dann nach Abstand", () => {
    const pts = [
      { key: "A", x: 100, y: 100 },
      { key: "B", x: 108, y: 100 },
      { key: "C", x: 100, y: 101 },
      { key: "D", x: 140, y: 100 },
    ];
    expect(groupAt(pts, "B")).toEqual(["B", "A", "C"]);
    expect(groupAt(pts, "D")).toEqual(["D"]);
    expect(groupAt(pts, "X")).toEqual(["X"]);
  });

  it("symbolHtml: Ausschnitt der Symbolzeile in der gewünschten Größe", () => {
    const h = symbolHtml({ table: "/", code: "-" }, 24);
    expect(h).toContain("background-size:4608px 24px");
    expect(h).toContain("background-position:-312px 0");
    expect(symbolHtml({ table: "S", code: "#" }, 24)).toContain('<span class="ov" style="font-size:12px">S</span>');
    expect(symbolHtml(null, 24)).toContain("aprs-sym none");
  });

  it("applyStations: neu, geändert, entfernt", () => {
    applyStations({ stations: [st("A", 1), st("B", 1)], removed: [] });
    applyStations({ stations: [st("A", 5)], removed: ["B"] });
    const m = get(aprsStations);
    expect([...m.keys()]).toEqual(["A"]);
    expect(m.get("A")?.last_ms).toBe(5);
  });

  it("aprsUnread zählt ungelesene eingehende Nachrichten ohne Bulletins", () => {
    applyMessage(msg(1));
    applyMessage(msg(2, { outgoing: true }));
    applyMessage(msg(3, { bulletin: true, peer: "BLN1/OE2XZR" }));
    applyMessage(msg(4, { read: true }));
    expect(get(aprsUnread)).toBe(1);
    applyMessage(msg(1, { read: true }));
    expect(get(aprsUnread)).toBe(0);
    expect(get(aprsMessages).length).toBe(4);
  });

  it("tileRange: sichtbarer Kachelbereich", () => {
    // Ganze Welt bei Zoom 1: 2×2 Kacheln.
    expect(tileRange({ north: 85, south: -85, west: -180, east: 179.9 }, 1)).toEqual({ x0: 0, x1: 1, y0: 0, y1: 1, count: 4 });
    // Salzburg bei Zoom 9.
    const r = tileRange({ north: 47.85, south: 47.75, west: 13.0, east: 13.1 }, 9);
    expect(r.x0).toBe(274);
    expect(r.y0).toBe(178);
    expect(r.count).toBe((r.x1 - r.x0 + 1) * (r.y1 - r.y0 + 1));
  });
});

describe("Gespräche und Nachrichtenzustand", () => {
  it("conversations: nach letzter Nachricht, ungelesen gezählt, ohne Bulletins", () => {
    const l = [
      msg(1, { peer: "OE2ABC-7", created_ms: 1000 }),
      msg(2, { peer: "OE5DXL-9", created_ms: 3000, read: true }),
      msg(3, { peer: "OE2ABC-7", created_ms: 2000, outgoing: true, state: "acked" }),
      msg(4, { peer: "BLN1/OE5XYZ", created_ms: 9000, bulletin: true }),
      msg(5, { peer: "OE2ABC-7", own_call: "OE2WAO-7", created_ms: 1500 }),
    ];
    const c = conversations(l, "OE2WAO-9");
    expect(c.map((x) => x.peer)).toEqual(["OE5DXL-9", "OE2ABC-7"]);
    expect(c[1]).toMatchObject({ unread: 2, last_ms: 2000 });
    expect(c[1]?.last?.id).toBe(3);
  });

  it("msgStateLabel: waiting mit Versuch und nächstem Zeitpunkt", () => {
    const r = msg(1, { outgoing: true, state: "waiting", tries: 3, last_tx_ms: 1_000_000 });
    const l = msgStateLabel(r, (ms) => `t${ms}`);
    expect(l.key).toBe("aprs_st_waiting");
    expect(l.vars).toEqual({ n: "3", max: "20", time: "t1060000" });
    expect(retryDelaySec(1)).toBe(15);
    expect(retryDelaySec(9)).toBe(3600);
    expect(retryDelaySec(20)).toBe(3600);
  });

  it("msgStateLabel: beim letzten Versuch Aufgabezeit", () => {
    const r = msg(1, { outgoing: true, state: "waiting", tries: 20, last_tx_ms: 1_000_000 });
    expect(msgStateLabel(r, (ms) => `t${ms}`)).toEqual({ key: "aprs_st_last_try", vars: { time: "t4600000" } });
  });

  it("msgStateLabel: übrige Zustände", () => {
    const f = (ms: number) => `t${ms}`;
    expect(msgStateLabel(msg(1, { outgoing: true, state: "queued" }), f).key).toBe("aprs_st_queued");
    expect(msgStateLabel(msg(1, { outgoing: true, state: "paused" }), f).key).toBe("aprs_st_paused");
    expect(msgStateLabel(msg(1, { outgoing: true, state: "acked", done_ms: 5 }), f)).toEqual({ key: "aprs_st_acked", vars: { time: "t5" } });
    expect(msgStateLabel(msg(1, { outgoing: true, state: "rejected" }), f).key).toBe("aprs_st_rejected");
    expect(msgStateLabel(msg(1, { outgoing: true, state: "gave_up" }), f).key).toBe("aprs_st_gave_up");
    expect(msgStateLabel(msg(1, { outgoing: true, state: "sent" }), f).key).toBe("aprs_st_sent");
  });

  it("isNewIncoming nur für neue, ungelesene, nicht-Bulletin-Nachrichten an uns", () => {
    expect(isNewIncoming([], msg(1))).toBe(true);
    expect(isNewIncoming([msg(1)], msg(1))).toBe(false);
    expect(isNewIncoming([], msg(1, { bulletin: true }))).toBe(false);
    expect(isNewIncoming([], msg(1, { outgoing: true }))).toBe(false);
    expect(isNewIncoming([], msg(1, { read: true }))).toBe(false);
  });
});

describe("parseLatLon", () => {
  it("Dezimalgrad", () => {
    expect(parseLatLon("47.8017, 13.0448")).toEqual({ lat: 47.8017, lon: 13.0448 });
    expect(parseLatLon(" -33.5 -70.25 ")).toEqual({ lat: -33.5, lon: -70.25 });
  });
  it("Dezimalgrad mit Himmelsrichtung, wie angezeigt", () => {
    expect(parseLatLon("47.85883, 13.10967")).toEqual({ lat: 47.85883, lon: 13.10967 });
    expect(parseLatLon("-33.50000, -70.25000")).toEqual({ lat: -33.5, lon: -70.25 });
    expect(parseLatLon("47.85883 N 13.10967 E")).toEqual({ lat: 47.85883, lon: 13.10967 });
    expect(parseLatLon("33.5 S, 70.25 W")).toEqual({ lat: -33.5, lon: -70.25 });
    expect(parseLatLon("-33.5 S 70.25 W")).toBeNull();
    expect(parseLatLon("95 N 13 E")).toBeNull();
  });
  it("Grad und Minuten mit Himmelsrichtung dahinter", () => {
    const p = parseLatLon("47°48,10′ N 13°02,69′ O")!;
    expect(p.lat).toBeCloseTo(47 + 48.1 / 60, 6);
    expect(p.lon).toBeCloseTo(13 + 2.69 / 60, 6);
    const s = parseLatLon("33°30.00' S 70°15.00' W")!;
    expect(s.lat).toBeCloseTo(-33.5, 6);
    expect(s.lon).toBeCloseTo(-70.25, 6);
  });
  it("Himmelsrichtung davor", () => {
    const p = parseLatLon("N47 48.10 E13 02.69")!;
    expect(p.lat).toBeCloseTo(47 + 48.1 / 60, 6);
    expect(p.lon).toBeCloseTo(13 + 2.69 / 60, 6);
  });
  it("Locator: Mitte des Feldes", () => {
    const p = parseLatLon("JN67NT")!;
    expect(p.lat).toBeCloseTo(47.8125, 6);
    expect(p.lon).toBeCloseTo(13.125, 6);
  });
  it("Unsinn → null", () => {
    for (const bad of ["", "abc", "47.8", "95, 13", "47, 190", "47°61,00′ N 13°02,69′ O", "N47 48.10", "1,2,3", "NaN, 3"])
      expect(parseLatLon(bad), bad).toBeNull();
  });
});

describe("Bake: Frame und Prüfungen", () => {
  it("encodePosition wie encode::position (Minuten mit Übertrag)", () => {
    expect(encodePosition({ lat: 47.8017, lon: 13.04483 }, "/-", "")).toBe("=4748.10N/01302.69E-");
    expect(encodePosition({ lat: -33.99999, lon: -70.5 }, "\\#", "Hallo")).toBe("=3400.00S\\07030.00W#Hallo");
    expect(encodePosition({ lat: 1, lon: 2 }, "S#", "Grüße")).toBe("=0100.00NS00200.00E#Gr??e");
  });
  it("aprsDefaults enthält die NET-Vorgaben wie das Backend", () => {
    const a = aprsDefaults();
    expect(a.net_enabled).toBe(false);
    expect(a.net_servers).toEqual([
      { addr: "aprs.oe2xzr.hamnet.radio:14580", enabled: true },
      { addr: "euro.aprs2.net:14580", enabled: true },
    ]);
    expect([a.net_radius_km, a.net_filter, a.net_beacon]).toEqual([150, "", true]);
  });
  it("beaconPreview mit und ohne Pfad", () => {
    const a = { ...aprsDefaults(), lat: 47.8017, lon: 13.04483, comment: "hamterm" };
    expect(a.path).toBe("");
    expect(beaconPreview("OE2WAO", a)).toBe("OE2WAO>APHMTM:=4748.10N/01302.69E-hamterm");
    expect(beaconPreview("OE2WAO", { ...a, path: "WIDE2-1" })).toBe("OE2WAO>APHMTM,WIDE2-1:=4748.10N/01302.69E-hamterm");
    expect(beaconPreview("OE2WAO-9", { ...a, path: "" })).toBe("OE2WAO-9>APHMTM:=4748.10N/01302.69E-hamterm");
    expect(beaconPreview("OE2WAO", { ...a, path: "wide1-1, wide2-1" })).toBe("OE2WAO>APHMTM,WIDE1-1,WIDE2-1:=4748.10N/01302.69E-hamterm");
    expect(beaconPreview("OE2WAO", { ...a, lat: null })).toBeNull();
  });
  it("pathValid wie im Backend", () => {
    for (const ok of ["", "WIDE1-1", "wide2-2", "WIDE1-1,WIDE2-1", "OE2XZR-10", "WIDE7-1 OE2XZR"]) expect(pathValid(ok), ok).toBe(true);
    for (const bad of ["WIDE3-3", "WIDE2-3", "WIDE1-1,WIDE2-1,WIDE2-2", "OE2:XZR", "TOOLONGCALL", "OE2XZR-16"]) expect(pathValid(bad), bad).toBe(false);
  });

  it("pathValid zählt Sprünge, nicht Elemente", () => {
    for (const ok of ["WIDE2-2", "WIDE1-1,WIDE2-1", "OE2XZR-10,WIDE2-1", "OE2XZR-10,OE5XBL"]) expect(pathValid(ok), ok).toBe(true);
    for (const bad of ["WIDE2-2,WIDE2-2", "WIDE2-2,WIDE1-1", "OE2XZR-10,WIDE2-2", "TRACE7-7", "TRACE2-1", "TRACE", "RELAY", "WIDE", "WIDE-1", "WIDE2"])
      expect(pathValid(bad), bad).toBe(false);
  });
  it("commentValid: höchstens 43 druckbare ASCII-Zeichen ohne | und ~", () => {
    expect(commentValid("x".repeat(43))).toBe(true);
    expect(commentValid("x".repeat(44))).toBe(false);
    expect(commentValid("a|b")).toBe(false);
    expect(commentValid("Grüße")).toBe(false);
  });
  it("defaultMaps entspricht MapSettings::defaults_maps", () => {
    const attribution = "© OpenStreetMap-Mitwirkende";
    expect(defaultMaps()).toEqual([
      {
        id: "standard",
        name: "Standard",
        ext: "png",
        max_zoom: 19,
        attribution,
        sources: [
          { url: "http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png", enabled: true },
          { url: "https://tile.openstreetmap.org/{z}/{x}/{y}.png", enabled: true },
        ],
      },
      {
        id: "topo",
        name: "Topo",
        ext: "png",
        max_zoom: 16,
        attribution,
        sources: [{ url: "http://osm.oe2xzr.hamnet.radio/osm/tiles_topo/{z}/{x}/{y}.png", enabled: true }],
      },
      {
        id: "sat",
        name: "Satellit",
        ext: "jpg",
        max_zoom: 14,
        attribution,
        sources: [{ url: "http://osm.oe2xzr.hamnet.radio/osm/tiles_sat/{z}/{x}/{y}.jpg", enabled: true }],
      },
    ]);
  });
});

describe("Temperatur und mittige Beschriftung", () => {
  it("liest t in °F aus Wetterberichten und rechnet in °C", () => {
    expect(weatherTempC("@201608z4756.27N/01303.83E_.../...g...t042h99b10018 Ho")).toBe(6);
    expect(weatherTempC("_10090556c220s004g005t-05")).toBe(-21);
    expect(weatherTempC("!4748.21N/01306.58E_090/005g010t086")).toBe(30);
    // komprimiert: Tabelle, 8 Zeichen Position, Symbol, cs, T
    expect(weatherTempC("!/5L!!<*e7_7P[g005t077")).toBe(25);
    expect(weatherTempC("!4748.21N/01306.58E_090/005g010t...")).toBeNull();
    expect(weatherTempC(null)).toBeNull();
    // „t“ in der Position zählt nicht
    expect(weatherTempC("!4748.21N/01306.58E_090/005g010")).toBeNull();
    // Kein Sensor: Manche Stationen senden dafür -999.
    expect(weatherTempC("!L6p,0Rud__ xG.../...g...t-999r...p...P...h00b-154-6LoRa iGate")).toBeNull();
  });
  it("Farben: unter 0 blau, ab 30 orange, dazwischen gelb", () => {
    expect([-1, 0, 29, 30].map(tempClass)).toEqual(["cold", "mild", "mild", "hot"]);
  });
  it("Block am selben Standort steht mittig, Einzelne bleiben", () => {
    const items = [
      { key: "a", x: 100, y: 100, w: 50 },
      { key: "b", x: 101, y: 100, w: 50 },
      { key: "c", x: 100, y: 101, w: 50 },
      { key: "d", x: 400, y: 400, w: 50 },
      { key: "e", x: 700, y: 100, w: 50 },
      { key: "f", x: 702, y: 100, w: 50 },
    ];
    const dy = placeLabels(items);
    expect([...["a", "b", "c"].map((k) => dy.get(k))].sort()).toEqual([0, 1, 2]);
    const c = centerLabels(items, dy);
    expect(["a", "b", "c"].map((k) => c.get(k)).sort()).toEqual([-1, 0, 1]);
    expect(c.get("d")).toBe(0);
    expect(["e", "f"].map((k) => c.get(k)).sort()).toEqual([-0.5, 0.5]);
  });
});

describe("Wind, Windfahne, Spurfarbe, Umschreibung", () => {
  it("Wind aus Position mit Wetter, ohne Position und komprimiert", () => {
    // 5 mph ≈ 4 kn, 220° / 4 mph ≈ 3 kn
    expect(weatherWind("!4748.21N/01306.58E_090/005g010t050")).toEqual({ dir: 90, kn: 4 });
    expect(weatherWind("_10090556c220s004g005t-05")).toEqual({ dir: 220, kn: 3 });
    // komprimiert: Kurs 22·4 = 88°, Geschwindigkeit 1,08^47 − 1 ≈ 36 kn
    expect(weatherWind("!/5L!!<*e7_7P[g005t077")).toEqual({ dir: 88, kn: 36 });
    // Nord als 360, nicht 0
    expect(weatherWind("!4748.21N/01306.58E_000/020t050")).toEqual({ dir: 360, kn: 17 });
  });

  it("kein Wind bei fehlender Angabe oder Unsinn; Windstille mit 0 kn als Kreis", () => {
    expect(weatherWind("@201608z4756.27N/01303.83E_.../...g...t042")).toBeNull();
    expect(weatherWind("!L5L[AQ2EH_ xG.../...g...t044")).toBeNull();
    // S55UMX-6: 359/000 = Windstille
    const calm = weatherWind("!4630.98N/01535.50E_359/000g000t212r000p000b09315h00PIC WS POHORJE 934m");
    expect(calm).toEqual({ dir: 359, kn: 0 });
    expect(windBarbSvg(calm!)).toContain("<circle");
    expect(windBarbSvg(calm!)).not.toContain("<path");
    // LoRa APRS: ddd/sss nach komprimierter Position
    expect(weatherWind("!L5L[AQ2EH_ xG180/010t044")).toEqual({ dir: 180, kn: 9 });
    expect(weatherWind("!4748.21N/01306.58E_400/010t050")).toBeNull();
    expect(weatherWind("!4748.21N/01306.58E_t050")).toBeNull();
    expect(weatherWind(null)).toBeNull();
  });

  it("Windfahne: Wimpel 50, langer Strich 10, kurzer 5 kn; gedreht nach der Richtung", () => {
    const zaehle = (svg: string) => {
      const d = /<path d="([^"]*)" stroke="currentColor"/.exec(svg)?.[1] ?? "";
      const f = /<path d="([^"]*)" fill="currentColor"/.exec(svg)?.[1] ?? "";
      return { striche: (d.match(/M/g) ?? []).length - 1, wimpel: (f.match(/Z/g) ?? []).length };
    };
    const svg65 = windBarbSvg({ dir: 270, kn: 65 });
    expect(svg65).toContain('rotate(270)');
    // Kein Schein hinter der Fahne.
    expect(svg65).not.toContain("#fff");
    expect(zaehle(svg65)).toEqual({ striche: 2, wimpel: 1 });
    expect(zaehle(windBarbSvg({ dir: 90, kn: 15 }))).toEqual({ striche: 2, wimpel: 0 });
    expect(zaehle(windBarbSvg({ dir: 90, kn: 2 }))).toEqual({ striche: 0, wimpel: 0 });
    // Südhalbkugel: Striche auf der anderen Seite
    expect(windBarbSvg({ dir: 90, kn: 10 })).toContain("L10 ");
    expect(windBarbSvg({ dir: 90, kn: 10 }, true)).toContain("L-10 ");
  });

  it("Spurfarbe je Station fest und aus der Palette", () => {
    expect(trackColor("OE2WAO-9")).toBe(trackColor("OE2WAO-9"));
    expect(TRACK_COLORS).toContain(trackColor("OE5DXL"));
    const farben = new Set(["OE2WAO-9", "OE5DXL", "OE2XZR-10", "OE1ABC", "DL1XYZ-7", "OE3KLU"].map(trackColor));
    expect(farben.size).toBeGreaterThanOrEqual(4);
  });

  it("Text wie gesendet: Umlaute umgeschrieben, sonst ? außerhalb von ASCII", () => {
    expect(aprsAscii("Grüße aus Österreich")).toBe("Gruesse aus Oesterreich");
    expect(aprsAscii("5 € ok")).toBe("5 ? ok");
  });
});

describe("Kartenhelligkeit wie aprsmap", () => {
  it("je Karte, in linearem Licht mit Bildschirm-Gamma", () => {
    expect(mapBright(LOOK_DEFAULT, "standard")).toBe(30);
    expect(mapBright(LOOK_DEFAULT, "sat")).toBe(100);
    expect(mapBright({ ...LOOK_DEFAULT, map_bright: {}, map: 50 }, "eigene")).toBe(50);
    expect(mapLumFactor(30, 2.2)).toBeCloseTo(0.579, 3);
    expect(mapLumFactor(100, 2.2)).toBe(1);
    expect(mapLumFactor(0, 2.2)).toBe(0);
  });
});

describe("Ausblenden, Wetter vorhanden, Ansichtsverlauf", () => {
  const look = { full_min: 60, fade_min: 30 };
  it("voll sichtbar, dann ausblenden bis 0,23, danach weg", () => {
    expect(fadeLevel(0, look)).toBe(1);
    expect(fadeLevel(60 * 60_000, look)).toBe(1);
    expect(fadeLevel(75 * 60_000, look)).toBe(0.6);
    expect(fadeLevel(90 * 60_000, look)).toBe(0);
    expect(fadeLevel(5 * 60_000, { full_min: 0, fade_min: 0 })).toBe(0);
  });

  it("Spur: nur Punkte innerhalb von voll sichtbar + ausblenden, ältere fallen hinten weg", () => {
    const jetzt = 1_000 * 60_000;
    const p = (minAlt: number) => ({ ms: jetzt - minAlt * 60_000 });
    const spur = [p(200), p(120), p(90), p(60), p(10)];
    expect(trackWindow(spur, jetzt, look)).toEqual([p(90), p(60), p(10)]);
    expect(trackWindow(spur, jetzt + 60 * 60_000, look)).toEqual([p(10)]);
    expect(trackWindow(spur, jetzt + 200 * 60_000, look)).toEqual([]);
    const frisch = [p(30), p(5)];
    expect(trackWindow(frisch, jetzt, look)).toBe(frisch);
  });

  it("Wetterdaten nur mit mindestens einem gültigen Wert", () => {
    expect(hasWeather("!4748.21N/01306.58E_.../...g...t050")).toBe(true);
    expect(hasWeather("_10090556c...s...g...t...h55")).toBe(true);
    expect(hasWeather("!4748.21N/01306.58E_.../...g...t...")).toBe(false);
    expect(hasWeather(null)).toBe(false);
  });

  it("Verlauf: zuletzt zuerst, keine Doppel, begrenzt", () => {
    const h = new ViewHistory(2);
    const v = (zoom: number) => ({ lat: 47, lon: 13, zoom, only: null, wx: 0 as const, rf: null });
    h.push(v(9));
    h.push(v(9));
    expect(h.size).toBe(1);
    h.push(v(10));
    h.push(v(11));
    expect(h.size).toBe(2);
    expect(h.pop()?.zoom).toBe(11);
    expect(h.pop()?.zoom).toBe(10);
    expect(h.pop()).toBeNull();
  });
});

describe("listWindow", () => {
  it("nur sichtbare Zeilen mit Rand", () => {
    expect(listWindow(1000, 0, 460, 46, 5)).toEqual({ start: 0, end: 16 });
    expect(listWindow(1000, 4600, 460, 46, 5)).toEqual({ start: 95, end: 116 });
  });
  it("Ränder und zu weit geblättert", () => {
    expect(listWindow(0, 0, 460, 46, 5)).toEqual({ start: 0, end: 0 });
    expect(listWindow(3, 99999, 460, 46, 5)).toEqual({ start: 0, end: 3 });
    expect(listWindow(1000, 99999, 460, 46, 5)).toEqual({ start: 985, end: 1000 });
    expect(listWindow(1000, -50, 460, 46, 5)).toEqual({ start: 0, end: 16 });
  });
});

describe("ignored senders", () => {
  it("matches like the engine", () => {
    const l = ["OE0AAA", "oe0bbb-9", "OE0CCC-0"];
    for (const c of ["OE0AAA", "OE0AAA-7", "oe0aaa-L4", "OE0BBB-9", "OE0CCC"]) expect(isIgnored(l, c), c).toBe(true);
    for (const c of ["OE0AAAB", "OE0AA", "OE0BBB", "OE0BBB-10", "OE0CCC-1", ""]) expect(isIgnored(l, c), c).toBe(false);
  });

  it("hides their messages and bulletins and brings them back", () => {
    const row = (id: number, peer: string, bulletin = false) => ({ id, peer, bulletin, own_call: "OE2WAO", outgoing: false, read: false }) as AprsMsgRow;
    aprsMessages.set([row(1, "OE0AAA-7"), row(2, "OE0BBB"), row(3, "BLN1/OE0AAA", true), row(4, "BLN1/OE0BBB", true)]);
    aprsIgnored.set(["OE0AAA"]);
    expect(get(aprsShownMessages).map((m) => m.id)).toEqual([2, 4]);
    expect(get(aprsUnread)).toBe(1);
    aprsIgnored.set([]);
    expect(get(aprsShownMessages)).toHaveLength(4);
    aprsMessages.set([]);
  });
});
