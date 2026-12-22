<script lang="ts">
  import { t } from "../../lib/i18n";

  // Pegelanzeige eines Soundkarten-Ports: Balken −60…0 dBFS, empfohlener Bereich −20…−6 dBFS grün,
  // Punkt „Kanal belegt“ (DCD) und Hinweis „Senden“. Werte älter als 1 s erscheinen grau.
  let {
    level,
    dcd,
    tx,
    at,
    now,
  }: { level: number; dcd: boolean; tx: boolean; at: number; now?: number } = $props();

  const MIN = -60;
  const STALE_MS = 1000;
  const GRUEN_VON = -20;
  const GRUEN_BIS = -6;
  const prozent = (db: number): number => Math.min(100, Math.max(0, ((db - MIN) / -MIN) * 100));

  // Eigene Uhr, wenn keine übergeben wird (die Anzeige muss schneller altern als die Programmuhr).
  let uhr = $state(Date.now());
  $effect(() => {
    if (now !== undefined) return;
    const id = setInterval(() => (uhr = Date.now()), 500);
    return () => clearInterval(id);
  });

  let alt = $derived((now ?? uhr) - at > STALE_MS);
  let breite = $derived(prozent(level));
  let text = $derived(level <= -100 ? "−∞" : `${Math.round(level)}`);
</script>

<div class="audio-level" class:stale={alt} data-audio-level role="group" aria-label={$t("po_sc_level")}>
  <div class="al-bar" role="meter" aria-valuemin={MIN} aria-valuemax={0} aria-valuenow={Math.max(MIN, level)} aria-label={$t("po_sc_level")}>
    <span
      class="al-range"
      data-level-range
      style="left:{prozent(GRUEN_VON)}%;width:{prozent(GRUEN_BIS) - prozent(GRUEN_VON)}%"
    ></span>
    <span class="al-fill" data-level-bar style="width:{breite}%"></span>
  </div>
  <span class="al-db mono">{text} dBFS</span>
  <span class="al-dcd" title={$t("po_sc_dcd_title")}
    ><span class="al-dot" class:on={dcd && !alt} data-dcd></span>{$t("po_sc_dcd")}</span
  >
  {#if tx}<span class="al-tx" data-tx>{$t("po_sc_tx")}</span>{/if}
</div>

<style>
  .audio-level{display:flex; align-items:center; gap:10px; flex-wrap:wrap}
  .al-bar{position:relative; flex:1 1 180px; min-width:140px; height:10px; border-radius:5px; background:var(--line); overflow:hidden}
  .al-range{position:absolute; top:0; bottom:0; background:color-mix(in srgb, var(--ok) 28%, transparent)}
  .al-fill{position:absolute; left:0; top:0; bottom:0; background:var(--accent); transition:width 0.15s linear}
  .al-db{font-size:12px; color:var(--muted); min-width:72px; text-align:right}
  .al-dcd{display:inline-flex; align-items:center; gap:5px; font-size:12px; color:var(--muted)}
  .al-dot{width:8px; height:8px; border-radius:50%; background:var(--faint)}
  .al-dot.on{background:var(--warn)}
  .al-tx{font-size:12px; font-weight:600; padding:1px 8px; border-radius:999px; color:var(--err); background:color-mix(in srgb, var(--err) 13%, transparent)}
  .stale .al-fill{background:var(--faint)}
  .stale .al-db{opacity:0.6}
</style>
