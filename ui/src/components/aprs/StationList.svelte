<script lang="ts">
  // Stationsliste im Bereich APRS: Symbol, Rufzeichen, Entfernung, Richtung, Zeit.
  import type { AprsStation } from "../../lib/api";
  import { bearingDeg, compass, listWindow, ROW_H, stationDistance, type Position, NET_PORT, type SortKey, type WayFilter } from "../../lib/aprs";
  import AprsSymbol from "./AprsSymbol.svelte";
  import { fmtDist, units } from "../../lib/units";
  import { dateStyle, fmtTime } from "../../lib/datetime";
  import { fill, lang, t } from "../../lib/i18n";
  import { agoText } from "../../lib/portStatus";
  import { clock, settings } from "../../lib/stores";

  let {
    stations,
    own,
    selected,
    sortKey = $bindable("time"),
    way = $bindable("all"),
    onselect,
    oncenter,
  }: {
    stations: AprsStation[];
    own: Position | null;
    selected: string | null;
    sortKey?: SortKey;
    way?: WayFilter;
    onselect: (key: string) => void;
    oncenter: (key: string) => void;
  } = $props();

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));

  /**
   * Nur die sichtbaren Zeilen zeichnen (mit Rand zum Blättern): über NET kommen leicht über
   * tausend Stationen, und jede gezeichnete Zeile wird bei jedem Stationspaket neu berechnet.
   * Leere Blöcke darüber und darunter halten die Gesamthöhe für den Rollbalken.
   */
  const EXTRA_ROWS = 10;
  let list: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  /** Sichtbare Höhe; bis zur ersten Messung ein üblicher Wert. */
  let height = $state(800);
  let win = $derived(listWindow(stations.length, scrollTop, height, ROW_H, EXTRA_ROWS));
  let rows = $derived(stations.slice(win.start, win.end));

  $effect(() => {
    const el = list;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      if (el.clientHeight > 0) height = el.clientHeight;
    });
    ro.observe(el);
    return () => ro.disconnect();
  });

  const portName = (id: number) => $settings?.ports.find((p) => p.id === id)?.name || `#${id}`;

  function viaText(s: AprsStation): string {
    if (s.via.type === "Direct") return $t("aprs_via_direct");
    if (s.via.type === "Digi") return fill($t("aprs_via_digi"), { call: s.via.call });
    if (s.via.type === "Net") return $t("aprs_via_net");
    return $t("aprs_via_third");
  }

  function unter(s: AprsStation): string {
    if (s.kind.type === "Object") return fill($t("aprs_kind_object"), { from: s.kind.from });
    if (s.kind.type === "Item") return fill($t("aprs_kind_item"), { from: s.kind.from });
    return s.port === NET_PORT ? "" : portName(s.port);
  }

  const SPALTEN: { key: SortKey | null; label: string; cls: string }[] = [
    { key: null, label: "", cls: "" },
    { key: "call", label: "aprs_col_call", cls: "" },
    { key: "dist", label: "aprs_col_dist", cls: "r" },
    { key: null, label: "aprs_col_dir", cls: "" },
    { key: "time", label: "aprs_col_time", cls: "r" },
  ];
</script>

