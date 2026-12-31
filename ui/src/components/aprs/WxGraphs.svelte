<script lang="ts">
  // Wetterverlauf der gewählten Station (24 Stunden), wie die Grafiken beim Anklicken einer
  // Wetterstation in aprsmap. Liegt unten links auf der Karte; ohne Animation.
  import { aprsWxHistory, type AprsStation } from "../../lib/api";
  import { wxCharts, WX_JOIN_MS, WX_SPAN_MS, type WxKey, type WxSample } from "../../lib/wxGraph";
  import { t } from "../../lib/i18n";
  import { speedUnitText, speedValue, tempUnitText, tempValue, units } from "../../lib/units";
  import GraphPanel, { type PanelChart } from "./GraphPanel.svelte";

  let { station, onclose }: { station: AprsStation; onclose: () => void } = $props();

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
  let charts = $derived<PanelChart[] | null>(
    samples &&
      wxCharts(samples, now, {
        temp: (v) => tempValue(v, $units.temp),
        wind: (v) => speedValue(v, $units.dist),
        gust: (v) => speedValue(v, $units.dist),
      }).map((c) => ({
        id: c.def.id,
        title: $t(`aprs_wx_chart_${c.def.id}`),
        dots: c.def.dots,
        lines: c.lines.map((l) => ({ ...l, label: $t(`aprs_wx_${l.key}`), unit: UNIT[l.key], color: COLOR[l.key], digits: DIGITS[l.key] })),
        min: c.min,
        max: c.max,
        ticks: c.ticks,
      })),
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

  /** Volle Stunden alle 3 Stunden (Ortszeit). */
  let ticks = $derived.by(() => {
    const out: { ts: number; label: string }[] = [];
    const d = new Date(now - WX_SPAN_MS);
    d.setMinutes(0, 0, 0);
    for (let ts = d.getTime() + 3600_000; ts <= now; ts += 3600_000) {
      const hour = new Date(ts).getHours();
      if (hour % 3 === 0) out.push({ ts, label: `${hour}h` });
    }
    return out;
  });
</script>

<GraphPanel
  name={station.name}
  title={$t("aprs_wx_title")}
  closeLabel={$t("aprs_wx_close")}
  testid="aprs-wx"
  {charts}
  empty={$t("aprs_wx_none")}
  from={now - WX_SPAN_MS}
  to={now}
  join={WX_JOIN_MS}
  {ticks}
  {onclose}
/>
