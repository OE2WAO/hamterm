<script lang="ts">
  // Detail der gewählten APRS-Station (oben in der Seitenleiste).
  import { untrack } from "svelte";
  import { aprsTrackFrames, type AprsStation, type AprsTrackFrame } from "../../lib/api";
  import { aprsTrackPick, bearingDeg, compass, stationDistance, symbolName, NET_PORT, type Position } from "../../lib/aprs";
  import { fmtCoord, fmtDist, units } from "../../lib/units";
  import AprsSymbol from "./AprsSymbol.svelte";
  import { dateStyle, fmtTimeSec } from "../../lib/datetime";
  import { fill, lang, t } from "../../lib/i18n";
  import { settings } from "../../lib/stores";

  let {
    station,
    own,
    oncenter,
    onmessage,
  }: { station: AprsStation | null; own: Position | null; oncenter: (key: string) => void; onmessage?: (key: string) => void } = $props();

  /** Angezeigte Rohframes (neueste zuerst). */
  const RAW_LINES = 5;

  // ---- Gewählter Spurpunkt: statt der letzten Rohpakete die Frames der Spur ----
  let pickMs = $derived(station && $aprsTrackPick?.key === station.key ? $aprsTrackPick.ms : null);
  /** Wechselt, wenn die Frames neu zu holen sind: andere Station oder neues Paket. */
  let fetchSig = $derived(station && pickMs !== null ? `${station.key}|${station.last_ms}|${station.track.length}` : "");
  let frames = $state.raw<{ key: string; list: AprsTrackFrame[] } | null>(null);
  $effect(() => {
    if (!fetchSig) return;
    const key = untrack(() => station!.key);
    let alive = true;
    aprsTrackFrames(key)
      .then((list) => {
        if (alive) frames = { key, list };
      })
      .catch(() => {
        if (alive) frames = null;
      });
    return () => {
      alive = false;
    };
  });
  /** Neueste zuerst; `null` = Rohpakete wie ohne Auswahl (auch solange geladen wird). */
  let lines = $derived(pickMs !== null && frames && frames.key === station?.key && frames.list.length ? [...frames.list].reverse() : null);

  // Gewählte Zeile ins Bild rollen: bei anderer Auswahl und wenn die Liste erscheint.
  let box: HTMLDivElement | undefined = $state();
  let listShown = $derived(lines !== null);
  $effect(() => {
    void pickMs;
    if (!listShown) return;
    box?.querySelector('[aria-current="true"]')?.scrollIntoView?.({ block: "nearest" });
  });

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  const portName = (id: number) => $settings?.ports.find((p) => p.id === id)?.name || `#${id}`;
  const dirLetter = (d: "N" | "S" | "O" | "W") => $t(`aprs_dir_${d}`);

  let dist = $derived(station ? stationDistance(station, own) : null);
  let richtung = $derived.by(() => {
    if (!station?.pos || !own || dist === null) return "";
    const b = bearingDeg(own, station.pos);
    return `${$t(`aprs_dir_${compass(b)}`)} ${Math.round(b)}°`;
  });

  function art(s: AprsStation): string {
    if (s.kind.type === "Object") return fill($t("aprs_kind_object"), { from: s.kind.from });
    if (s.kind.type === "Item") return fill($t("aprs_kind_item"), { from: s.kind.from });
    return $t("aprs_kind_station");
  }

  function viaText(s: AprsStation): string {
    if (s.via.type === "Direct") return $t("aprs_via_direct");
    if (s.via.type === "Digi") return fill($t("aprs_via_digi"), { call: s.via.call });
    if (s.via.type === "Net") return $t("aprs_via_net");
    return $t("aprs_via_third");
  }
</script>