<div class="wayrow" role="group" aria-label={$t("aprs_way_filter")}>
  {#each ["all", "rf", "net"] as const as w (w)}
    <button type="button" data-testid={`aprs-way-${w}`} aria-pressed={way === w} onclick={() => (way = w)}>{$t(`aprs_way_${w}`)}</button>
  {/each}
</div>
<div
  class="list"
  role="listbox"
  aria-label={$t("aprs_tab_stations")}
  bind:this={list}
  onscroll={(e) => (scrollTop = e.currentTarget.scrollTop)}
>
  <div class="lhead">
    {#each SPALTEN as sp, i (i)}
      {#if sp.key}
        {@const k = sp.key}
        <button type="button" class={sp.cls} aria-pressed={sortKey === k} onclick={() => (sortKey = k)}>{$t(sp.label)}</button>
      {:else}
        <span>{sp.label ? $t(sp.label) : ""}</span>
      {/if}
    {/each}
  </div>
  <div data-testid="aprs-pad-top" aria-hidden="true" style:height={`${win.start * ROW_H}px`}></div>
  {#each rows as s, i (s.key)}
    {@const d = stationDistance(s, own)}
    <div
      class="row"
      role="option"
      tabindex="-1"
      data-testid="aprs-row"
      data-key={s.key}
      style:height={`${ROW_H}px`}
      aria-posinset={win.start + i + 1}
      aria-setsize={stations.length}
      aria-selected={s.key === selected}
      onclick={() => onselect(s.key)}
      ondblclick={() => oncenter(s.key)}
      onkeydown={(e) => {
        if (e.key === "Enter") oncenter(s.key);
      }}
    >
      <span class="sym"><AprsSymbol sym={s.symbol} size={20} /></span>
      <span class="c"
        >{s.name}<small><span class="via" class:direct={s.via.type === "Direct"}>{viaText(s)}</span>{#if unter(s)} · {unter(s)}{/if}</small></span
      >
      <span class="r">{d === null ? "–" : fmtDist(d, $lang, $units.dist)}</span>
      <span>{d === null || !own || !s.pos ? "–" : $t(`aprs_dir_${compass(bearingDeg(own, s.pos))}`)}</span>
      <span class="r t">{fmtTime(s.last_ms, stil)}<small data-testid="aprs-ago">{fill($t("aprs_ago"), { ago: agoText($clock - s.last_ms) })}</small></span>
    </div>
  {:else}
    <div class="empty">{$t("aprs_empty")}</div>
  {/each}
  <div data-testid="aprs-pad-bottom" aria-hidden="true" style:height={`${(stations.length - win.end) * ROW_H}px`}></div>
</div>

<style>
  .list {
    overflow: auto;
    flex: 1;
    min-height: 0;
  }
  .wayrow {
    display: flex;
    gap: 4px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line-soft);
    flex: none;
  }
  .wayrow button {
    border: 1px solid var(--line);
    background: var(--surface-2);
    color: var(--fg);
    border-radius: 999px;
    padding: 2px 10px;
    font-size: 12px;
    cursor: pointer;
  }
  .wayrow button[aria-pressed="true"] {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  .lhead,
  .row {
    display: grid;
    grid-template-columns: 22px 1fr 62px 30px 58px;
    gap: 6px;
    padding: 6px 12px;
    align-items: center;
  }
  .lhead {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--faint);
    border-bottom: 1px solid var(--line-soft);
    position: sticky;
    top: 0;
    background: var(--surface);
    z-index: 1;
  }
  .lhead button {
    border: 0;
    background: transparent;
    padding: 0;
    font: inherit;
    letter-spacing: inherit;
    text-transform: inherit;
    color: inherit;
    cursor: pointer;
    text-align: left;
  }
  .lhead button.r {
    text-align: right;
  }
  .lhead button[aria-pressed="true"] {
    color: var(--accent);
  }
  .row {
    box-sizing: border-box;
    overflow: hidden;
    border-bottom: 1px solid var(--line-soft);
    font-size: 12.5px;
    cursor: pointer;
  }
  .row:hover {
    background: var(--surface-2);
  }
  .row[aria-selected="true"] {
    background: var(--accent-soft);
  }
  .c {
    font-family: var(--font-mono);
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .c small {
    display: block;
    font: 400 11px var(--font-ui);
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .r {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .t small {
    display: block;
    font: 400 11px var(--font-ui);
    color: var(--muted);
    white-space: nowrap;
  }
  .sym {
    display: inline-flex;
    vertical-align: middle;
  }
  .via {
    font-size: 10.5px;
    border-radius: 999px;
    padding: 0 6px;
    border: 1px solid var(--line);
    color: var(--muted);
  }
  .via.direct {
    border-color: var(--ok);
    color: var(--ok);
  }
  .empty {
    padding: 16px 12px;
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
