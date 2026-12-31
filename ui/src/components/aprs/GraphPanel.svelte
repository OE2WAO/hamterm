<script lang="ts" module>
  /** Eine Linie eines Diagramms. */
  export interface PanelLine {
    key: string;
    /** Name in der Legende und vor dem Wert (nur bei mehreren Linien gezeigt). */
    label: string;
    unit: string;
    color: string;
    digits: number;
    points: { ts: number; v: number }[];
    last: number;
  }
  /** Ein Diagramm mit fertiger y-Achse. */
  export interface PanelChart {
    id: string;
    title: string;
    /** Punkte statt Linie. */
    dots?: boolean;
    lines: PanelLine[];
    min: number;
    max: number;
    ticks: number[];
  }
</script>

<script lang="ts">
  // Diagramme untereinander mit gemeinsamer Zeitachse, unten links auf der Karte (Wetterverlauf,
  // Höhe und Geschwindigkeit). Die Maus zeigt in allen Diagrammen denselben Zeitpunkt; ohne Animation.
  import { dateStyle, fmtTimeSec } from "../../lib/datetime";
  import { lang, t } from "../../lib/i18n";
  import { settings } from "../../lib/stores";
  import { linePath, nearestPoint } from "../../lib/wxGraph";

  let {
    name,
    title,
    closeLabel,
    testid,
    charts,
    empty = "",
    from,
    to,
    join,
    ticks,
    onclose,
    onhover,
  }: {
    name: string;
    title: string;
    closeLabel: string;
    testid: string;
    /** `null`: wird geladen. */
    charts: PanelChart[] | null;
    /** Text ohne Diagramme. */
    empty?: string;
    /** Zeitraum der x-Achse (ms). */
    from: number;
    to: number;
    /** Größte Lücke, über die eine Linie noch verbunden wird (ms). */
    join: number;
    /** Beschriftete Zeitpunkte. */
    ticks: { ts: number; label: string }[];
    onclose: () => void;
    /** Zeitpunkt unter der Maus, `null` außerhalb. */
    onhover?: (ts: number | null) => void;
  } = $props();

  /** Zeichenfläche eines Diagramms (SVG-Einheiten). */
  const W = 300;
  const H = 120;

  function num(v: number, digits: number): string {
    return v.toLocaleString($lang, { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false });
  }
  const axis = (v: number) => v.toLocaleString($lang, { maximumFractionDigits: 3, useGrouping: false });

  const xOf = (ts: number) => ((ts - from) / (to - from)) * W;
  const yOf = (c: PanelChart, v: number) => H - ((v - c.min) / (c.max - c.min)) * H;

  /** Zeitpunkt unter der Maus; gilt für alle Diagramme zugleich. */
  let hover = $state<number | null>(null);

  function setHover(ts: number | null): void {
    hover = ts;
    onhover?.(ts);
  }

  function move(e: PointerEvent): void {
    const r = (e.currentTarget as Element).getBoundingClientRect();
    if (r.width <= 0) return;
    const f = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
    setHover(from + f * (to - from));
  }

  /** Letzte Werte, unter der Maus die Werte zu diesem Zeitpunkt („–“ in einer Lücke). */
  function values(c: PanelChart): string {
    return c.lines
      .map((l) => {
        const v = hover === null ? l.last : nearestPoint(l.points, hover, join / 2)?.v;
        const head = c.lines.length > 1 ? `${l.label} ` : "";
        return `${head}${v === undefined ? "–" : num(v, l.digits)}${l.unit ? ` ${l.unit}` : ""}`;
      })
      .join(" · ");
  }
</script>