<div class="detail" data-testid="aprs-detail">
  {#if station}
    {@const s = station}
    <div class="h">
      <span class="sym" title={symbolName(s.symbol) ?? ""}><AprsSymbol sym={s.symbol} size={26} /></span><b>{s.name}</b>
      {#if dist !== null}<span class="dist">{fmtDist(dist, $lang, $units.dist)}{richtung ? ` · ${richtung}` : ""}</span>{/if}
    </div>
    <div class="kv">
      <span>{$t("aprs_kind")}</span>
      <div>{art(s)}</div>
      <span>{$t("aprs_heard")}</span>
      <div>
        {fmtTimeSec(s.last_ms, stil)} ·{s.port === NET_PORT ? "" : ` ${portName(s.port)} ·`}
        <span class="via" class:direct={s.via.type === "Direct"}>{viaText(s)}</span>
      </div>
      {#if s.last_rf_ms}
        <span>{$t("aprs_heard_rf")}</span>
        <div data-testid="aprs-detail-rf">{fmtTimeSec(s.last_rf_ms, stil)}</div>
      {/if}
      {#if s.last_net_ms}
        <span>{$t("aprs_heard_net")}</span>
        <div data-testid="aprs-detail-net">{fmtTimeSec(s.last_net_ms, stil)}</div>
      {/if}
      <span>{$t("aprs_position")}</span>
      <div class="mono">
        {#if s.pos}{fmtCoord(s.pos, $units.coord, dirLetter)}{#if s.pos_implausible}
            <em class="warn"> · {$t("aprs_pos_implausible")}</em>{/if}{:else}{$t("aprs_no_pos")}{/if}
      </div>
      {#if s.path}
        <span>{$t("aprs_path")}</span>
        <div class="mono">{s.path}</div>
      {/if}
      {#if s.status}
        <span>{$t("aprs_status")}</span>
        <div>{s.status}</div>
      {/if}
      {#if s.weather}
        <span>{$t("aprs_weather")}</span>
        <div>{s.weather}</div>
      {/if}
    </div>
    {#if s.comment}<div class="cmt">{s.comment}</div>{/if}
    {#if s.echo_by}<div class="echo">{fill($t("aprs_echo"), { call: s.echo_by })}</div>{/if}
    {#if lines}
      <div class="raw list" bind:this={box} aria-label={$t("aprs_raw")} title={$t("aprs_raw")} data-testid="aprs-detail-raw">
        {#each lines as f, i (i)}
          <div class:pick={f.ms === pickMs} aria-current={f.ms === pickMs ? "true" : undefined}>{f.raw}</div>
        {/each}
      </div>
    {:else if s.raw.length}
      <div class="raw" aria-label={$t("aprs_raw")} title={$t("aprs_raw")}>{s.raw.slice(0, RAW_LINES).join("\n")}</div>
    {/if}
    <div class="acts">
      {#if onmessage && s.kind.type === "Station"}
        <button class="btn" type="button" data-testid="aprs-detail-msg" onclick={() => onmessage(s.name)}>{$t("aprs_detail_msg")}</button>
      {/if}
      <button class="btn" type="button" disabled={!s.pos} onclick={() => oncenter(s.key)}>{$t("aprs_on_map")}</button>
    </div>
  {:else}
    <div class="none">{$t("aprs_no_selection")}</div>
  {/if}
</div>

<style>
  .detail {
    padding: 12px 14px;
    border-bottom: 1px solid var(--line);
    max-height: 50%;
    overflow: auto;
    flex: none;
  }
  .h {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .h b {
    font: 600 16px var(--font-mono);
  }
  .sym {
    display: inline-flex;
  }
  .dist {
    margin-left: auto;
    font-size: 12.5px;
    color: var(--muted);
  }
  .kv {
    display: grid;
    grid-template-columns: 86px 1fr;
    gap: 2px 8px;
    font-size: 12.5px;
    margin-top: 8px;
  }
  .kv > span {
    color: var(--muted);
  }
  .kv > div {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .mono {
    font-family: var(--font-mono);
  }
  .warn {
    color: var(--warn);
    font-style: normal;
  }
  .cmt {
    margin-top: 6px;
    font-size: 13px;
    padding: 6px 8px;
    background: var(--surface-2);
    border-radius: 7px;
    overflow-wrap: anywhere;
  }
  .echo {
    margin-top: 6px;
    font-size: 12px;
    color: var(--ok);
  }
  .raw {
    margin-top: 6px;
    font: 11.5px/1.4 var(--font-mono);
    color: var(--muted);
    max-height: 72px;
    overflow: auto;
    white-space: pre;
  }
  /* Zeilen einzeln: Leerraum zwischen ihnen zählt nicht, die Markierung reicht so weit wie die längste. */
  .raw.list {
    white-space: normal;
  }
  .raw.list > div {
    white-space: pre;
    width: max-content;
    min-width: 100%;
  }
  .raw .pick {
    background: color-mix(in srgb, var(--accent) 28%, transparent);
    color: var(--fg);
  }
  .acts {
    display: flex;
    gap: 6px;
    margin-top: 8px;
  }
  .btn {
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
  .none {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
