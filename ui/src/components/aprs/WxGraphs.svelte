<script lang="ts">
  // Wetterverlauf der gewählten Station (24 Stunden), wie die Grafiken beim Anklicken einer
  // Wetterstation in aprsmap. Liegt unten links auf der Karte; ohne Animation.
  import { aprsWxHistory, type AprsStation } from "../../lib/api";
  import { wxCharts, wxNearest, wxPath, WX_SPAN_MS, type WxChart, type WxKey, type WxSample } from "../../lib/wxGraph";
  import { dateStyle, fmtTimeSec } from "../../lib/datetime";
  import { lang, t } from "../../lib/i18n";
  import { settings } from "../../lib/stores";
  import { speedUnitText, speedValue, tempUnitText, tempValue, units } from "../../lib/units";

  let { station, onclose }: { station: AprsStation; onclose: () => void } = $props();

  /** Zeichenfläche eines Diagramms (SVG-Einheiten). */
  const W = 300;
  const H = 120;

  let UNIT = $derived<Record<WxKey, string>>({
    temp: tempUnitText($units.temp),
    baro: "hPa",
    wind: speedUnitText($units.dist),
    gust: speedUnitText($units.dist),
    dir: "°",
    hum: "%",
    lum: "W/m²",
    rain1: "mm",
    rain24: "mm",
    rain0: "mm",
  });
  const COLOR: Record<WxKey, string> = {
    temp: "#3aa655",
    baro: "#a35bd6",
    wind: "#2f7fd8",
    gust: "#e0483a",
    dir: "#1fa7b8",
    hum: "#2f7fd8",
    lum: "#d6a700",
    rain1: "#e0483a",
    rain24: "#3aa655",
    rain0: "#2f7fd8",
  };
  const DIGITS: Record<WxKey, number> = { temp: 1, baro: 1, wind: 1, gust: 1, dir: 0, hum: 0, lum: 0, rain1: 1, rain24: 1, rain0: 1 };

  let key = $derived(station.key);
  let weather = $derived(station.weather);
  let samples = $state<WxSample[] | null>(null);
  let now = $state(Date.now());
  let charts = $derived<WxChart[]>(
    samples
      ? wxCharts(samples, now, {
          temp: (v) => tempValue(v, $units.temp),
          wind: (v) => speedValue(v, $units.dist),
          gust: (v) => speedValue(v, $units.dist),
        })
      : [],
  );

  // Neu laden bei anderer Station und bei jedem neuen Wetterbericht.
  $effect(() => {
    const k = key;
    void weather;
    let alive = true;
    aprsWxHistory(k)
      .then((v) => {
        if (!alive) return;
        now = Date.now();
        samples = v;
      })
      .catch(() => {
        if (alive) samples = [];
      });
    return () => {
      alive = false;
    };
  });

  function num(v: number, digits: number): string {
    return v.toLocaleString($lang, { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false });
  }

  /** Volle Stunden alle 3 Stunden (Ortszeit) als x-Position und Beschriftung. */
  let ticks = $derived.by(() => {
    const from = now - WX_SPAN_MS;
    const out: { x: number; label: string }[] = [];
    const d = new Date(from);
    d.setMinutes(0, 0, 0);
    for (let ts = d.getTime() + 3600_000; ts <= now; ts += 3600_000) {
      const hour = new Date(ts).getHours();
      if (hour % 3 === 0) out.push({ x: ((ts - from) / WX_SPAN_MS) * W, label: `${hour}h` });
    }
    return out;
  });

  const xOf = (ts: number) => ((ts - (now - WX_SPAN_MS)) / WX_SPAN_MS) * W;
  const yOf = (c: WxChart, v: number) => H - ((v - c.min) / (c.max - c.min)) * H;

  /** Zeitpunkt unter der Maus; gilt für alle Diagramme zugleich. */
  let hover = $state<number | null>(null);

  function move(e: PointerEvent): void {
    const r = (e.currentTarget as Element).getBoundingClientRect();
    if (r.width <= 0) return;
    const f = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
    hover = now - WX_SPAN_MS + f * WX_SPAN_MS;
  }

  /** Letzte Werte, unter der Maus die Werte zu diesem Zeitpunkt („–“ in einer Lücke). */
  function title(c: WxChart): string {
    return c.lines
      .map((l) => {
        const v = hover === null ? l.last : wxNearest(l.points, hover)?.v;
        const name = c.lines.length > 1 ? `${$t(`aprs_wx_${l.key}`)} ` : "";
        return `${name}${v === undefined ? "–" : num(v, DIGITS[l.key])} ${UNIT[l.key]}`;
      })
      .join(" · ");
  }
</script>

<div class="wx" role="region" aria-label={$t("aprs_wx_title")} data-testid="aprs-wx">
  <div class="head">
    <b>{station.name}</b><span data-testid="aprs-wx-time"
      >{hover === null ? $t("aprs_wx_title") : fmtTimeSec(hover, dateStyle($settings?.ui.date_format, $lang))}</span
    >
    <button type="button" class="x" aria-label={$t("aprs_wx_close")} title={$t("aprs_wx_close")} onclick={onclose}>×</button>
  </div>
  {#if samples === null}
    <div class="none">{$t("aprs_wx_loading")}</div>
  {:else if charts.length === 0}
    <div class="none" data-testid="aprs-wx-none">{$t("aprs_wx_none")}</div>
  {:else}
    {#each charts as c (c.def.id)}
      <div class="chart" data-testid="aprs-wx-chart" data-chart={c.def.id}>
        <div class="ct"><span>{$t(`aprs_wx_chart_${c.def.id}`)}</span><span class="val">{title(c)}</span></div>
        <div class="plot">
          {#each c.ticks as v (v)}<span class="ax" style:top="{yOf(c, v)}px">{v}</span>{/each}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <svg
            viewBox="0 0 {W} {H + 12}"
            preserveAspectRatio="none"
            aria-hidden="true"
            onpointermove={move}
            onpointerleave={() => (hover = null)}
          >
            <rect x="0" y="0" width={W} height={H} class="bg" />
            {#each c.ticks as v (v)}<line x1="0" x2={W} y1={yOf(c, v)} y2={yOf(c, v)} class="grid" />{/each}
            {#each ticks as tk (tk.x)}
              <line x1={tk.x} x2={tk.x} y1="0" y2={H} class="grid" />
              <text x={tk.x} y={H + 10} class="lbl">{tk.label}</text>
            {/each}
            {#each c.lines as l (l.key)}
              {#if c.def.dots}
                {#each l.points as p}<circle cx={xOf(p.ts)} cy={yOf(c, p.v)} r="1.4" fill={COLOR[l.key]} />{/each}
              {:else}
                <path d={wxPath(l.points, now, c.min, c.max, W, H)} stroke={COLOR[l.key]} />
              {/if}
            {/each}
            {#if hover !== null}
              <line x1={xOf(hover)} x2={xOf(hover)} y1="0" y2={H} class="cursor" />
              {#each c.lines as l (l.key)}
                {@const p = wxNearest(l.points, hover)}
                {#if p}<circle cx={xOf(p.ts)} cy={yOf(c, p.v)} r="3" fill={COLOR[l.key]} class="hit" />{/if}
              {/each}
            {/if}
          </svg>
        </div>
        {#if c.lines.length > 1}
          <div class="keys">
            {#each c.lines as l (l.key)}<span><i style:background={COLOR[l.key]}></i>{$t(`aprs_wx_${l.key}`)}</span>{/each}
          </div>
        {/if}
      </div>
    {/each}
  {/if}
</div>

<style>
  .wx {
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
