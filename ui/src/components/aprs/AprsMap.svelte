<script lang="ts">
  // Karte im Bereich APRS: Leaflet ohne Animationen, Kacheln über `hamtile`
  // (oder als Rückfall über IPC), Stationssymbole, Spuren, Kartenleiste.
  import { onMount, tick, untrack } from "svelte";
  import L from "leaflet";
  import "leaflet/dist/leaflet.css";
  import { aprsElevation, aprsElevations, aprsHeardPaths, aprsNetView, tileGet, tileReload, tileStatus, tileUrl, tileViaIpc, type AprsStation, type MapDef, type TileStatus } from "../../lib/api";
  import {
    aprsDefaults,
    aprsMuted,
    aprsSelected,
    aprsSideOpen,
    aprsTrackPick,
    trackPickSeen,
    fadeLevel,
    trackWindow,
    hasWeather,
    LOOK_DEFAULT,
    mapBright,
    mapLumFactor,
    ViewHistory,
    aprsPickPosition,
    bearingDeg,
    centerLabels,
    distanceKm,
    groupAt,
    LABEL_H,
    mapView,
    placeLabels,
    RELOAD_MAX_TILES,
    symbolHtml,
    symbolOf,
    tempClass,
    tileRange,
    trackColor,
    TRACK_COLORS,
    weatherTempC,
    weatherWind,
    windBarbSvg,
    type MapViewState,
    type Position,
  } from "../../lib/aprs";
  import { keepLevels, keepTileLayer } from "../../lib/keepTiles";
  import type { MapLook } from "../../lib/api";
  import MapViewMenu from "./MapViewMenu.svelte";
  import { TEMP_MAX, TEMP_MIN, tempColorSmooth, tempGrid, tempImpossible, tempOutliers, tempRadius, type TempStation } from "../../lib/tempMap";
  import { weatherValues } from "../../lib/wxGraph";
  import WxGraphs from "./WxGraphs.svelte";
  import TrackGraphs from "./TrackGraphs.svelte";
  import { filterTrack, type FilteredTrack } from "../../lib/trackFilter";
  import { fmtCoord, fmtDist, fmtHeight, tempValue, toLocator, units } from "../../lib/units";
  import { rfView, rfWeight, type HeardPath, type RfView } from "../../lib/rfPaths";
  import { errText } from "../../lib/engineText";
  import { fill, lang, t } from "../../lib/i18n";
  import { changeSettings, settings, settingsPanel, view } from "../../lib/stores";
  import { emergencies, emergencyIndex, emergencyJump, watchHeight } from "../../lib/aprsEmergency";
  import AprsEmergency from "./AprsEmergency.svelte";
  import { objectDraft, ownObjects, placeDraft } from "../../lib/aprsObjects";
  import Icon from "../Icon.svelte";

  let {
    stations,
    selected,
    own,
    query = $bindable(""),
    onpick,
    onclear,
    sideOpen,
    ontoggleside,
    unread = 0,
    onmessage,
    placing = false,
  }: {
    stations: AprsStation[];
    selected: string | null;
    own: Position | null;
    query?: string;
    /** Klick auf ein Symbol: die Stationen an diesem Standort, die geklickte zuerst. */
    onpick: (keys: string[]) => void;
    /** Klick in die freie Karte: Auswahl aufheben. */
    onclear: () => void;
    /** Seitenleiste offen; mit `ontoggleside` erscheint rechts oben der Knopf zum Auf-/Zuklappen. */
    sideOpen?: boolean;
    ontoggleside?: () => void;
    /** Ungelesene Nachrichten: Zahl am Knopf, solange die Seitenleiste zugeklappt ist. */
    unread?: number;
    /** Taste M: Nachricht an die gewählte Station schreiben. */
    onmessage?: (key: string) => void;
    /** Objektformular offen: Klicks setzen die Position des Objekts. */
    placing?: boolean;
  } = $props();

  /** Ausgangslage ohne eigene Position und ohne Stationen. */
  const SALZBURG: Position = { lat: 47.8, lon: 13.04 };
  const SALZBURG_ZOOM = 9;
  /** Kleinstes Zoomfenster in Pixeln (darunter: nur ein Klick). */
  const ZOOMBOX_MIN = 8;
  const NAH_ZOOM = 11;

  let el: HTMLDivElement | undefined = $state();
  let map: L.Map | null = null;
  let layer: L.TileLayer | null = null;
  let layerFor = "";
  /** Wechselt mit jeder neu angelegten Karte (Effekte für Kacheln und Symbole). */
  let mapReady = $state(0);

  let showTracks = $state(true);
  let showNames = $state(true);
  /** Nur diese Station (Klick auf ihre Spur); `null` = alle. */
  let only = $state<string | null>(null);
  /** Taste w (wie aprsmap): 0 = alle, 1 = nur Wetterstationen, 2 = Temperaturkarte. */
  let wxMode = $state<0 | 1 | 2>(0);
  /** Taste T: Alter des letzten Empfangs an der Beschriftung. */
  let showAge = $state(false);
  /** Taste ~: eigene Spurfarbe je Station (Index in TRACK_COLORS), nur für diese Sitzung. */
  let colorPick = $state<Record<string, number>>({});
  /** Taste \ bzw. ?: Liste der Tastenkürzel. */
  let keysOpen = $state(false);
  /** Taste Tab: zweite Ansicht zum Hin- und Herschalten. */
  let tabView: MapViewState | null = null;
  /** Wechselt mit jedem Verschieben/Zoomen (nur sichtbare Stationen werden gezeichnet). */
  let viewTick = $state(0);
  let searchEl: HTMLInputElement | undefined = $state();
  let menuOpen = $state(false);
  /** Uhr für das Ausblenden nach Alter (jede Minute). */
  let now = $state(Date.now());
  /** Regler werden gezogen: Vorschau, gespeichert erst beim Loslassen. */
  let lookDraft = $state<MapLook | null>(null);
  let look = $derived<MapLook>(lookDraft ?? { ...LOOK_DEFAULT, ...($settings?.map?.look ?? {}) });
  /** Frühere Ansichten für den Rechtsklick (zurück, Schritt für Schritt). */
  const history = new ViewHistory();
  let restoring = false;
  let reloading = $state(false);
  let reloadMsg = $state("");
  let reloadTimer: ReturnType<typeof setTimeout> | undefined;
  let tstat = $state<TileStatus | null>(null);
  /** Zoomstufe der Karte (Anzeige in der Kartenleiste unten). */
  let zoom = $state(0);
  /** Kartenpunkt unter dem Mauszeiger und Geländehöhe dort (`null` = keine SRTM-Datei). */
  let cursor = $state<Position | null>(null);
  let cursorHeight = $state<number | null>(null);
  /** Aufgezogenes Zoomfenster (rechte Maustaste), in Pixeln der Karte. */
  let zoomBox = $state<{ x: number; y: number; w: number; h: number } | null>(null);

  const hatQuelle = (m: MapDef) => m.sources.some((s) => s.enabled);
  let maps = $derived($settings?.map?.maps ?? []);
  let activeId = $derived($settings?.map?.active ?? "");
  let activeMap = $derived(maps.find((m) => m.id === activeId) ?? maps[0] ?? null);
  /** Auswahl: Karten mit eingeschalteter Quelle, die aktive immer. */
  let choices = $derived(maps.filter((m) => hatQuelle(m) || m.id === activeMap?.id));
  let offline = $derived(!activeMap || !hatQuelle(activeMap) || tstat?.offline === true);

  const esc = (s: string) =>
    s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c] ?? c);

  function startView(): { center: Position; zoom: number } {
    if (mapView.center) return { center: mapView.center, zoom: mapView.zoom };
    if (own) return { center: own, zoom: NAH_ZOOM };
    const latest = stations.filter((s) => s.pos && !s.pos_implausible).sort((a, b) => b.last_ms - a.last_ms)[0];
    if (latest?.pos) return { center: latest.pos, zoom: NAH_ZOOM };
    return { center: SALZBURG, zoom: SALZBURG_ZOOM };
  }

  onMount(() => {
    if (!el) return;
    const v = startView();
    const m = L.map(el, {
      zoomAnimation: false,
      fadeAnimation: false,
      markerZoomAnimation: false,
      inertia: false,
      attributionControl: true,
    });
    m.attributionControl?.setPrefix(false);
    m.setView([v.center.lat, v.center.lon], v.zoom, { animate: false });
    zoom = m.getZoom();
    m.on("zoomend", () => {
      zoom = m.getZoom();
      layoutLabels();
    });
    m.on("mousemove", (e: L.LeafletMouseEvent) => {
      cursor = { lat: e.latlng.lat, lon: L.Util.wrapNum(e.latlng.lng, [-180, 180], true) };
      askHeight();
    });
    m.on("mouseout", () => {
      cursor = null;
      heightFor = "";
      cursorHeight = null;
    });
    // Vor jeder Bewegung die bisherige Ansicht merken (nicht beim Zurückgehen selbst).
    m.on("movestart", () => {
      if (!restoring) pushView();
    });
    m.on("move", () => {
      if (emgItem?.open) moveTick++;
    });
    m.on("moveend", () => {
      viewTick++;
      const c = m.getCenter();
      mapView.center = { lat: c.lat, lon: c.lng };
      mapView.zoom = m.getZoom();
    });
    m.on("click", (e: L.LeafletMouseEvent) => {
      if ($aprsPickPosition) void pickAt(e.latlng.lat, e.latlng.lng);
      else if (placing) placeAt(e.latlng);
      else {
        rfKey = null;
        onclear();
      }
    });
    // Eigene Ebene für Wegpunkte (Canvas: viele Punkte ohne viele DOM-Knoten).
    // Ohne Mausereignisse, sonst läge die Zeichenfläche über den anklickbaren Spuren.
    for (const [name, z] of [["aprsRf", "440"], ["aprsWp", "450"]] as const) {
      const pane = m.createPane(name);
      pane.style.zIndex = z;
      pane.style.pointerEvents = "none";
    }
    // Klickflächen der Wegpunkte der gewählten Station (SVG: nur die Kreise selbst fangen Klicks,
    // die Spuren darunter bleiben anklickbar) und der markierte Punkt über den Symbolen, sonst
    // wäre der neueste unter dem Stationssymbol verdeckt.
    for (const [name, z] of [["aprsHit", "455"], ["aprsPick", "620"]] as const) {
      const pane = m.createPane(name);
      pane.style.zIndex = z;
      pane.style.pointerEvents = "none";
    }
    map = m;
    mapReady++;
    const clock = setInterval(() => (now = Date.now()), 60_000);
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => m.invalidateSize());
    ro?.observe(el);
    // Kachelstand für die Kartenleiste, solange die Karte sichtbar ist.
    const poll = () =>
      tileStatus()
        .then((s) => {
          // Antwort zu einer anderen (vorher gewählten) Karte verwerfen.
          if (s.map === activeMap?.id) tstat = s;
        })
        .catch(() => {});
    poll();
    const iv = setInterval(poll, 2000);
    const stopBox = boxZoom(m, el);
    return () => {
      stopBox();
      clearInterval(clock);
      clearTimeout(checkTimer);
      clearTimeout(tempTimer);
      clearTimeout(netViewTimer);
      if (netViewSent) void aprsNetView(null).catch(() => {});
      clearTemp();
      aprsPickPosition.set(false);
      clearInterval(iv);
      clearTimeout(reloadTimer);
      ro?.disconnect();
      for (const e of markers.values()) {
        e.marker.remove();
        e.line?.remove();
        e.wp?.remove();
      }
      markers.clear();
      m.remove();
      map = null;
      layer = null;
      layerFor = "";
    };
  });

  // ---- Höhe unter dem Mauszeiger: höchstens eine Abfrage zugleich ----
  let heightBusy = false;
  let heightFor = "";
  const heightKey = (p: Position) => `${p.lat.toFixed(4)},${p.lon.toFixed(4)}`;

  function askHeight(): void {
    const p = cursor;
    if (heightBusy || !p || heightKey(p) === heightFor) return;
    heightBusy = true;
    heightFor = heightKey(p);
    aprsElevation(p.lat, p.lon)
      .then((h) => {
        if (cursor) cursorHeight = h;
      })
      .catch(() => (cursorHeight = null))
      .finally(() => {
        heightBusy = false;
        // Inzwischen weiterbewegt: die letzte Position nachfragen.
        if (cursor && heightKey(cursor) !== heightFor) askHeight();
      });
  }

  /** Zoomfenster mit der rechten Maustaste (wie aprsmap): aufziehen, beim Loslassen hineinzoomen. */
  function boxZoom(m: L.Map, host: HTMLElement): () => void {
    let start: L.Point | null = null;
    const clamp = (v: number, max: number) => Math.max(0, Math.min(max, v));
    const move = (e: MouseEvent) => {
      if (!start) return;
      const p = m.mouseEventToContainerPoint(e);
      const size = m.getSize();
      const x = clamp(p.x, size.x);
      const y = clamp(p.y, size.y);
      zoomBox = { x: Math.min(start.x, x), y: Math.min(start.y, y), w: Math.abs(x - start.x), h: Math.abs(y - start.y) };
    };
    const end = () => {
      start = null;
      zoomBox = null;
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    const up = (e: MouseEvent) => {
      if (e.button !== 2) return;
      const b = zoomBox;
      end();
      // Rechtsklick ohne Aufziehen: vorherige Ansicht.
      if (!b || b.w < ZOOMBOX_MIN || b.h < ZOOMBOX_MIN) {
        back();
        return;
      }
      const bounds = L.latLngBounds(m.containerPointToLatLng([b.x, b.y]), m.containerPointToLatLng([b.x + b.w, b.y + b.h]));
      m.fitBounds(bounds, { animate: false });
    };
    const down = (e: MouseEvent) => {
      if (e.button !== 2) return;
      e.preventDefault();
      start = m.mouseEventToContainerPoint(e);
      zoomBox = { x: start.x, y: start.y, w: 0, h: 0 };
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", up);
    };
    const menu = (e: MouseEvent) => e.preventDefault();
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape" && start) end();
    };
    host.addEventListener("mousedown", down);
    host.addEventListener("contextmenu", menu);
    window.addEventListener("keydown", key);
    return () => {
      end();
      host.removeEventListener("mousedown", down);
      host.removeEventListener("contextmenu", menu);
      window.removeEventListener("keydown", key);
    };
  }

  /** Kachel-Ebene über IPC: Bytes holen, als Blob-URL zeigen und die URL wieder freigeben. */
  function ipcLayer(def: MapDef, opts: L.TileLayerOptions): L.TileLayer {
    // Leaflet setzt `src` vor `tileunload` schon auf ein leeres Bild: die URL je Kachel merken.
    const blobs = new WeakMap<HTMLImageElement, string>();
    const unloaded = new WeakSet<HTMLImageElement>();
    const free = (img: HTMLImageElement) => {
      const url = blobs.get(img);
      if (url === undefined) return;
      blobs.delete(img);
      URL.revokeObjectURL(url);
    };
    const IpcLayer = keepLevels(L.TileLayer).extend({
      createTile(coords: L.Coords, done: L.DoneCallback): HTMLElement {
        const img = document.createElement("img");
        img.alt = "";
        tileGet(def.id, coords.z, coords.x, coords.y)
          .then((buf) => {
            // Kachel schon entladen (verschoben/gezoomt): keine URL mehr anlegen.
            if (unloaded.has(img)) return;
            const url = URL.createObjectURL(new Blob([buf]));
            blobs.set(img, url);
            img.onload = () => {
              free(img);
              done(undefined, img);
            };
            img.onerror = () => {
              free(img);
              done(new Error("Kachel unlesbar"), img);
            };
            img.src = url;
          })
          .catch((e) => {
            if (!unloaded.has(img)) done(e instanceof Error ? e : new Error(String(e)), img);
          });
        return img;
      },
    });
    const Ctor = IpcLayer as unknown as new (url: string, o: L.TileLayerOptions) => L.TileLayer;
    const l = new Ctor("", opts);
    l.on("tileunload", (e: L.TileEvent) => {
      const img = e.tile as HTMLImageElement;
      unloaded.add(img);
      free(img);
    });
    return l;
  }

  // Kachel-Ebene der aktiven Karte (neu bei anderer Karte, Zoomgrenze oder Quellenhinweis).
  $effect(() => {
    mapReady;
    const def = activeMap;
    const m = map;
    if (!m) return;
    const sig = def ? `${def.id}|${def.max_zoom}|${def.attribution}` : "";
    if (sig === layerFor) return;
    layer?.remove();
    layer = null;
    layerFor = sig;
    tstat = null;
    if (!def) return;
    // Nicht weiter hineinzoomen, als die Karte Kacheln hat (sonst graue Flächen).
    const opts: L.TileLayerOptions = {
      maxZoom: def.max_zoom,
      maxNativeZoom: def.max_zoom,
      attribution: esc(def.attribution),
    };
    // Beim Zoomen bleibt die vorige Stufe vergrößert stehen, bis die neuen Kacheln da sind.
    layer = tileViaIpc ? ipcLayer(def, opts) : keepTileLayer(tileUrl(def.id), opts);
    layer.addTo(m);
  });

  // ---- Symbole und Spuren: nur geänderte neu zeichnen ----
  type Eintrag = {
    marker: L.Marker;
    name: string;
    tmp: string;
    sig: string;
    posSig: string;
    line: L.Polyline | null;
    lineSig: string;
    wp: L.LayerGroup | null;
    wpSig: string;
    fade: number;
  };
  let wpRenderer: L.Renderer | null = null;
  /** Beschriftungen neu staffeln nötig (neue/entfernte Stationen, Position, Name, Zoom). */
  let labelsDirty = true;

  /** Stationen an der Stelle eines Symbols (Pixelabstand bei der aktuellen Zoomstufe). */
  function pickGroup(key: string): void {
    const m = map;
    if (!m) return onpick([key]);
    const pts = [...markers].map(([k, e]) => {
      const p = m.latLngToContainerPoint(e.marker.getLatLng());
      return { key: k, x: p.x, y: p.y };
    });
    onpick(groupAt(pts, key));
  }

  /** Beschriftungen gestaffelt, damit Stationen am selben Standort lesbar bleiben. */
  function layoutLabels(): void {
    const m = map;
    if (!m || !showNames) {
      labelsDirty = false;
      return;
    }
    const items: { key: string; x: number; y: number; w: number }[] = [];
    const els = new Map<string, HTMLElement>();
    for (const [k, e] of markers) {
      const lbl = e.marker.getElement()?.querySelector<HTMLElement>(".lbl");
      if (!lbl) continue;
      const p = m.latLngToContainerPoint(e.marker.getLatLng());
      // Beschriftung: 16 px rechts der Mitte, 9 px über ihr (siehe .lbl); Zeichen ≈ 6,7 px,
      // Temperatur mit Abstand und Rand etwa 2 Zeichen mehr.
      const len = e.name.length + (e.tmp ? e.tmp.length + 2 : 0) + (showAge ? 5 : 0);
      items.push({ key: k, x: p.x + 16, y: p.y - 9, w: len * 6.7 + 4 });
      els.set(k, lbl);
    }
    // Untereinander gesetzte Beschriftungen eines Standorts mittig zum Symbol.
    const dy = centerLabels(items, placeLabels(items));
    for (const [k, lbl] of els) {
      // Im Notfall bleibt das Rufzeichen im Rahmen.
      const n = emgKinds.has(k) ? 0 : (dy.get(k) ?? 0);
      const tf = n ? `translateY(${n * LABEL_H}px)` : "";
      if (lbl.style.transform !== tf) lbl.style.transform = tf;
    }
    labelsDirty = false;
  }
  const markers = new Map<string, Eintrag>();
  /** Stationen mit gemeldetem Notfall (Rahmen), bis die Meldung geschlossen oder aufgehoben ist. */
  let emgKinds = $derived(new Map($emergencies.map((i) => [i.alert.key, i.alert.kind === "Test" ? "test" : "real"] as const)));
  /** Unplausible Temperaturen: Station → Wetterbericht, für den das gilt (graue Pille). */
  let badTemps = $state.raw(new Map<string, string | null>());
  /** Spurfilter (Taste f, wie aprsmap), ab Werk an. */
  let trackFilter = $derived($settings?.map?.track_filter ?? true);
  /** Gefilterte Spuren; jede Änderung einer Station bringt ein neues Feld `track`. */
  const filtered = new WeakMap<AprsStation["track"], FilteredTrack>();

  /** Sichtbare Punkte der Spur, je nach Spurfilter. */
  function visTrack(s: AprsStation, on: boolean): FilteredTrack {
    if (!on) return { points: s.track, hidden: "" };
    let f = filtered.get(s.track);
    if (!f) filtered.set(s.track, (f = filterTrack(s.track, s.speed_kmh, s.symbol)));
    return f;
  }

  /** Umschließendes Rechteck je Spur; die Punktzahl erkennt ein verschobenes Zeitfenster. */
  const boxes = new WeakMap<AprsStation["track"], { n: number; north: number; south: number; east: number; west: number }>();

  /** Rechteck der angezeigten Spur (ab zwei Punkten, sonst gibt es keine Linie). */
  function trackBox(points: AprsStation["track"], nowMs: number, lk: MapLook) {
    const tr = trackWindow(points, nowMs, lk);
    if (tr.length < 2) return null;
    let box = boxes.get(points);
    if (box?.n !== tr.length) {
      box = { n: tr.length, north: -90, south: 90, east: -180, west: 180 };
      for (const { pos } of tr) {
        box.north = Math.max(box.north, pos.lat);
        box.south = Math.min(box.south, pos.lat);
        box.east = Math.max(box.east, pos.lon);
        box.west = Math.min(box.west, pos.lon);
      }
      boxes.set(points, box);
    }
    return box;
  }

  /** Spur, wie sie auf der Karte steht: Spurfilter und Zeitfenster der Ansicht. */
  function shownTrack(s: AprsStation): AprsStation["track"] {
    return trackWindow(visTrack(s, trackFilter).points, now, look);
  }

  function toggleTrackFilter(): void {
    const on = !trackFilter;
    void changeSettings((x) => (x.map ? { ...x, map: { ...x.map, track_filter: on } } : x));
    meldung($t(on ? "aprs_tf_on" : "aprs_tf_off"));
  }

  /** Breite der Spuren in Pixeln: gewöhnlich und bei der gewählten Station. */
  const TRACK_W = 3;
  const TRACK_W_SEL = 4;

  $effect(() => {
    mapReady;
    const m = map;
    const list = stations;
    const sel = selected;
    const names = showNames;
    const tracks = showTracks;
    const lk = look;
    const t0 = now;
    const picks = colorPick;
    const nur = only;
    const wx = wxMode;
    const tf = trackFilter;
    const tu = $units.temp;
    const bad = badTemps;
    const emgs = emgKinds;
    viewTick;
    const age = showAge;
    if (!m) return;
    // Nur Stationen zeichnen, deren Standort oder Spur im Ausschnitt (mit Rand) liegt: bei über tausend Stationen über NET
    // spart das auf langsamen Rechnern den größten Teil der Arbeit.
    const b = m.getBounds();
    const padLat = (b.getNorth() - b.getSouth()) * 0.25;
    const padLon = (b.getEast() - b.getWest()) * 0.25;
    const north = b.getNorth() + padLat;
    const south = b.getSouth() - padLat;
    const east = b.getEast() + padLon;
    const west = b.getWest() - padLon;
    const da = new Set<string>();
    for (const s of list) {
      if (!s.pos || s.pos_implausible) continue;
      // Filter der Ansicht: nur eine Station (Klick auf Spur), nur Wetterstationen (w).
      // Die Beteiligten der Funkwege bleiben dabei sichtbar.
      const emg = emgs.get(s.key);
      if (!rfNames.has(s.key) && !emg) {
        if (nur && s.key !== nur) continue;
        if (wx && !hasWeather(s.weather)) continue;
      }
      const istSel = s.key === sel;
      if (!istSel && (s.pos.lat > north || s.pos.lat < south || s.pos.lon > east || s.pos.lon < west)) {
        // Standort außerhalb: trotzdem zeichnen, wenn die Spur durch den Ausschnitt laufen kann.
        const box = tracks ? trackBox(visTrack(s, tf).points, t0, lk) : null;
        if (!box || box.south > north || box.north < south || box.west > east || box.east < west) continue;
      }
      // Ausblenden nach Alter; die gewählte Station und die Beteiligten ihrer Funkwege bleiben sichtbar.
      // Eine Station im Notfall verblasst nicht.
      const fade = emg ? 1 : istSel || rfNames.has(s.key) ? Math.max(fadeLevel(t0 - s.last_ms, lk), 0.23) : fadeLevel(t0 - s.last_ms, lk);
      if (fade === 0) continue;
      da.add(s.key);
      const obj = s.kind.type !== "Station";
      const symSig = s.symbol ? s.symbol.table + s.symbol.code : "";
      const t = weatherTempC(s.weather);
      const tmp = t === null ? "" : `${Math.round(tempValue(t, tu))}°`;
      const tmpCls = t === null ? "" : bad.get(s.key) === s.weather ? "off" : tempClass(t);
      const wind = weatherWind(s.weather);
      const windSig = wind ? `${wind.dir}/${wind.kn}` : "";
      const ageTxt = age ? ageShort(t0 - s.last_ms) : "";
      const sig = `${emg ?? ""}|${symSig}|${names}|${istSel}|${s.name}|${tmp}|${tmpCls}|${windSig}|${obj}|${ageTxt}`;
      const posSig = `${s.pos.lat}|${s.pos.lon}`;
      const icon = () =>
        L.divIcon({
          className: "aprs-mk-wrap",
          html: `<span class="aprs-mk${istSel ? " sel" : ""}${obj ? " obj" : ""}">${wind ? windBarbSvg(wind, s.pos!.lat < 0) : ""}${symbolHtml(s.symbol, 24)}${names ? `<span class="lbl" title="${esc(rfTitle)}">${esc(s.name)}${t === null ? "" : `<span class="tmp ${tmpCls}">${tmp}</span>`}${ageTxt ? `<span class="age">${ageTxt}</span>` : ""}</span>` : ""}${emg ? `<span class="emgbox ${emg}">${esc(s.name)}${t === null ? "" : `<span class="tmp">${tmp}</span>`}</span>` : ""}</span>`,
          iconSize: [24, 24],
          iconAnchor: [12, 12],
        });
      let e = markers.get(s.key);
      if (!e) {
        const key = s.key;
        const marker = L.marker([s.pos.lat, s.pos.lon], { icon: icon(), keyboard: false, opacity: fade, zIndexOffset: emg ? 1000 : 0 });
        marker.on("click", (ev?: L.LeafletMouseEvent) => {
          // Ein Objekt genau an den Standort einer Station setzen.
          if (placing) {
            placeAt(marker.getLatLng());
            return;
          }
          const tgt = ev?.originalEvent?.target;
          if (tgt instanceof Element && tgt.closest(".lbl")) toggleRf(key);
          else pickGroup(key);
        });
        marker.addTo(m);
        e = { marker, name: s.name, tmp, sig, posSig, line: null, lineSig: "", wp: null, wpSig: "", fade };
        markers.set(s.key, e);
        labelsDirty = true;
      } else {
        if (e.posSig !== posSig) {
          e.marker.setLatLng([s.pos.lat, s.pos.lon]);
          e.posSig = posSig;
          labelsDirty = true;
        }
        if (e.sig !== sig) {
          e.marker.setIcon(icon());
          e.marker.setZIndexOffset(emg ? 1000 : 0);
          e.sig = sig;
          e.name = s.name;
          e.tmp = tmp;
          labelsDirty = true;
        }
        if (e.fade !== fade) {
          e.marker.setOpacity(fade);
          e.fade = fade;
        }
      }
      // Spuren an: alle, je Station in eigener Farbe; aus: nur die der gewählten Station.
      // Kennung billig: Länge, erster und letzter Punkt (die Spur wächst nur am Ende).
      // Nur Punkte innerhalb von „Zeit voll sichtbar“ + „Zeit ausblenden“: ältere fallen hinten weg.
      const { points: alle, hidden } = visTrack(s, tf);
      const tr = trackWindow(alle, t0, lk);
      const first = tr[0];
      const last = tr[tr.length - 1];
      const showLine = (tracks || istSel) && tr.length >= 2 && first && last;
      const ptsSig = showLine ? `${tr.length}|${first.pos.lat},${first.pos.lon}|${last.pos.lat},${last.pos.lon}|${hidden}` : "";
      const color = picks[s.key] !== undefined ? TRACK_COLORS[picks[s.key]!]! : trackColor(s.key);
      const lineSig = showLine && lk.track > 0 ? `${istSel}|${fade}|${color}|${ptsSig}` : "";
      if (lineSig !== e.lineSig) {
        const pts = lineSig ? tr.map((p) => [p.pos.lat, p.pos.lon] as [number, number]) : [];
        e.line?.remove();
        const key = s.key;
        e.line = lineSig
          ? L.polyline(pts, {
              className: istSel ? "aprs-track sel" : "aprs-track",
              color,
              weight: istSel ? TRACK_W_SEL : TRACK_W,
              opacity: (istSel ? 0.95 : 0.8) * fade,
              interactive: true,
            }).addTo(m)
          : null;
        e.line?.on("click", (ev: L.LeafletMouseEvent) => {
          if (placing) return;
          L.DomEvent.stopPropagation(ev);
          trackClick(key);
        });
        if (istSel) e.line?.bringToFront();
        e.lineSig = lineSig;
      }
      // Gemeldete Standorte als helle Punkte innerhalb der Spur: schmäler als sie, damit ihre Farbe
      // auch bei dicht liegenden Punkten am Rand sichtbar bleibt (Canvas-Ebene, Helligkeit über die Ebene).
      // Bei der gewählten Station auch die Zeiten: die Klickflächen merken sie sich.
      const wpSig = showLine && lk.track_points > 0 ? `${istSel}|${fade}|${ptsSig}${istSel ? `|${first.ms}|${last.ms}` : ""}` : "";
      if (wpSig !== e.wpSig) {
        e.wp?.remove();
        e.wp = null;
        if (wpSig) {
          wpRenderer ??= L.canvas({ pane: "aprsWp" });
          const r = wpRenderer;
          const key = s.key;
          const hits = (istSel ? tr : []).map((p) => {
            const h = L.circleMarker([p.pos.lat, p.pos.lon], { pane: "aprsHit", radius: 6, stroke: false, fillOpacity: 0, interactive: true });
            h.on("click", (ev: L.LeafletMouseEvent) => {
              // Beim Wählen der eigenen Position gehört der Klick der Karte.
              if ($aprsPickPosition || placing) return;
              L.DomEvent.stopPropagation(ev);
              pickPoint(key, p.ms);
            });
            return h;
          });
          const dots = tr.map((p) =>
            L.circleMarker([p.pos.lat, p.pos.lon], {
              renderer: r,
              pane: "aprsWp",
              radius: ((istSel ? TRACK_W_SEL : TRACK_W) * 0.65) / 2,
              stroke: false,
              fillColor: "#ffffff",
              fillOpacity: fade,
              interactive: false,
            }),
          );
          e.wp = L.layerGroup([...hits, ...dots]).addTo(m);
        }
        e.wpSig = wpSig;
      }
    }
    for (const [k, e] of markers)
      if (!da.has(k)) {
        e.marker.remove();
        e.line?.remove();
        e.wp?.remove();
        markers.delete(k);
        labelsDirty = true;
      }
    // Nur neu staffeln, wenn sich etwas an Lage oder Beschriftung geändert hat (spart auf
    // langsamen Rechnern viel: jedes Staffeln misst alle Beschriftungen aus).
    if (labelsDirty) layoutLabels();
  });

  // ---- Gewählter Spurpunkt (Klick auf Wegpunkt, Tasten < >, Klick im MONITOR) ----
  /** Auswahl aus der Karte selbst: nicht neu zentrieren. */
  function pickPoint(key: string, ms: number): void {
    const p = { key, ms };
    trackPickSeen.pick = p;
    aprsTrackPick.set(p);
  }

  /** Einen Punkt der angezeigten Spur zurück (−1) oder vor (+1); ohne Auswahl der neueste. */
  function stepTrack(key: string, d: -1 | 1): boolean {
    const st = stations.find((x) => x.key === key);
    const tr = st ? shownTrack(st) : [];
    if (!tr.length) return false;
    const cur = $aprsTrackPick;
    if (cur?.key !== key) {
      pickPoint(key, tr[tr.length - 1]!.ms);
      return true;
    }
    const i = tr.findIndex((p) => p.ms === cur.ms);
    // Gewählter Punkt außerhalb der angezeigten Spur: zum nächsten gezeigten davor bzw. danach.
    const p =
      i >= 0
        ? tr[Math.max(0, Math.min(tr.length - 1, i + d))]
        : d < 0
          ? tr.findLast((x) => x.ms < cur.ms)
          : tr.find((x) => x.ms > cur.ms);
    if (p) pickPoint(key, p.ms);
    return true;
  }

  // Von außen gesetzte Auswahl übernehmen; Auswahl beenden bei anderer Station oder wenn es den
  // Punkt nicht mehr gibt. Außerhalb von Zeitfenster oder Spurfilter bleibt sie bestehen.
  $effect(() => {
    mapReady;
    const p = $aprsTrackPick;
    const sel = selected;
    const list = stations;
    if (!p || !map) return;
    untrack(() => {
      const st = list.find((x) => x.key === p.key);
      if (p !== trackPickSeen.pick) {
        trackPickSeen.pick = p;
        const pt = st?.track.find((x) => x.ms === p.ms);
        if (st && pt) {
          // Ansichtsfilter, die die Station verbergen würden, aufheben.
          if (only && only !== p.key) only = null;
          if (wxMode && !hasWeather(st.weather)) wxMode = 0;
          if (sel !== p.key) aprsSelected.set(p.key);
          aprsSideOpen.set(true);
          centerOn(pt.pos);
        }
      } else if (sel !== p.key) {
        aprsTrackPick.set(null);
        return;
      }
      if (!st?.track.some((x) => x.ms === p.ms)) aprsTrackPick.set(null);
    });
  });

  let pickMarker: L.CircleMarker | null = null;
  $effect(() => {
    mapReady;
    const p = $aprsTrackPick;
    const pos = p && p.key === selected ? stations.find((x) => x.key === p.key)?.track.find((x) => x.ms === p.ms)?.pos : undefined;
    const m = map;
    pickMarker?.remove();
    pickMarker = null;
    if (!m || !pos) return;
    pickMarker = L.circleMarker([pos.lat, pos.lon], {
      pane: "aprsPick",
      className: "aprs-wp-pick",
      radius: 8,
      weight: 3,
      fillOpacity: 0.35,
      interactive: false,
    }).addTo(m);
  });

  // ---- Funkwege: wer hat die Station gehört (Klick auf das Rufzeichen, „Show Rf“ in aprsmap) ----
  let rfKey = $state<string | null>(null);
  let rfTitle = $derived($t("aprs_rf_click"));
  let rfBox: HTMLDivElement | undefined = $state();
  let rfPaths = $state.raw<HeardPath[] | null>(null);
  let rfStation = $derived(rfKey ? (stations.find((s) => s.key === rfKey) ?? null) : null);
  let rfLast = $derived(rfStation?.last_ms ?? 0);
  let rf = $derived.by<RfView | null>(() => {
    const st = rfStation;
    if (!st || !rfPaths) return null;
    if (!rfPaths.length) return { segments: [], hearers: [], names: [] };
    const at = new Map(stations.filter((s) => s.pos && !s.pos_implausible).map((s) => [s.key, s.pos!]));
    const shown = shownTrack(st).map((p) => p.pos);
    if (st.pos && !st.pos_implausible) shown.push(st.pos);
    return rfView(rfPaths, (name) => (name === null ? own : (at.get(name) ?? null)), shown);
  });
  // Als Text, damit neue Pakete anderer Stationen nichts neu zeichnen.
  let rfNamesSig = $derived(rf && rfKey ? [rfKey, ...rf.names].join(",") : "");
  let rfNames = $derived(new Set(rfNamesSig ? rfNamesSig.split(",") : []));
  let rfSig = $derived(rf ? JSON.stringify(rf.segments) : "[]");

  /** Den Absender eines Ballons kennt man als Empfänger der Sonde; andere bewegte Objekte (`aprs_rf.rs`) sind nur gemeldet. */
  const isHeard = (s: AprsStation) => s.kind.type === "Station" || (s.symbol?.table === "/" && s.symbol.code === "O");
  let rfHead = $derived(rfStation ? fill($t(isHeard(rfStation) || !rf?.hearers.length ? "aprs_rf_title" : "aprs_rf_title_by"), { call: rfStation.name }) : "");

  /** Station, auf deren Gesamtbild gezoomt wird, sobald ihre Funkwege geladen sind. */
  let rfFit: string | null = null;

  /** Klick auf das Rufzeichen: nur diese Station mit Spur und Empfängern, Ausschnitt über alles. */
  function toggleRf(key: string): void {
    if (rfKey === key) {
      rfKey = null;
      return;
    }
    pushView();
    only = key;
    if (selected !== key) onpick([key]);
    rfPaths = null;
    rfFit = key;
    rfKey = key;
  }

  $effect(() => {
    const st = rfStation;
    const v = rf;
    if (!st || !v || rfFit !== st.key) return;
    rfFit = null;
    untrack(() => fitRf(st, v));
  });

  /** Auf Station, Spur und alle Empfänger mit bekannter Position zoomen. */
  function fitRf(st: AprsStation, v: RfView): void {
    const m = map;
    if (!m) return;
    const all = [...shownTrack(st).map((p) => p.pos), ...v.segments.flatMap((s) => [s.from, s.to])];
    if (st.pos && !st.pos_implausible) all.push(st.pos);
    const first = all[0];
    if (!first) return;
    restoring = true;
    try {
      if (all.every((p) => p.lat === first.lat && p.lon === first.lon)) {
        centerOn(first);
        return;
      }
      // Rechts Platz für die Liste der Empfänger, auf schmalen Karten höchstens ein Drittel.
      const list = rfBox ? rfBox.offsetWidth + 20 : 0;
      m.fitBounds(L.latLngBounds(all.map((p) => [p.lat, p.lon] as [number, number])), {
        animate: false,
        paddingTopLeft: [40, 60],
        paddingBottomRight: [Math.max(40, Math.min(list, m.getSize().x / 3)), 40],
      });
    } finally {
      restoring = false;
    }
  }

  // Andere Station gewählt oder Auswahl aufgehoben: Funkwege aus.
  $effect(() => {
    if (rfKey && selected !== rfKey) rfKey = null;
  });

  // Laden bei anderer Station und nach jedem neuen Paket der gezeigten.
  $effect(() => {
    const k = rfKey;
    void rfLast;
    if (!k) {
      rfPaths = null;
      return;
    }
    let alive = true;
    aprsHeardPaths(k)
      .then((v) => {
        if (alive) rfPaths = v;
      })
      .catch(() => {
        if (alive) rfPaths = [];
      });
    return () => {
      alive = false;
    };
  });

  let rfLayer: L.LayerGroup | null = null;
  let rfRenderer: L.Renderer | null = null;
  $effect(() => {
    mapReady;
    const segs = JSON.parse(rfSig) as RfView["segments"];
    const m = map;
    rfLayer?.remove();
    rfLayer = null;
    if (!m || !segs.length) return;
    const renderer = (rfRenderer ??= L.canvas({ pane: "aprsRf", padding: 0.5 }));
    const base = { renderer, pane: "aprsRf", interactive: false };
    // Weiß wie in aprsmap, mit dunklem Saum für helle Karten.
    rfLayer = L.layerGroup(
      segs.flatMap((s) => {
        const pts: [number, number][] = [
          [s.from.lat, s.from.lon],
          [s.to.lat, s.to.lon],
        ];
        const w = rfWeight(s.count);
        const dashArray = s.relay ? "6 6" : undefined;
        return [
          L.polyline(pts, { ...base, color: "#111827", weight: w + 2, opacity: 0.45, dashArray }),
          L.polyline(pts, { ...base, color: "#ffffff", weight: w, opacity: 0.95, dashArray }),
        ];
      }),
    ).addTo(m);
  });

  // ---- Ansichtsverlauf, Spur anklicken, Tasten ----
  function currentView(): MapViewState | null {
    const m = map;
    if (!m) return null;
    const c = m.getCenter();
    return { lat: c.lat, lon: c.lng, zoom: m.getZoom(), only, wx: wxMode, rf: rfKey };
  }

  function pushView(): void {
    const v = currentView();
    if (v) history.push(v);
  }

  /** Rechtsklick: vorherige Ansicht (Ausschnitt und Filter). */
  function back(): void {
    const v = history.pop();
    if (v) applyView(v);
  }

  function applyView(v: MapViewState): void {
    const m = map;
    if (!m) return;
    restoring = true;
    try {
      m.setView([v.lat, v.lon], v.zoom, { animate: false });
    } finally {
      restoring = false;
    }
    only = v.only;
    wxMode = v.wx;
    rfFit = null;
    rfKey = v.rf === selected ? v.rf : null;
  }

  /** Klick auf eine Spur: auf die ganze Spur zoomen und nur diese Station zeigen. */
  function trackClick(key: string): void {
    const m = map;
    const st = stations.find((x) => x.key === key);
    if (!m || !st) return;
    pushView();
    only = key;
    onpick([key]);
    const pts = shownTrack(st).map((p) => [p.pos.lat, p.pos.lon] as [number, number]);
    if (pts.length >= 2) {
      restoring = true;
      try {
        m.fitBounds(L.latLngBounds(pts), { animate: false, padding: [40, 40] });
      } finally {
        restoring = false;
      }
    }
  }

  function typing(e: KeyboardEvent): boolean {
    const el = e.target as HTMLElement | null;
    return !!el && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));
  }

  /** Alter kurz wie in aprsmap: Minuten, Stunden, Tage. */
  function ageShort(ms: number): string {
    const m = Math.max(0, Math.round(ms / 60_000));
    if (m < 60) return `${m}m`;
    if (m < 48 * 60) return `${Math.round(m / 60)}h`;
    return `${Math.round(m / 1440)}d`;
  }

  /** Taste ., Klick auf Spur: auf die Spur der Station zoomen (ohne Spur: zentrieren). */
  function focusStation(key: string): void {
    const st = stations.find((x) => x.key === key);
    if (!st) return;
    if (shownTrack(st).length >= 2) trackClick(key);
    else if (st.pos) {
      pushView();
      only = key;
      centerOn(st.pos);
    }
  }

  function setWx(mode: 0 | 1 | 2): void {
    pushView();
    wxMode = mode;
  }

  /**
   * Tastenkürzel wie in aprsmap (eine Auswahl, weitere folgen). Nicht in Eingabefeldern und
   * nicht mit Strg/Alt; + und − nur, wenn die Karte selbst nicht den Fokus hat (dort zoomt Leaflet).
   */
  function mapKey(e: KeyboardEvent): void {
    if (e.defaultPrevented || $view !== "aprs" || $aprsPickPosition || menuOpen || typing(e) || e.ctrlKey || e.altKey || e.metaKey) return;
    const m = map;
    if (!m) return;
    const inMap = !!el && e.target instanceof Node && el.contains(e.target);
    const sel = selected;
    const k = e.key;
    let done = true;
    if (k === "w") setWx(wxMode === 0 ? 1 : wxMode === 1 ? 2 : 0);
    else if (k === "Escape") {
      if (keysOpen) keysOpen = false;
      else if ($aprsTrackPick) aprsTrackPick.set(null);
      else if (rfKey) rfKey = null;
      else if (wxMode || only) {
        pushView();
        wxMode = 0;
        only = null;
      } else done = false;
    } else if (k === "0") {
      pushView();
      wxMode = 0;
      only = null;
    } else if (k === "l") showNames = !showNames;
    else if (k === "f") toggleTrackFilter();
    else if (k === "T") showAge = !showAge;
    else if (k === "." && sel) focusStation(sel);
    else if ((k === "<" || k === ">") && sel) done = stepTrack(sel, k === "<" ? -1 : 1);
    else if ((k === "+" || k === "=") && !inMap) m.zoomIn(1, { animate: false });
    else if (k === "-" && !inMap) m.zoomOut(1, { animate: false });
    else if (k === "c" && cursor) {
      pushView();
      m.setView([cursor.lat, cursor.lon], m.getZoom(), { animate: false });
    } else if (k === "(" || k === ")") saveLook(fromMenu({ ...menuLook, map: Math.max(0, Math.min(100, menuLook.map + (k === ")" ? 5 : -5))) }));
    else if (k === "7" || k === "8" || k === "9") {
      const d = choices[Number(k) - 7];
      if (d) chooseMap(d.id);
    } else if (k === "6" && choices.length) {
      const i = choices.findIndex((x) => x.id === activeMap?.id);
      chooseMap(choices[(i + 1) % choices.length]!.id);
    } else if (k === "~" && sel) {
      const cur = colorPick[sel] ?? TRACK_COLORS.indexOf(trackColor(sel));
      colorPick = { ...colorPick, [sel]: (cur + 1) % TRACK_COLORS.length };
    } else if (k === "F") searchEl?.focus();
    else if (k === "M" && sel && onmessage) onmessage(sel);
    else if (k === "b" || k === "Backspace") back();
    else if (k === "Tab" && !e.shiftKey && (document.activeElement === document.body || inMap)) {
      const cur = currentView();
      if (tabView) applyView(tabView);
      tabView = cur;
    } else if (k === "\\" || k === "?") keysOpen = !keysOpen;
    else done = false;
    if (done) e.preventDefault();
  }

  // ---- Temperaturkarte (zweites w) ----
  let tempCanvas: HTMLCanvasElement | null = null;
  let tempTimer: ReturnType<typeof setTimeout> | undefined;
  /** Wetterdaten zählen eine Stunde (aprsmap SHOWTEMPWIND). */
  const TEMP_KEEP_MS = 3_600_000;
  /** Geländehöhe je Station und Ort (SRTM); `null` = keine Höhendaten. */
  const heights = new Map<string, number | null>();
  let heightsPending = false;
  /** Zuletzt als unplausibel ausgeblendete Werte (Hinweis in der Legende). */
  let outlierCount = $state(0);
  /** Mit SRTM-Höhen geprüft (sonst Näherung über die Entfernung). */
  let outlierByHeight = $state(false);

  const stationHeightKey = (s: AprsStation) => (s.pos ? `${s.key}@${s.pos.lat.toFixed(3)},${s.pos.lon.toFixed(3)}` : s.key);

  /** Fehlende Höhen in einem Aufruf nachladen, danach neu zeichnen. */
  function loadHeights(missing: AprsStation[]): void {
    if (heightsPending || missing.length === 0) return;
    heightsPending = true;
    const part = missing.slice(0, 2000);
    aprsElevations(part.map((s) => [s.pos!.lat, s.pos!.lon]))
      .then((hs) => {
        part.forEach((s, i) => heights.set(stationHeightKey(s), hs[i] ?? null));
      })
      .catch(() => {
        for (const s of part) heights.set(stationHeightKey(s), null);
      })
      .finally(() => {
        heightsPending = false;
        if (wxMode === 2) drawTemp();
        else checkTemps();
      });
  }

  /** Temperaturen prüfen: Stationen mit aktuellem Wert und die Schlüssel der unplausiblen davon. */
  function checkTemps(): { cand: { s: AprsStation; t: number }[]; bad: Set<string> } {
    const t0 = Date.now();
    const cand: { s: AprsStation; t: number }[] = [];
    const missing: AprsStation[] = [];
    const marked = new Map<string, string | null>();
    for (const s of stations) {
      if (!s.pos || s.pos_implausible) continue;
      const t = weatherValues(s.weather).temp;
      if (t === undefined) continue;
      if (t0 - s.last_ms > TEMP_KEEP_MS) {
        // Veraltet: nicht mehr vergleichen, das letzte Ergebnis bleibt.
        if (tempImpossible(t) || badTemps.get(s.key) === s.weather) marked.set(s.key, s.weather);
        continue;
      }
      cand.push({ s, t });
      if (!heights.has(stationHeightKey(s))) missing.push(s);
    }
    loadHeights(missing);
    const checked: TempStation[] = cand.map(({ s, t }) => ({
      key: s.key,
      lat: s.pos!.lat,
      lon: s.pos!.lon,
      t,
      h: heights.get(stationHeightKey(s)) ?? null,
    }));
    const bad = tempOutliers(checked);
    outlierCount = bad.size;
    outlierByHeight = checked.some((c) => c.h !== null);
    for (const { s } of cand) if (bad.has(s.key)) marked.set(s.key, s.weather);
    // Nur bei Änderung setzen, sonst würden alle Beschriftungen neu geprüft.
    if (marked.size !== badTemps.size || [...marked].some(([k, w]) => badTemps.get(k) !== w)) badTemps = marked;
    return { cand, bad };
  }

  function drawTemp(): void {
    const m = map;
    if (!m || wxMode !== 2) return;
    if (!tempCanvas) {
      const pane = m.getPane("aprsTemp") ?? m.createPane("aprsTemp");
      pane.style.zIndex = "350";
      pane.style.pointerEvents = "none";
      tempCanvas = L.DomUtil.create("canvas", "aprs-temp", pane) as HTMLCanvasElement;
    }
    const size = m.getSize();
    const cv = tempCanvas;
    cv.width = size.x;
    cv.height = size.y;
    L.DomUtil.setPosition(cv, m.containerPointToLayerPoint([0, 0]));
    const { cand, bad } = checkTemps();
    const pts = [];
    for (const { s, t } of cand) {
      if (bad.has(s.key)) continue;
      const p = m.latLngToContainerPoint([s.pos!.lat, s.pos!.lon]);
      pts.push({ x: p.x, y: p.y, t });
    }
    const STEP = 4;
    const g = tempGrid(pts, size.x, size.y, tempRadius(m.getZoom()), STEP);
    const small = document.createElement("canvas");
    small.width = g.cols;
    small.height = g.rows;
    const sctx = small.getContext("2d");
    const ctx = cv.getContext("2d");
    if (!sctx || !ctx) return;
    const img = sctx.createImageData(g.cols, g.rows);
    img.data.set(g.data);
    sctx.putImageData(img, 0, 0);
    ctx.clearRect(0, 0, cv.width, cv.height);
    ctx.imageSmoothingEnabled = true;
    ctx.drawImage(small, 0, 0, g.cols * STEP, g.rows * STEP);
  }

  function clearTemp(): void {
    tempCanvas?.remove();
    tempCanvas = null;
  }

  // Neu rechnen bei Ausschnitt, Zoom und (höchstens alle 5 s) bei neuen Stationsdaten.
  $effect(() => {
    viewTick;
    zoom;
    const mode = wxMode;
    void stations;
    if (mode !== 2) {
      clearTimeout(tempTimer);
      tempTimer = undefined;
      clearTemp();
      return;
    }
    if (tempTimer) return;
    tempTimer = setTimeout(() => {
      tempTimer = undefined;
      drawTemp();
    }, 0);
  });

  // Ohne Temperaturkarte prüfen, höchstens alle 5 s: Die Pille unplausibler Werte ist in jeder Ansicht grau.
  let checkTimer: ReturnType<typeof setTimeout> | undefined;
  let checkedAt = 0;
  $effect(() => {
    void stations;
    if (wxMode === 2 || checkTimer) return;
    checkTimer = setTimeout(
      () => {
        checkTimer = undefined;
        checkedAt = Date.now();
        if (wxMode !== 2) checkTemps();
      },
      Math.max(0, checkedAt + 5000 - Date.now()),
    );
  });

  // ---- NET: Ausschnitt der Temperaturkarte zusätzlich empfangen ----
  /** Größter Ausschnitt, den NET nachlädt (Grad Breite/Länge, wie `is::AREA_MAX_DEG`). */
  const NET_VIEW_MAX: [number, number] = [10, 15];
  let netViewTimer: ReturnType<typeof setTimeout> | undefined;
  let netViewSent = false;
  /** Ausschnitt zu groß zum Nachladen (Hinweis in der Legende). */
  let netViewWide = $state(false);
  let netOn = $derived(!!$settings?.aprs?.enabled && !!$settings?.aprs?.net_enabled);

  $effect(() => {
    viewTick;
    zoom;
    const on = wxMode === 2 && netOn;
    clearTimeout(netViewTimer);
    if (!on) {
      netViewWide = false;
      if (netViewSent) {
        netViewSent = false;
        void aprsNetView(null).catch(() => {});
      }
      return;
    }
    // Erst nach dem Verschieben bzw. Zoomen (kurz warten, nicht bei jedem Schritt).
    netViewTimer = setTimeout(() => {
      const m = map;
      if (!m) return;
      const b = m.getBounds();
      const s = b.getSouth();
      const n = b.getNorth();
      const w = b.getWest();
      const e = b.getEast();
      netViewWide = n - s > NET_VIEW_MAX[0] || e - w > NET_VIEW_MAX[1];
      netViewSent = !netViewWide;
      void aprsNetView(netViewWide ? null : [s, w, n, e]).catch(() => {});
    }, 1500);
  });

  // ---- Wetterverlauf der gewählten Station ----
  let selStation = $derived(selected ? (stations.find((s) => s.key === selected) ?? null) : null);
  /** Mit × geschlossen: bleibt zu, bis eine andere Station gewählt wird. */
  let wxClosedFor = $state<string | null>(null);
  /** Stelle auf der Karte zum Zeitpunkt unter der Maus im Verlaufsdiagramm. */
  let graphPos = $state.raw<{ lat: number; lon: number } | null>(null);
  $effect(() => {
    mapReady;
    const p = graphPos;
    if (!map || !p) return;
    const mark = L.circleMarker([p.lat, p.lon], {
      pane: "aprsPick",
      className: "aprs-graph-point",
      radius: 8,
      weight: 3,
      color: "#ffffff",
      fillColor: "#e0483a",
      fillOpacity: 1,
      interactive: false,
    }).addTo(map);
    return () => {
      mark.remove();
    };
  });
  let wxShow = $derived(!!selStation && hasWeather(selStation.weather) && wxClosedFor !== selStation.key);

  /** Farbverlauf der Legende (−30 … +50 °C). */
  const legend = `linear-gradient(to right, ${Array.from({ length: 9 }, (_, i) => {
    const c = tempColorSmooth(TEMP_MIN + (i * (TEMP_MAX - TEMP_MIN)) / 8);
    return `rgb(${c[0]},${c[1]},${c[2]})`;
  }).join(",")})`;

  /** Liste der Kürzel (Taste \\ oder ?). */
  const KEYS: [string, string][] = [
    ["w", "aprs_key_w"],
    ["ESC", "aprs_key_esc"],
    ["0", "aprs_key_0"],
    [".", "aprs_key_dot"],
    ["< >", "aprs_key_step"],
    ["b", "aprs_key_b"],
    ["Tab", "aprs_key_tab"],
    ["c", "aprs_key_c"],
    ["+ −", "aprs_key_zoom"],
    ["( )", "aprs_key_bright"],
    ["7 8 9 / 6", "aprs_key_maps"],
    ["f", "aprs_key_tf"],
    ["l", "aprs_key_l"],
    ["T", "aprs_key_t"],
    ["~", "aprs_key_tilde"],
    ["F", "aprs_key_f"],
    ["M", "aprs_key_m"],
    ["\\ ?", "aprs_key_help"],
  ];

  /** Helligkeit der gewählten Karte und daraus der Faktor auf dem Bildschirm. */
  let curBright = $derived(mapBright(look, activeMap?.id ?? ""));
  let lumMap = $derived(mapLumFactor(curBright, look.gamma));
  /** Für das Menü: „Karte“ ist der Wert der gewählten Karte. */
  let menuLook = $derived<MapLook>({ ...look, map: curBright });
  /** Aus dem Menü zurück: „Karte“ gilt nur für die gewählte Karte; Zurücksetzen übernimmt alle Vorgaben. */
  function fromMenu(l: MapLook): MapLook {
    if (l.map_bright !== menuLook.map_bright) return { ...l };
    const id = activeMap?.id;
    if (!id) return { ...l, map: look.map };
    return { ...l, map: look.map, map_bright: { ...(look.map_bright ?? LOOK_DEFAULT.map_bright), [id]: l.map } };
  }

  /** Kartenkacheln: Gamma, Helligkeit, bei der Temperaturkarte grau (wie aprsmap). */
  let tileFilter = $derived(
    [
      // Helligkeit und Gamma in einem SVG-Filter (sRGB): gemischt mit CSS-brightness() rechnet
      // Chromium die ganze Kette in linearem Licht, dann wäre Gamma 2,2 dunkler als 2,1/2,3.
      lumMap < 0.999 || Math.abs(look.gamma - 2.2) > 0.01 ? "url(#aprs-tiles)" : "",
      wxMode === 2 ? "grayscale(1)" : "",
    ]
      .filter(Boolean)
      .join(" ") || "none",
  );

  function saveLook(l: MapLook): void {
    lookDraft = l;
    void changeSettings((x) => (x.map ? { ...x, map: { ...x.map, look: l } } : x)).finally(() => (lookDraft = null));
  }

  // ---- „Auf Karte wählen“ aus OPTIONEN → APRS ----
  const round5 = (v: number) => Math.round(v * 1e5) / 1e5;

  function backToOptions(): void {
    aprsPickPosition.set(false);
    view.set("settings");
    settingsPanel.set("aprs");
  }

  // ---- Eigene Objekte: Rahmen auf der Karte, Entwurf gestrichelt ----
  const placeAt = (p: L.LatLng): void => placeDraft({ lat: round5(p.lat), lon: round5(((((p.lng + 180) % 360) + 360) % 360) - 180) });
  $effect(() => {
    mapReady;
    const m = map;
    const d = placing ? $objectDraft : null;
    const list = $ownObjects;
    if (!m) return;
    const layers: L.Layer[] = [];
    for (const o of list) {
      const p = o.spec.content.pos;
      if (!p || o.last_ms === null) continue;
      layers.push(L.circleMarker([p.lat, p.lon], { className: "aprs-own-ring", radius: 17, weight: 2, fill: false, interactive: false }));
    }
    if (d?.content.pos) {
      layers.push(L.marker([d.content.pos.lat, d.content.pos.lon], {
        icon: L.divIcon({ className: "aprs-draft", html: d.content.symbol ? symbolHtml(symbolOf(d.content.symbol), 24) : "", iconSize: [34, 34], iconAnchor: [17, 17] }),
        interactive: false,
        keyboard: false,
        zIndexOffset: 2000,
      }));
    }
    for (const l of layers) l.addTo(m);
    return () => layers.forEach((l) => l.remove());
  });

  /** Speichern läuft; Fehler des Speicherns (bleibt auf der Karte). */
  let pickSaving = false;
  let pickError = $state("");

  async function pickAt(lat: number, lon: number): Promise<void> {
    if (!$aprsPickPosition || pickSaving) return;
    pickSaving = true;
    pickError = "";
    let failed = "";
    const ok = await changeSettings((s) => ({ ...s, aprs: { ...(s.aprs ?? aprsDefaults()), lat: round5(lat), lon: round5(lon) } }), {
      onError: (e) => (failed = e),
    });
    pickSaving = false;
    if (ok) backToOptions();
    else pickError = failed || $t("aprs_pick_failed");
  }

  // Wählmodus endet, sobald APRS verlassen wird (sonst überschreibt ein späterer Klick die Position).
  $effect(() => {
    if ($view !== "aprs" && untrack(() => $aprsPickPosition)) aprsPickPosition.set(false);
  });
  $effect(() => {
    if (!$aprsPickPosition) pickError = "";
  });

  function pickKey(e: KeyboardEvent): void {
    if (e.key === "Escape" && $aprsPickPosition) {
      e.preventDefault();
      backToOptions();
    }
  }

  // ---- Notfallwarnung: Rahmen um die Station, Karte springt hin, Verbindung zur Meldung ----
  const EMG_ZOOM = 14;
  /** Halbe Höhe des Rahmens und Länge der Verbindung zur Meldung (Pixel). */
  const EMG_RING = 25;
  const EMG_STEM = 24;
  let barH = $state(0);
  let emgH = $state(0);
  let emgTop = $derived(barH + 20);
  let emgItem = $derived($emergencies[$emergencyIndex] ?? null);
  let emgPos = $derived(
    emgItem ? (stations.find((s) => s.key === emgItem.alert.key && !s.pos_implausible)?.pos ?? emgItem.alert.pos) : null,
  );
  /** Rechnet die Verbindung beim Ziehen der Karte mit. */
  let moveTick = $state(0);

  $effect(() => {
    mapReady;
    const key = $emergencyJump;
    if (!key || !map) return;
    untrack(() => void jumpTo(key));
  });

  async function jumpTo(key: string): Promise<void> {
    emergencyJump.set(null);
    aprsPickPosition.set(false);
    pushView();
    // Filter der Ansicht könnten die Station verbergen.
    only = null;
    wxMode = 0;
    rfKey = null;
    keysOpen = false;
    aprsSelected.set(key);
    // Erst die Höhe der Meldung abwarten, damit die Station darunter liegt.
    await tick();
    const m = map;
    const p = emgPos;
    if (!m || !p || emgItem?.alert.key !== key) return;
    restoring = true;
    try {
      m.setView([p.lat, p.lon], Math.min(EMG_ZOOM, activeMap?.max_zoom ?? EMG_ZOOM), { animate: false });
      const h = m.getSize().y;
      const y = Math.min(emgTop + emgH + EMG_STEM + EMG_RING, h - EMG_RING);
      if (y > h / 2) m.panBy([0, h / 2 - y], { animate: false });
    } finally {
      restoring = false;
    }
  }

  /** Verbindung von der Meldung zum Rahmen, solange die Station darunter liegt. */
  let stem = $derived.by(() => {
    viewTick;
    moveTick;
    mapReady;
    const m = map;
    if (!m || !emgPos || !emgItem?.open) return null;
    const p = m.latLngToContainerPoint([emgPos.lat, emgPos.lon]);
    const from = emgTop + emgH;
    const len = p.y - EMG_RING - from;
    const half = Math.min(560, m.getSize().x - 20) / 2 - 16;
    if (len <= 0 || Math.abs(p.x - m.getSize().x / 2) > half) return null;
    return { x: p.x, y: from, len };
  });

  /** Karte auf eine Position (Liste: Doppelklick, Detail: „Auf Karte“). */
  export function centerOn(p: Position): void {
    map?.setView([p.lat, p.lon], Math.max(map.getZoom(), 12), { animate: false });
  }

  function meldung(text: string): void {
    reloadMsg = text;
    clearTimeout(reloadTimer);
    reloadTimer = setTimeout(() => (reloadMsg = ""), 6000);
  }

  /** „Neu laden“: sichtbare Kacheln der aktuellen Zoomstufe neu von den Quellen. */
  async function reload(): Promise<void> {
    const m = map;
    const def = activeMap;
    if (!m || !def || reloading) return;
    const z = Math.round(m.getZoom());
    const b = m.getBounds();
    const r = tileRange({ north: b.getNorth(), south: b.getSouth(), west: b.getWest(), east: b.getEast() }, z);
    if (r.count > RELOAD_MAX_TILES) {
      meldung($t("aprs_reload_too_big"));
      return;
    }
    reloading = true;
    try {
      const [ok, failed] = await tileReload(def.id, z, r.x0, r.x1, r.y0, r.y1);
      layer?.redraw();
      meldung(fill($t("aprs_reload_done"), { ok: String(ok), failed: String(failed) }));
    } catch (e) {
      meldung(errText(e));
    } finally {
      reloading = false;
    }
  }

  function chooseMap(id: string): void {
    void changeSettings((s) => (s.map ? { ...s, map: { ...s.map, active: id } } : s));
  }

  let zoomText = $derived(fill($t("aprs_zoom"), { z: String(Math.round(zoom)) }));


  /** Von der gewählten Station zum Mauszeiger: Entfernung und Richtung. */
  let cursorDist = $derived.by(() => {
    const p = selStation?.pos;
    if (!cursor || !p) return "";
    const km = distanceKm(p, cursor);
    return `${selStation!.name} → ${fmtDist(km, $lang, $units.dist, { genau: true, fein: true })} · ${Math.round(bearingDeg(p, cursor)) % 360}°`;
  });
  let cursorText = $derived(
    cursor
      ? fmtCoord(cursor, $units.coord) +
          // Der Locator steht immer dabei (außer er ist schon das gewählte Format).
          ($units.coord === "loc" ? "" : ` · ${toLocator(cursor)}`) +
          (cursorHeight !== null ? ` · ${fmtHeight(cursorHeight, $units.dist)}` : "")
      : "",
  );
