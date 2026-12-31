<script lang="ts">
  // Höhe, Geschwindigkeit, Steigrate und Messwerte der gewählten Station oder des Objekts als
  // Diagramme. Die Maus im Diagramm markiert die Stelle auf der Karte (`onpoint`).
  import { aprsTrackHistory, type AprsPosition, type AprsStation } from "../../lib/api";
  import { t } from "../../lib/i18n";
  import { trackCharts, trackJoin, trackSpan, trackTicks, type TrackKey, type TrackSample } from "../../lib/trackGraph";
  import { heightUnitText, heightValue, speedUnitText, speedValue, tempUnitText, tempValue, units } from "../../lib/units";
  import { nearestPoint } from "../../lib/wxGraph";
  import GraphPanel, { type PanelChart } from "./GraphPanel.svelte";

  let {
    station,
    onclose,
    onpoint,
  }: { station: AprsStation; onclose: () => void; onpoint: (pos: AprsPosition | null) => void } = $props();

  /** Neue Baken höchstens so oft nachladen: Sonden melden sich oft im Sekundentakt. */
  const RELOAD_MS = 10_000;

  let UNIT = $derived<Partial<Record<TrackKey, string>>>({
    alt: heightUnitText($units.dist),
    speed: speedUnitText($units.dist),
    climb: "m/s",
    temp: tempUnitText($units.temp),
    press: "hPa",
    hum: "%",
    volt: "V",
  });
  const COLOR: Partial<Record<TrackKey, string>> = {
    alt: "#2f7fd8",
    speed: "#e0483a",
    climb: "#1fa7b8",
    temp: "#3aa655",
    press: "#a35bd6",
    hum: "#2f7fd8",
    volt: "#d6a700",
  };
  const DIGITS: Partial<Record<TrackKey, number>> = { climb: 1, temp: 1, press: 1, volt: 2 };

  let key = $derived(station.key);
  let last = $derived(station.last_ms);
  let samples = $state.raw<TrackSample[]>([]);
  let raw = $derived(
    trackCharts(samples, {
      alt: (v) => heightValue(v, $units.dist),
      speed: (v) => speedValue(v, $units.dist),
      temp: (v) => tempValue(v, $units.temp),
    }),
  );
  let span = $derived(trackSpan(raw));
  let join = $derived(trackJoin(samples));
  let charts = $derived<PanelChart[]>(
    raw.map((c) => {
      const title = c.key.startsWith("ch") ? $t("aprs_tr_channel").replace("{n}", c.key.slice(2)) : $t(`aprs_tr_${c.key}`);
      return {
        id: c.key,
        title,
        lines: [
          {
            key: c.key,
            label: title,
            unit: UNIT[c.key] ?? "",
            color: COLOR[c.key] ?? "#2f7fd8",
            digits: DIGITS[c.key] ?? 0,
            points: c.points,
            last: c.last,
          },
        ],
        min: c.min,
        max: c.max,
        ticks: c.ticks,
      };
    }),
  );

  let loadedKey = "";
  let loadedAt = 0;
  // Bei anderer Station sofort laden, bei neuen Baken höchstens alle 10 s.
  $effect(() => {
    const k = key;
    void last;
    if (k !== loadedKey) {
      loadedKey = k;
      loadedAt = 0;
      samples = [];
      onpoint(null);
    }
    const timer = setTimeout(
      () => {
        loadedAt = Date.now();
        aprsTrackHistory(k)
          .then((v) => {
            if (loadedKey === k && mounted) samples = v;
          })
          .catch(() => {});
      },
      Math.max(0, loadedAt + RELOAD_MS - Date.now()),
    );
    return () => clearTimeout(timer);
  });

  let mounted = true;
  $effect(() => () => {
    mounted = false;
    onpoint(null);
  });

  function hover(ts: number | null): void {
    onpoint(ts === null ? null : (nearestPoint(samples.map((s) => ({ ts: s.ts_ms, pos: s.pos })), ts, join / 2)?.pos ?? null));
  }
</script>

{#if charts.length}
  <GraphPanel
    name={station.name}
    title={$t("aprs_tr_title")}
    closeLabel={$t("aprs_tr_close")}
    testid="aprs-tr"
    {charts}
    from={span.from}
    to={span.to}
    {join}
    ticks={trackTicks(span.from, span.to)}
    {onclose}
    onhover={hover}
  />
{/if}
