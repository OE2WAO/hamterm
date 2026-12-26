<script lang="ts">
  import type { MonitorEntry, MonitorFormat } from "../lib/api";
  import { detail, hexOf, kindLabel, kindTitle } from "../lib/monitorFilter";
  import { t } from "../lib/i18n";
  import { timeOf, tncHead } from "../lib/monitorFormat";
  import { aprsTrackPick } from "../lib/aprs";
  import { view } from "../lib/stores";
  import Icon from "./Icon.svelte";

  let {
    entry,
    showTime,
    showHex,
    showDetails = true,
    portName = null,
    format = "hamterm",
    oncontext,
  }: {
    entry: MonitorEntry;
    showTime: boolean;
    showHex: boolean;
    showDetails?: boolean;
    /** Name des Ports (Schalter „Port“); `null`: keine Spalte. */
    portName?: string | null;
    format?: MonitorFormat;
    /** Rechtsklick auf die Zeile (nur Vollansicht). */
    oncontext?: (e: MouseEvent) => void;
  } = $props();

  const FARBE = { Info: "var(--c-info)", Ui: "var(--c-ui)", Status: "var(--c-status)" } as const;

  let s = $derived(entry.summary);
  let debug = $derived(entry.dir === "Debug");
  let zeit = $derived(timeOf(entry));
  // TNC-Format: Kopfzeile und darunter der Text (bei Debug steht die erste Zeile schon im Kopf).
  let tncKopf = $derived(
    tncHead(entry, { showTime, showHex, showDetails, portName: () => portName, plainLabel: "", plainMissing: "" }),
  );
  let tncText = $derived.by(() => {
    const l = entry.text.split(/\r\n|\r|\n/);
    while (l.length && l[l.length - 1] === "") l.pop();
    return (debug ? l.slice(1) : l).join("\n");
  });
  let via = $derived(s ? s.via.map(([c, used]) => c + (used ? "*" : "")).join(",") : "");

  /** Immer ein neues Objekt, damit die Karte auch beim zweiten Klick zentriert. */
  function zurKarte(p: { key: string; ms: number }): void {
    aprsTrackPick.set({ key: p.key, ms: p.ms });
    view.set("aprs");
  }
</script>

{#snippet extra()}
<!-- Gepackter Chat: darunter im selben Frame der Klartext (Kompression ist keine Verschlüsselung). -->
{#if entry.plain != null}
  <div class="mon-plain" data-testid="mon-plain"><span class="mon-plain-l">{$t("mon_plain")}</span>{entry.plain}</div>
{:else if entry.plain_missing}
  <div class="mon-plain missing" data-testid="mon-plain-missing">{$t("mon_plain_missing")}</div>
{/if}
{#if showHex && !debug && entry.raw.length}<div class="hex">{hexOf(entry.raw)}</div>{/if}
{/snippet}

<!-- Nur das Symbol ist klickbar: Text der Zeile lässt sich weiter markieren und kopieren. -->
{#snippet karte()}
{#if entry.aprs}<button
    type="button"
    class="mon-map"
    data-action="aprs-map"
    title={$t("mo_aprs_on_map")}
    aria-label={$t("mo_aprs_on_map")}
    onclick={() => zurKarte(entry.aprs!)}><Icon name="map" small /></button
  >{/if}
{/snippet}

{#if format === "tnc"}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="fr tnc" class:dbg={debug} oncontextmenu={oncontext}>
    <div class="tnc-head" class:tx={entry.dir === "Tx"} class:rx={entry.dir === "Rx"}>{tncKopf}{@render karte()}</div>
    {#if tncText}<div class="tnc-txt">{tncText}</div>{/if}
    {@render extra()}
  </div>
{:else}
<!-- Reihenfolge: Zeit, Richtung, Rufzeichen, Frame-Art, Text; Details rechts. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="fr" class:dbg={debug} oncontextmenu={oncontext}>
  {#if showTime}<span class="c-time">{zeit}</span>{/if}
  {#if portName}<span class="c-port" data-testid="mon-port" title={portName}>{portName}</span>{/if}
  {#if debug}
    <span class="c-dir">⚙</span>
    <span class="c-path">hamterm</span>
    <span class="c-type"><span class="ftype" style="--c:var(--c-dbg)">DBG</span></span>
  {:else}
    <span
      class="c-dir"
      class:tx={entry.dir === "Tx"}
      class:rx={entry.dir === "Rx"}
      title={entry.dir === "Tx" ? $t("mon_tx") : $t("mon_rx")}>{entry.dir === "Tx" ? "▶" : "◀"}</span
    >
    <span class="c-path">{s ? `${s.src}>${s.dst}` : ""}{#if via}<span class="via"> via {via}</span>{/if}</span>
    <span class="c-type"
      ><span class="ftype" style="--c:{s ? FARBE[s.category] : 'var(--c-dbg)'}" title={s ? kindTitle(s, $t) || undefined : undefined}
        >{s ? kindLabel(s) : "?"}</span
      ></span
    >
  {/if}
  <span class="c-txt">{entry.text}</span>
  {@render karte()}
  {#if showDetails && !debug}<span class="c-det">{s ? detail(s) : ""}</span>{/if}
  {@render extra()}
</div>
{/if}