<div class="panel" role="region" aria-label={title} data-testid={testid}>
  <div class="head">
    <b>{name}</b><span data-testid="{testid}-time">{hover === null ? title : fmtTimeSec(hover, dateStyle($settings?.ui.date_format, $lang))}</span>
    <button type="button" class="x" aria-label={closeLabel} title={closeLabel} onclick={onclose}>×</button>
  </div>
  {#if charts === null}
    <div class="none">{$t("aprs_wx_loading")}</div>
  {:else if charts.length === 0}
    <div class="none" data-testid="{testid}-none">{empty}</div>
  {:else}
    {#each charts as c (c.id)}
      <div class="chart" data-testid="{testid}-chart" data-chart={c.id}>
        <div class="ct"><span>{c.title}</span><span class="val">{values(c)}</span></div>
        <div class="plot">
          {#each c.ticks as v (v)}<span class="ax" style:top="{yOf(c, v)}px">{axis(v)}</span>{/each}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <svg
            viewBox="0 0 {W} {H + 12}"
            preserveAspectRatio="none"
            aria-hidden="true"
            onpointermove={move}
            onpointerleave={() => setHover(null)}
          >
            <rect x="0" y="0" width={W} height={H} class="bg" />
            {#each c.ticks as v (v)}<line x1="0" x2={W} y1={yOf(c, v)} y2={yOf(c, v)} class="grid" />{/each}
            {#each ticks as tk (tk.ts)}
              <line x1={xOf(tk.ts)} x2={xOf(tk.ts)} y1="0" y2={H} class="grid" />
              <text x={xOf(tk.ts)} y={H + 10} class="lbl">{tk.label}</text>
            {/each}
            {#each c.lines as l (l.key)}
              {#if c.dots}
                {#each l.points as p}<circle cx={xOf(p.ts)} cy={yOf(c, p.v)} r="1.4" fill={l.color} />{/each}
              {:else}
                <path d={linePath(l.points, { from, to, join, min: c.min, max: c.max, w: W, h: H })} stroke={l.color} />
              {/if}
            {/each}
            {#if hover !== null}
              <line x1={xOf(hover)} x2={xOf(hover)} y1="0" y2={H} class="cursor" />
              {#each c.lines as l (l.key)}
                {@const p = nearestPoint(l.points, hover, join / 2)}
                {#if p}<circle cx={xOf(p.ts)} cy={yOf(c, p.v)} r="3" fill={l.color} class="hit" />{/if}
              {/each}
            {/if}
          </svg>
        </div>
        {#if c.lines.length > 1}
          <div class="keys">
            {#each c.lines as l (l.key)}<span><i style:background={l.color}></i>{l.label}</span>{/each}
          </div>
        {/if}
      </div>
    {/each}
  {/if}
</div>

<style>
  .panel {
    position: absolute;
    left: 10px;
    bottom: 30px;
    z-index: 1000;
    width: 340px;
    max-height: calc(100% - 110px);
    overflow: auto;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--surface);
    border: 1px solid var(--line);
    font-size: 11.5px;
    pointer-events: auto;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin-bottom: 4px;
  }
  .head b {
    font: 600 13px var(--font-mono);
  }
  .head span {
    color: var(--muted);
  }
  .x {
    margin-left: auto;
    border: none;
    background: none;
    color: var(--muted);
    font-size: 16px;
    line-height: 1;
    cursor: pointer;
  }
  .none {
    color: var(--muted);
  }
  .chart + .chart {
    margin-top: 6px;
  }
  .ct {
    display: flex;
    gap: 8px;
    justify-content: space-between;
  }
  .ct span:first-child {
    color: var(--muted);
  }
  .val {
    font-family: var(--font-mono);
  }
  .plot {
    position: relative;
    padding-left: 34px;
    margin: 5px 0 0;
  }
  .ax {
    position: absolute;
    left: 0;
    width: 30px;
    text-align: right;
    transform: translateY(-50%);
    font: 9px/1 var(--font-mono);
    color: var(--muted);
  }
  svg {
    display: block;
    width: 100%;
    height: 132px;
  }
  .bg {
    fill: var(--surface-2);
  }
  .grid {
    stroke: var(--line);
    stroke-width: 0.6;
  }
  .cursor {
    stroke: var(--fg);
    stroke-width: 0.8;
  }
  .hit {
    stroke: var(--surface);
    stroke-width: 1;
  }
  .lbl {
    fill: var(--muted);
    font-size: 8.5px;
    text-anchor: middle;
  }
  path {
    fill: none;
    stroke-width: 1.4;
    vector-effect: non-scaling-stroke;
  }
  .keys {
    display: flex;
    gap: 10px;
    padding-left: 34px;
    color: var(--muted);
  }
  .keys i {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 2px;
    margin-right: 4px;
  }
</style>