</script>

<svelte:window
  onkeydown={(e) => {
    pickKey(e);
    mapKey(e);
  }}
/>

<!-- Gamma der Kartenkacheln (2,2 = unverändert). -->
<svg class="gamma-def" aria-hidden="true" width="0" height="0">
  <!-- Wie aprsmap: (Helligkeit · Wert^2,2)^(1/Gamma) = Helligkeit^(1/Gamma) · Wert^(2,2/Gamma). -->
  <filter id="aprs-tiles" color-interpolation-filters="sRGB">
    <feComponentTransfer>
      <feFuncR type="gamma" amplitude={lumMap} exponent={2.2 / look.gamma} offset="0" />
      <feFuncG type="gamma" amplitude={lumMap} exponent={2.2 / look.gamma} offset="0" />
      <feFuncB type="gamma" amplitude={lumMap} exponent={2.2 / look.gamma} offset="0" />
    </feComponentTransfer>
  </filter>
</svg>

<div
  class="mapwrap"
  class:picking={$aprsPickPosition || placing}
  class:tempmap={wxMode === 2}
  class:sat={activeMap?.id === "sat"}
  style:--tile-filter={tileFilter}
  style:--lum-text={look.text / 100}
  style:--lum-sym={look.symbol / 100}
  style:--lum-obj={look.object / 100}
  style:--lum-track={look.track / 100}
  style:--lum-wp={look.track_points / 100}
  style:--lum-map={lumMap}
