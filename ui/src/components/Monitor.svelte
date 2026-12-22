<script lang="ts">
  import { errText } from "../lib/engineText";
  import { tick } from "svelte";
  import { get } from "svelte/store";
  import BeaconBar from "./BeaconBar.svelte";
  import Icon from "./Icon.svelte";
  import MonitorRow from "./MonitorRow.svelte";
  import MonitorMenu from "./MonitorMenu.svelte";
  import { openTrace } from "../lib/trace";
  import { beacon, BEACON_DEFAULT } from "../lib/beacon";
  import { t } from "../lib/i18n";
  import { startCapture, stopCapture, type MonitorEntry, type MonitorFormat, type MonitorSettings, type MonitorSwitch } from "../lib/api";
  import { withContentSwitch, MONITOR_BUFFER, visible } from "../lib/monitorFilter";
  import { copyText, type FormatOpts } from "../lib/monitorFormat";
  import {
    capturing,
    changeSettings,
    lastError,
    monitorEntries,
    monitorFilter,
    monitorFrozen,
    settings,
    showNotice,
    view,
  } from "../lib/stores";

  let { mode }: { mode: "dock" | "full" } = $props();

  let liste: HTMLDivElement | undefined = $state();

  /** Höhe des angedockten Monitors: Vorgabe, Grenzen, Schritt der Pfeiltasten (px). */
  const DOCK_DEFAULT = 236;
  const DOCK_MIN = 110;
  const DOCK_STEP = 24;
  /** Höchstens so hoch, dass über dem Monitor noch etwa 220 px Terminal bleiben. */
  function dockClamp(h: number): number {
    const max = Math.max(DOCK_MIN, (typeof window === "undefined" ? 900 : window.innerHeight) - 220);
    return Math.round(Math.max(DOCK_MIN, Math.min(h, max)));
  }
  const FALLBACK: MonitorSettings = {
    time: true,
    hex: false,
    info: true,
    ui: true,
    status: true,
    debug: false,
    details: true,
    dock_open: true,
    port: true,
    dock_height: DOCK_DEFAULT,
    format: "hamterm",
  };
  let mon = $derived($settings?.monitor ?? FALLBACK);

  // ---- Höhe des angedockten Monitors: am Griff oben ziehen (oder Pfeil auf/ab). ----
  /** Während des Ziehens die neue Höhe, sonst `null` (gespeicherter Wert). */
  let ziehHoehe = $state<number | null>(null);
  let hoehe = $derived(dockClamp(ziehHoehe ?? mon.dock_height ?? DOCK_DEFAULT));
  let ziehStart: { y: number; h: number } | null = null;

  function ziehBeginn(e: PointerEvent): void {
    if (e.button !== 0) return;
    e.preventDefault();
    ziehStart = { y: e.clientY, h: hoehe };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  }

  function ziehBewegung(e: PointerEvent): void {
    if (!ziehStart) return;
    // Nach oben ziehen macht den Monitor höher.
    ziehHoehe = dockClamp(ziehStart.h + (ziehStart.y - e.clientY));
  }

  function ziehFertig(e: PointerEvent): void {
    if (!ziehStart) return;
    ziehStart = null;
    (e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId);
    hoeheSpeichern(hoehe);
  }

  function griffTaste(e: KeyboardEvent): void {
    const d = e.key === "ArrowUp" ? DOCK_STEP : e.key === "ArrowDown" ? -DOCK_STEP : 0;
    if (!d) return;
    e.preventDefault();
    hoeheSpeichern(dockClamp(hoehe + d));
  }

  function hoeheSpeichern(h: number): void {
    ziehHoehe = h;
    void changeSettings((s) => ({ ...s, monitor: { ...s.monitor, dock_height: h } })).finally(() => (ziehHoehe = null));
  }
  // Portname je Kennung; Debug-Einträge ohne Port (oder gelöschter Port): leer.
  let portNamen = $derived(new Map(($settings?.ports ?? []).map((p) => [p.id, p.name])));
  const portName = (id: number): string => portNamen.get(id) ?? "";
  // Zugeklappt bleibt zugeklappt (auch nach Ansichtswechsel und Neustart).
  let offen = $derived(mon.dock_open);
  let quelle = $derived($monitorFrozen ?? $monitorEntries);
  let sichtbar = $derived(visible(quelle, { ...mon, filter: $monitorFilter }));
  /** Es werden nur die jüngsten Zeilen gezeichnet (Einstellung „Zeilen“, höchstens der Puffer); der Puffer selbst hält bis zu 5000. */
  let anzeigeMax = $derived(Math.min(mon.lines ?? 500, MONITOR_BUFFER));
  // Info/UI aus: Zeile bleibt, nur der Inhalt fehlt (auch beim Kopieren).
  let zeilen = $derived(
    (sichtbar.length > anzeigeMax ? sichtbar.slice(sichtbar.length - anzeigeMax) : sichtbar).map((e) => withContentSwitch(e, mon)),
  );
  let pausiert = $derived($monitorFrozen !== null);

  // Läuft die Anzeige live und steht die Liste unten, mit neuen Zeilen mitscrollen.
  let unten = true;
  function gescrollt(): void {
    if (liste) unten = liste.scrollHeight - liste.scrollTop - liste.clientHeight < 40;
  }
  $effect(() => {
    zeilen;
    if (pausiert || !unten) return;
    tick().then(() => {
      if (liste) liste.scrollTop = liste.scrollHeight;
    });
  });

  let wrap: HTMLDivElement | undefined = $state();

  // Bild auf/ab blättert die Liste um eine Seite (wie im Terminal). In der
  // Ansicht Monitor auch ohne Fokus; im Dock nur bei Fokus im Monitor, sonst
  // blättert das Terminal.
  function blaettern(e: KeyboardEvent): void {
    if ((e.key !== "PageUp" && e.key !== "PageDown") || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
    if (e.defaultPrevented || !liste) return;
    // Ausgeblendet (z. B. TRACE-Tab in MONITOR gewählt): Taste nicht abfangen.
    if (wrap?.closest("[hidden]")) return;
    const ziel = e.target instanceof Element ? e.target : null;
    const innen = !!ziel && !!wrap?.contains(ziel);
    // Außerhalb nicht in fremden Eingabefeldern und Dialogen.
    const fremd = !!ziel?.closest("input, textarea, select, [contenteditable], dialog, [role=dialog]");
    if (!innen && (mode !== "full" || fremd)) return;
    e.preventDefault();
    const seite = Math.max(liste.clientHeight - 40, 20);
    liste.scrollTop += e.key === "PageUp" ? -seite : seite;
    gescrollt();
  }

  function schalten(k: MonitorSwitch): void {
    // Speichern und Zurücksetzen bei Fehler: zentral in `changeSettings`.
    // Fehlender Schalter (ältere Einstellungen) gilt als an.
    void changeSettings((s) => ({ ...s, monitor: { ...s.monitor, [k]: !(s.monitor[k] ?? true) } }));
  }

  // Bake: Zeile nur in der Ansicht MONITOR; im Dock führt der Knopf (nur bei laufender Bake) dorthin.
  let bakeOffen = $derived(mode === "full" && $settings?.beacon?.open === true);
  function bakeSchalten(): void {
    const offen = mode === "dock" || !bakeOffen;
    void changeSettings((s) => ({ ...s, beacon: { ...BEACON_DEFAULT, ...s.beacon, open: offen } }));
    if (mode === "dock") view.set("monitor");
  }

  function formatWaehlen(f: MonitorFormat): void {
    void changeSettings((s) => ({ ...s, monitor: { ...s.monitor, format: f } }));
  }

  // Strg+C über mehrere Frames: Text im angezeigten Format statt der zusammengewürfelten Spalten.
  // Jedes direkte Kind einer Zeile ist ein Feld (Spalten, Text, Kopf, Klartext, Hex).

  /** Überlappt die Markierung den Knoten mit mindestens einem Zeichen (nicht nur an der Kante)? */
  function sichtbarMarkiert(r: Range, el: Element): boolean {
    const zeile = document.createRange();
    zeile.selectNodeContents(el);
    const von = zeile.comparePoint(r.startContainer, r.startOffset); // -1: Markierung beginnt vor dem Knoten
    const bis = zeile.comparePoint(r.endContainer, r.endOffset); // 1: Markierung endet nach dem Knoten
    if (von > 0 || bis < 0) return false;
    const x = document.createRange();
    if (von < 0) x.setStart(zeile.startContainer, zeile.startOffset);
    else x.setStart(r.startContainer, r.startOffset);
    if (bis > 0) x.setEnd(zeile.endContainer, zeile.endOffset);
    else x.setEnd(r.endContainer, r.endOffset);
    // Nur Knotengrenzen ohne Text (Markierung endet vor dem ersten Zeichen) zählen nicht.
    return x.toString() !== "";
  }

  function formatOpts(): FormatOpts {
    return {
      showTime: mon.time,
      showHex: mon.hex,
      showDetails: mon.details ?? true,
      portName: (en) => ((mon.port ?? true) ? portName(en.port) : null),
      plainLabel: $t("mon_plain"),
      plainMissing: $t("mon_plain_missing"),
    };
  }

  /** Markierung über mehrere Felder/Zeilen als Monitor-Text; null = Markierung normal kopieren. */
  function markierungAlsText(): string | null {
    const sel = window.getSelection();
    if (!liste || !sel || sel.rangeCount === 0 || sel.isCollapsed) return null;
    const r = sel.getRangeAt(0);
    const treffer: MonitorEntry[] = [];
    const els: Element[] = [];
    [...liste.querySelectorAll(".fr")].forEach((el, i) => {
      // Günstige Vorprüfung, damit für unberührte Zeilen keine Range-Objekte entstehen.
      if (!zeilen[i] || !r.intersectsNode(el) || !sichtbarMarkiert(r, el)) return;
      treffer.push(zeilen[i]);
      els.push(el);
    });
    if (treffer.length === 0) return null;
    // Markierung nur in einem Feld einer Zeile (Wort, Rufzeichen, Textzeile): normal kopieren.
    if (els.length === 1 && [...els[0].children].filter((f) => sichtbarMarkiert(r, f)).length <= 1) return null;
    return copyText(treffer, mon.format ?? "hamterm", formatOpts());
  }

  function kopieren(e: ClipboardEvent): void {
    const text = markierungAlsText();
    if (text === null || !e.clipboardData) return;
    e.clipboardData.setData("text/plain", text);
    e.preventDefault();
  }

  /** Markierung in der Liste als Klartext (wie Strg+C); leer, wenn nichts in der Liste markiert ist. */
  function markierterText(): string {
    const sel = window.getSelection();
    if (!liste || !sel || sel.rangeCount === 0 || sel.isCollapsed) return "";
    if (!sel.getRangeAt(0).intersectsNode(liste)) return "";
    return markierungAlsText() ?? sel.toString();
  }

  // Strg+A in der Liste markiert nur die Liste (nicht das ganze Dokument).
  function listeTaste(e: KeyboardEvent): void {
    if (!liste || e.altKey || e.shiftKey || !(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "a") return;
    e.preventDefault();
    window.getSelection()?.selectAllChildren(liste);
  }

  function pause(): void {
    monitorFrozen.set($monitorFrozen ? null : get(monitorEntries));
  }

  function leeren(): void {
    monitorEntries.set([]);
    if ($monitorFrozen) monitorFrozen.set([]);
  }

  async function mitschnitt(): Promise<void> {
    try {
      if ($capturing) {
        await stopCapture();
        capturing.set(false);
        showNotice("notice_capture_stopped");
      } else {
        const pfad = await startCapture();
        capturing.set(true);
        showNotice("notice_capture_started", { path: pfad });
      }
    } catch (e) {
      showNotice("notice_capture_failed", { error: errText(e) });
    }
  }

  const TOGGLES: { k: MonitorSwitch; label: string; farbe?: string }[] = [
    { k: "time", label: "mon_time" },
    { k: "port", label: "mon_port" },
    { k: "hex", label: "mon_hex" },
    { k: "details", label: "mon_details" },
    { k: "info", label: "mon_info", farbe: "var(--c-info)" },
    { k: "ui", label: "mon_ui", farbe: "var(--c-ui)" },
    { k: "status", label: "mon_status", farbe: "var(--c-status)" },
    { k: "debug", label: "mon_debug", farbe: "var(--c-dbg)" },
  ];
  // Rechtsklick-Menü einer Zeile: Kopieren immer; TRACE nur in der Vollansicht für Info-/Status-Frames mit Rufzeichen.
  // Die Markierung wird beim Rechtsklick festgehalten: das Menü nimmt den Fokus.
  let zeilenMenu = $state(null as { x: number; y: number; entry: MonitorEntry; trace: boolean; markiert: string } | null);

  function zeilenMenue(e: MouseEvent, entry: MonitorEntry): void {
    e.preventDefault();
    const trace = mode === "full" && entry.dir !== "Debug" && !!entry.summary && entry.summary.category !== "Ui";
    zeilenMenu = { x: e.clientX, y: e.clientY, entry, trace, markiert: markierterText() };
  }

  // Kopieren: Markierung wie mit Strg+C; ohne Markierung die angeklickte Zeile.
  function menueKopieren(): void {
    const m = zeilenMenu;
    zeilenMenu = null;
    if (!m) return;
    const text = m.markiert || copyText([m.entry], mon.format ?? "hamterm", formatOpts());
    void navigator.clipboard?.writeText(text).catch((err) => lastError.set(errText(err)));
  }

  function traceWaehlen(): void {
    const m = zeilenMenu;
    zeilenMenu = null;
    if (m?.entry.summary) void openTrace(m.entry.port, m.entry.summary.src, m.entry.summary.dst);
  }
</script>

<svelte:window onkeydown={blaettern} />

<div
  bind:this={wrap}
  class:dock={mode === "dock"}
  class:closed={mode === "dock" && !offen}
  class:monwrap={mode === "full"}
  class:with-beacon={bakeOffen}
  style:height={mode === "dock" && offen ? `${hoehe}px` : undefined}
>
  {#if mode === "dock" && offen}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
    <div
      class="dock-grip"
      role="separator"
      aria-orientation="horizontal"
      aria-label={$t("mon_resize")}
      aria-valuenow={hoehe}
      aria-valuemin={DOCK_MIN}
      title={$t("mon_resize")}
      tabindex="0"
      data-testid="dock-grip"
      onpointerdown={ziehBeginn}
      onpointermove={ziehBewegung}
      onpointerup={ziehFertig}
      onpointercancel={ziehFertig}
      onkeydown={griffTaste}
    ></div>
  {/if}
  <div class="mon-head">
    <span class="mon-title"><Icon name="wave" />{$t("nav_monitor")}</span>
    {#each TOGGLES as g, i (g.k)}
      {#if i === 0 || i === 4}<span class="vsep"></span>{/if}
      <button
        type="button"
        class="tog"
        aria-pressed={mon[g.k] ?? true}
        style={g.farbe ? `--tc:${g.farbe}` : undefined}
        disabled={!$settings}
        onclick={() => schalten(g.k)}>{$t(g.label)}</button
      >
    {/each}
    <span class="vsep"></span>
    <select
      class="fmt"
      aria-label={$t("mon_format")}
      title={$t("mon_format")}
      disabled={!$settings}
      value={mon.format ?? "hamterm"}
      onchange={(e) => formatWaehlen(e.currentTarget.value as MonitorFormat)}
    >
      <option value="hamterm">{$t("mon_fmt_hamterm")}</option>
      <option value="tnc" title={$t("mon_fmt_tnc_tip")}>{$t("mon_fmt_tnc")}</option>
    </select>
    <span class="vsep"></span>
    <input type="search" placeholder={$t("mon_filter")} aria-label={$t("mon_filter")} bind:value={$monitorFilter} />
    <span class="sp"></span>
    {#if mode === "full" || $beacon.status}
      <button
        type="button"
        class="btn sm bc-open"
        class:on={$beacon.status !== null}
        data-action="beacon"
        aria-expanded={mode === "full" ? bakeOffen : undefined}
        title={$beacon.status ? $t("bc_on_tip") : $t("bc_tip")}
        disabled={!$settings}
        onclick={bakeSchalten}><Icon name="wave" small />{$t("bc_title")}</button
      >
    {/if}
    <button
      type="button"
      class="icon-btn"
      aria-pressed={pausiert}
      title={pausiert ? $t("mon_resume") : $t("mon_pause")}
      aria-label={pausiert ? $t("mon_resume") : $t("mon_pause")}
      onclick={pause}><Icon name={pausiert ? "play" : "pause"} /></button
    >
    <button
      type="button"
      class="icon-btn"
      class:rec-on={$capturing}
      aria-pressed={$capturing}
      title={$t("mon_capture")}
      aria-label={$t("mon_capture")}
      onclick={mitschnitt}><Icon name="rec" /></button
    >
    <button type="button" class="icon-btn" title={$t("mon_clear")} aria-label={$t("mon_clear")} onclick={leeren}
      ><Icon name="trash" /></button
    >
    {#if mode === "dock"}
      <button
        type="button"
        class="icon-btn"
        title={$t("mon_expand")}
        aria-label={$t("mon_expand")}
        onclick={() => view.set("monitor")}><Icon name="expand" /></button
      >
      <button
        type="button"
        class="icon-btn"
        aria-expanded={offen}
        title={$t("mon_collapse")}
        aria-label={$t("mon_collapse")}
        onclick={() => schalten("dock_open")}><Icon name={offen ? "down" : "up"} /></button
      >
    {/if}
  </div>
  {#if bakeOffen}<BeaconBar />{/if}
  {#if mode === "full" || offen}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
    <div
      class="mon-list"
      class:no-time={!mon.time}
      bind:this={liste}
      onscroll={gescrollt}
      oncopy={kopieren}
      onkeydown={listeTaste}
      role="log"
      aria-live="off"
      aria-label={$t("nav_monitor")}
      tabindex="0"
    >
      {#each zeilen as e (e)}
        <MonitorRow
          entry={e}
          showTime={mon.time}
          showHex={mon.hex}
          showDetails={mon.details ?? true}
          portName={(mon.port ?? true) ? portName(e.port) : null}
          format={mon.format ?? "hamterm"}
          oncontext={(ev) => zeilenMenue(ev, e)}
        />
      {:else}
        <p class="mon-empty">{$t("mon_empty")}</p>
      {/each}
    </div>
  {/if}
</div>
{#if zeilenMenu}
  <MonitorMenu
    x={zeilenMenu.x}
    y={zeilenMenu.y}
    oncopy={menueKopieren}
    ontrace={zeilenMenu.trace ? traceWaehlen : undefined}
    onclose={() => (zeilenMenu = null)}
  />
{/if}