>
  <div class="map" bind:this={el}></div>
  {#if (wxMode || only) && !$aprsPickPosition && !placing}<div class="pickhint filt" role="status" data-testid="aprs-filter-hint">
      {wxMode === 2
        ? $t("aprs_filter_temp")
        : wxMode === 1
          ? $t("aprs_filter_wx")
          : fill($t("aprs_filter_only"), { call: stations.find((x) => x.key === only)?.name ?? only ?? "" })}
    </div>{/if}
  {#if wxMode === 2}<div class="templegend" data-testid="aprs-temp-legend">
      <div class="row"><span>{Math.round(tempValue(TEMP_MIN, $units.temp))}°</span><span class="bar" style:background={legend}></span><span>+{Math.round(tempValue(TEMP_MAX, $units.temp))}°</span></div>
      {#if outlierCount > 0}<div class="note" data-testid="aprs-temp-outliers">
          {fill($t(outlierByHeight ? "aprs_temp_outliers_h" : "aprs_temp_outliers_d"), { n: String(outlierCount) })}
        </div>{/if}
      {#if netOn}<div class="note" data-testid="aprs-temp-net">{$t(netViewWide ? "aprs_temp_net_wide" : "aprs_temp_net")}</div>{/if}
    </div>{/if}
  {#if rfStation && rf}<div class="rf" bind:this={rfBox} class:up={wxMode === 2} role="region" aria-label={rfHead} data-testid="aprs-rf">
      <div class="h">
        <b>{rfHead}</b>
        <button type="button" aria-label={$t("aprs_rf_close")} title={$t("aprs_rf_close")} onclick={() => (rfKey = null)}>×</button>
      </div>
      {#each rf.hearers as h (h.name)}
        <div class="r">
          <span class="c">{h.name ?? $t("aprs_rf_own")}</span><span>{h.count}×</span><span>{h.km === null ? $t("aprs_rf_nopos") : fmtDist(h.km, $lang, $units.dist)}</span>
        </div>
      {:else}<div class="n">{$t(isHeard(rfStation) ? "aprs_rf_none" : "aprs_rf_object")}</div>{/each}
    </div>{/if}
  {#if wxShow && selStation}<WxGraphs station={selStation} onclose={() => (wxClosedFor = selStation?.key ?? null)} />
  {:else if selStation && !hasWeather(selStation.weather) && wxClosedFor !== selStation.key}<TrackGraphs
      station={selStation}
      onclose={() => (wxClosedFor = selStation?.key ?? null)}
      onpoint={(p) => (graphPos = p)}
    />{/if}
  {#if keysOpen}<div class="keys" role="dialog" aria-label={$t("aprs_keys_title")} data-testid="aprs-keys">
      <b>{$t("aprs_keys_title")}</b>
      <dl>
        {#each KEYS as [key, text] (key)}<dt>{key}</dt><dd>{$t(text)}</dd>{/each}
      </dl>
      <p>{$t("aprs_keys_more")}</p>
    </div>{/if}
  {#if $aprsPickPosition}<div class="pickhint" class:err={pickError !== ""} role="status" data-testid="aprs-pick-hint">{pickError || $t("aprs_pick_hint")}</div>{:else if placing}<div class="pickhint" role="status" data-testid="aprs-place-hint">{$t("aprs_obj_place")}</div>{/if}
  {#if stem}<div class="emgstem" class:test={emgItem?.alert.kind === "Test"} style:left="{stem.x - 2}px" style:top="{stem.y}px" style:height="{stem.len}px"></div>{/if}
  {#if $emergencies.length}<AprsEmergency {own} top={emgTop} onheight={(h) => (emgH = h)} {onmessage} />{/if}
  <div class="mapbar" use:watchHeight={(h) => (barH = h)}>
    <MapViewMenu
      maps={choices}
      active={activeMap?.id ?? ""}
      look={menuLook}
      bind:open={menuOpen}
      onchoose={chooseMap}
      onpreview={(l) => (lookDraft = fromMenu(l))}
      onsave={(l) => saveLook(fromMenu(l))}
    />
    <button
      class="btn"
      type="button"
      data-testid="aprs-reload"
      title={$t("aprs_reload_tip")}
      disabled={reloading || !activeMap}
      onclick={() => void reload()}><Icon name="sync" small />{$t("aprs_reload")}</button
    >
    <label class="chk"><input type="checkbox" bind:checked={showTracks} /> {$t("aprs_tracks")}</label>
    <label class="chk"><input type="checkbox" bind:checked={showNames} /> {$t("aprs_names")}</label>
    <button class="btn" type="button" title={$t("aprs_me_tip")} disabled={!own} onclick={() => own && centerOn(own)}>
      <Icon name="locate" small />{$t("aprs_me")}
    </button>
    <input type="search" placeholder={$t("aprs_search")} aria-label={$t("aprs_search")} bind:value={query} bind:this={searchEl} />
  </div>
  <div class="sidebtns">
    <button
      type="button"
      class="icon-btn"
      data-testid="aprs-mute"
      title={$t($aprsMuted ? "aprs_unmute" : "aprs_mute")}
      aria-label={$t("aprs_mute")}
      aria-pressed={$aprsMuted}
      onclick={() => aprsMuted.update((v) => !v)}><Icon name={$aprsMuted ? "bell-off" : "bell"} /></button
    >
    {#if ontoggleside}
      <button
        type="button"
        class="icon-btn"
        data-testid="aprs-side-toggle"
        title={$t(sideOpen ? "aprs_side_close" : "aprs_side_open")}
        aria-label={$t(sideOpen ? "aprs_side_close" : "aprs_side_open")}
        aria-expanded={sideOpen}
        onclick={ontoggleside}
        ><Icon name={sideOpen ? "right" : "left"} />{#if !sideOpen && unread}<span class="badge" data-testid="aprs-side-badge"
            >{unread > 999 ? "999+" : unread}</span
          >{/if}</button
      >
    {/if}
  </div>
  {#if zoomBox}<div class="zoombox" data-testid="aprs-zoombox" style:left="{zoomBox.x}px" style:top="{zoomBox.y}px" style:width="{zoomBox.w}px" style:height="{zoomBox.h}px"></div>{/if}
  <div class="tilestat" data-testid="aprs-tilestat" class:off={offline}>
    <span data-testid="aprs-zoom">{zoomText}</span> ·
    <button
      type="button"
      class="tf"
      class:on={trackFilter}
      data-testid="aprs-track-filter"
      aria-pressed={trackFilter}
      aria-label={$t("aprs_key_tf")}
      title={$t("aprs_tf_tip")}
      onclick={toggleTrackFilter}>F</button
    >{#if offline} · <span class="tiles">{$t("aprs_offline")}</span>{/if}{#if cursorText}
      · <span class="cur" data-testid="aprs-cursor">{cursorText}</span>{/if}{#if cursorDist}
      · <span class="cur" data-testid="aprs-cursor-dist" title={$t("aprs_cursor_dist")}>{cursorDist}</span>{/if}{#if reloadMsg}<span class="msg" role="status"> · {reloadMsg}</span>{/if}
  </div>
</div>

<style>
  .mapwrap {
    position: relative;
    min-height: 0;
    min-width: 0;
    overflow: hidden;
    background: var(--surface-3);
  }
  .map {
    position: absolute;
    inset: 0;
    background: var(--surface-3);
  }
  .sidebtns {
    position: absolute;
    top: 10px;
    right: 10px;
    z-index: 1000;
    display: flex;
    gap: 6px;
  }
  .sidebtns .icon-btn {
    position: relative;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  .sidebtns .icon-btn[aria-pressed="true"] {
    background: var(--accent-soft);
  }
  .sidebtns .badge {
    position: absolute;
    top: -7px;
    right: -7px;
  }
  .mapbar {
    position: absolute;
    top: 10px;
    left: 10px;
    max-width: calc(100% - 104px);
    display: flex;
    gap: 6px;
    align-items: center;
    z-index: 1000;
    pointer-events: none;
    /* sichtbar lassen: das Menü ANSICHT klappt nach unten auf */
    flex-wrap: wrap;
    overflow: visible;
  }
  /* :global – auch Kinder aus anderen Komponenten (Menü ANSICHT) bleiben anklickbar. */
  .mapbar > :global(*) {
    pointer-events: auto;
  }
  .mapbar > * {
    flex: none;
  }
  .mapbar input[type="search"] {
    width: 150px;
    min-width: 80px;
    flex: 0 1 150px;
  }
  .mapbar input[type="search"] {
    padding: 5px 8px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--surface);
    color: var(--fg);
    font-size: 12.5px;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--fg);
    border-radius: 8px;
    padding: 5px 10px;
    font-size: 12.5px;
    cursor: pointer;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .chk {
    display: flex;
    align-items: center;
    gap: 5px;
    background: var(--surface);
    color: var(--fg);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 4px 9px;
    font-size: 12.5px;
  }
  .tilestat {
    position: absolute;
    left: 10px;
    bottom: 8px;
    font-size: 11px;
    color: #4b5563;
    background: rgba(255, 255, 255, 0.85);
    padding: 2px 7px;
    border-radius: 6px;
    z-index: 1000;
    max-width: calc(100% - 220px);
    font-variant-numeric: tabular-nums;
  }
  .tilestat .cur {
    font-family: var(--font-mono);
  }
  .tilestat .tf {
    padding: 0 5px;
    border: 1px solid #9ca3af;
    border-radius: 3px;
    background: transparent;
    color: #6b7280;
    font: 600 10px var(--font-mono);
    cursor: pointer;
  }
  .tilestat .tf.on {
    background: #1f2937;
    border-color: #1f2937;
    color: #fff;
  }
  .zoombox {
    position: absolute;
    z-index: 900;
    border: 2px solid var(--accent);
    background: color-mix(in srgb, var(--accent) 15%, transparent);
    pointer-events: none;
  }
  /* Fadenkreuz in der Karte, die Hand nur beim Ziehen mit der linken Maustaste. */
  .mapwrap :global(.leaflet-container),
  .mapwrap :global(.leaflet-grab) {
    cursor: crosshair;
  }
  :global(body.leaflet-dragging) .mapwrap :global(.leaflet-grab) {
    cursor: grabbing;
  }
  .pickhint {
    position: absolute;
    left: 50%;
    top: 52px;
    transform: translateX(-50%);
    z-index: 1000;
    padding: 6px 12px;
    border-radius: 8px;
    background: var(--accent);
    color: #fff;
    font-size: 12.5px;
    pointer-events: none;
  }
  .pickhint.filt {
    background: var(--surface);
    color: var(--fg);
    border: 1px solid var(--line);
  }
  .gamma-def {
    position: absolute;
    width: 0;
    height: 0;
  }
  /* Helligkeit (ANSICHT → HELLIGKEIT): Karte, Symbole, Beschriftung, Objekte, Spuren, Wegpunkte. */
  .mapwrap :global(.leaflet-tile-pane) {
    filter: var(--tile-filter, none);
  }
  .templegend {
    position: absolute;
    right: 10px;
    bottom: 30px;
    z-index: 1000;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 2px;
    max-width: 300px;
    padding: 3px 8px;
    border-radius: 6px;
    background: var(--surface);
    border: 1px solid var(--line);
    font-size: 11px;
  }
  .rf {
    position: absolute;
    right: 10px;
    bottom: 30px;
    z-index: 1000;
    min-width: 210px;
    max-width: 300px;
    max-height: 40%;
    overflow: auto;
    padding: 7px 10px;
    border-radius: 8px;
    background: var(--surface);
    border: 1px solid var(--line);
    font-size: 12px;
  }
  /* Über der Legende der Temperaturkarte. */
  .rf.up {
    bottom: 110px;
  }
  .rf .h {
    display: flex;
    gap: 8px;
    justify-content: space-between;
    margin-bottom: 3px;
  }
  .rf button {
    border: none;
    background: none;
    color: var(--muted);
    font-size: 16px;
    line-height: 1;
    cursor: pointer;
  }
  .rf .r {
    display: grid;
    grid-template-columns: 1fr auto 84px;
    gap: 8px;
  }
  .rf .r span:last-child {
    text-align: right;
    color: var(--muted);
  }
  .rf .c {
    font-family: var(--font-mono);
  }
  .rf .n {
    color: var(--muted);
  }
  .templegend .row {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .templegend .note {
    color: var(--muted);
    text-align: right;
  }
  .templegend .bar {
    width: 160px;
    height: 10px;
    border-radius: 3px;
  }
  .keys {
    position: absolute;
    right: 10px;
    top: 52px;
    z-index: 1100;
    max-width: 380px;
    max-height: calc(100% - 70px);
    overflow: auto;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--surface);
    border: 1px solid var(--line);
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.18);
    font-size: 12px;
  }
  .keys dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 3px 10px;
    margin: 8px 0;
  }
  .keys dt {
    font-family: var(--font-mono);
    font-weight: 600;
  }
  .keys dd {
    margin: 0;
  }
  .keys p {
    margin: 0;
    color: var(--muted);
  }
  :global(.aprs-mk .lbl .age) {
    margin-left: 4px;
    font-weight: 400;
    opacity: 0.8;
  }
  .mapwrap :global(.aprs-mk .aprs-sym) {
    opacity: var(--lum-sym);
  }
  .mapwrap :global(.aprs-mk .lbl) {
    opacity: var(--lum-text);
  }
  .mapwrap :global(.aprs-mk.obj .aprs-sym),
  .mapwrap :global(.aprs-mk.obj .lbl) {
    opacity: var(--lum-obj);
  }
  .mapwrap :global(path.aprs-track) {
    opacity: var(--lum-track);
    cursor: pointer;
  }
  /* Gewählter Spurpunkt: Ring in der Akzentfarbe. */
  .mapwrap :global(path.aprs-wp-pick) {
    stroke: var(--accent);
    fill: var(--accent);
  }
  .mapwrap :global(.leaflet-aprsWp-pane) {
    opacity: var(--lum-wp);
  }
  .pickhint.err {
    background: var(--err);
  }
  .mapwrap :global(.aprs-own-ring) {
    stroke: var(--accent);
  }
  .mapwrap :global(.aprs-draft) {
    display: grid;
    place-items: center;
    box-sizing: border-box;
    border: 2px dashed var(--accent);
    border-radius: 8px;
  }
  .picking .map {
    cursor: crosshair;
  }
  .picking :global(.leaflet-container) {
    cursor: crosshair;
  }
  .tilestat.off {
    color: var(--err);
  }
  .mapwrap :global(.leaflet-top.leaflet-left) {
    top: 46px;
  }
  .mapwrap :global(.leaflet-container) {
    background: var(--surface-3);
    font-family: var(--font-ui);
  }
  :global(.aprs-mk-wrap) {
    background: transparent;
    border: 0;
  }
  :global(.aprs-mk) {
    position: relative;
    display: block;
    width: 24px;
    height: 24px;
  }
  /* Windfahne hinter dem Symbol, Mitte auf der Mitte des Symbols (24 px). */
  :global(.aprs-mk svg.wind) {
    position: absolute;
    left: calc(12px - 46px);
    top: calc(12px - 46px);
    pointer-events: none;
    overflow: visible;
    color: #1f2937;
  }
  /* Ohne Schein: auf dem dunklen Luftbild hell (nicht auf der grauen Temperaturkarte). */
  .mapwrap.sat:not(.tempmap) :global(.aprs-mk svg.wind) {
    color: #fff;
  }
  /* Symbole ohne Schein; die gewählte Station mit klarem Rahmen. */
  :global(.aprs-mk.sel .aprs-sym) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    border-radius: 3px;
  }
  /* Notfall: Rahmen um Symbol und Rufzeichen; steht still, verdeckt nichts. */
  :global(.aprs-mk .emgbox) {
    position: absolute;
    left: -10px;
    top: -9px;
    height: 34px;
    padding: 0 8px 0 38px;
    border: 4px solid #c23b33;
    border-radius: 12px;
    box-shadow:
      0 0 0 2px #fff,
      inset 0 0 0 2px #fff;
    font: 600 11px var(--font-mono);
    white-space: nowrap;
    color: transparent;
    pointer-events: none;
  }
  :global(.aprs-mk.sel:has(.emgbox) .aprs-sym) {
    outline: none;
  }
  :global(.aprs-mk .emgbox.test) {
    border-color: #a86500;
  }
  .emgstem {
    position: absolute;
    width: 4px;
    background: #c23b33;
    outline: 1px solid #fff;
    pointer-events: none;
    z-index: 1100;
  }
  .emgstem.test {
    background: #a86500;
  }
  :global(.aprs-mk .lbl) {
    position: absolute;
    left: 28px;
    top: 3px;
    white-space: nowrap;
    font: 600 11px var(--font-mono);
    /* Farbe aus OPTIONEN → DARSTELLUNG; der Schein hell oder dunkel passend dazu. */
    color: var(--m-label, #1f2937);
    text-shadow:
      0 0 2px var(--m-label-halo, #fff),
      0 0 2px var(--m-label-halo, #fff),
      0 0 3px var(--m-label-halo, #fff);
  }
  /* Temperatur neben dem Rufzeichen: unter 0 °C blau, ab 30 °C orange, dazwischen gelb. */
  :global(.aprs-mk .lbl .tmp) {
    margin-left: 4px;
    padding: 0 3px;
    border-radius: 3px;
    text-shadow: none;
    color: #1f2937;
  }
  :global(.aprs-mk .lbl .tmp.cold) {
    background: #2563eb;
    color: #fff;
  }
  :global(.aprs-mk .lbl .tmp.mild) {
    background: #facc15;
  }
  :global(.aprs-mk .lbl .tmp.hot) {
    background: #f97316;
  }
  /* Unplausibler Wert */
  :global(.aprs-mk .lbl .tmp.off) {
    background: #9ca3af;
  }
  /* Farbe, Breite und Deckkraft der Spuren setzt Leaflet je Station (trackColor). */
  :global(path.aprs-track) {
    fill: none;
  }
</style>
