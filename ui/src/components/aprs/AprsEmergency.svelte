<script lang="ts">
  // Notfallwarnung über der Karte: große Meldung, nach dem Quittieren eine schmale Zeile.
  import { aprsStations, bearingDeg, compass, distanceKm, durText, type Position } from "../../lib/aprs";
  import type { AprsEmergency } from "../../lib/api";
  import { dateStyle, fmtTimeSec } from "../../lib/datetime";
  import {
    ackEmergency,
    closeEmergency,
    emergencies,
    emergencyIndex,
    emergencySilent,
    emergencySound,
    reopenEmergency,
    stepEmergency,
    watchHeight,
  } from "../../lib/aprsEmergency";
  import { fill, lang, t } from "../../lib/i18n";
  import { settings } from "../../lib/stores";
  import { fmtCoord, fmtDist, toLocator, units } from "../../lib/units";

  let {
    own,
    top,
    onmessage,
    onheight,
  }: {
    own: Position | null;
    /** Abstand vom oberen Rand der Karte (unter der Kartenleiste). */
    top: number;
    onmessage?: (key: string) => void;
    /** Höhe der Meldung in Pixeln, damit die Karte die Station darunter hält. */
    onheight: (h: number) => void;
  } = $props();

  let item = $derived($emergencies[$emergencyIndex] ?? null);
  let a = $derived(item?.alert ?? null);
  let test = $derived(a?.kind === "Test");
  let pos = $derived(a ? ($aprsStations.get(a.key)?.pos ?? a.pos) : null);
  let many = $derived($emergencies.length > 1);
  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  let place = $derived.by(() => {
    if (!pos || !own) return "";
    const b = bearingDeg(own, pos);
    return `${fmtDist(distanceKm(own, pos), $lang, $units.dist)} · ${$t(`aprs_dir_${compass(b)}`)} ${Math.round(b) % 360}°`;
  });

  let now = $state(Date.now());
  $effect(() => {
    if (!item?.open) return;
    now = Date.now();
    const h = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(h);
  });

  // Fokus auf die Meldung selbst, nicht auf „Quittieren“: Wer gerade im TERMINAL tippt,
  // quittiert so nicht versehentlich mit Leer- oder Eingabetaste.
  let card: HTMLElement | undefined = $state();
  let shown = $derived(item?.open ? item.alert.key : null);
  $effect(() => {
    if (shown && card && !card.contains(document.activeElement)) card.focus({ preventScroll: true });
  });

  const source = (e: AprsEmergency): string => {
    const way = e.via ? `${e.port_name} ${fill($t("aprs_via_digi"), { call: e.via })}` : e.port_name;
    const by = e.from !== e.name ? ` · ${fill($t("aprs_emg_by"), { call: e.from })}` : "";
    return `${$t(`aprs_emg_sign_${e.sign}`)} · ${way}${by}`;
  };

  let copied = $state("");
  function copy(): void {
    if (!pos || !a) return;
    const key = a.key;
    // Dezimalgrad ohne Zusatz, damit Kartendienste die Position annehmen.
    const coord = fmtCoord(pos, $units.coord);
    const text = $units.coord === "dd" || $units.coord === "loc" ? coord : `${coord} ${toLocator(pos)}`;
    void navigator.clipboard
      ?.writeText(text)
      .then(() => (copied = key))
      .catch(() => {});
  }
</script>

{#snippet pager()}
  {#if many}
    <span class="pg">
      <button type="button" aria-label={$t("aprs_emg_prev")} onclick={() => stepEmergency(-1)}>‹</button>
      {fill($t("aprs_emg_page"), { i: String($emergencyIndex + 1), n: String($emergencies.length) })}
      <button type="button" aria-label={$t("aprs_emg_next")} onclick={() => stepEmergency(1)}>›</button>
    </span>
  {/if}
{/snippet}

{#if item && a}
  <!-- Tasten gelten der Meldung, nicht den Kürzeln der Karte. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_no_static_element_interactions -->
  <div class="emg" class:test style:top="{top}px" use:watchHeight={onheight} onkeydown={(e) => e.stopPropagation()}>
    {#if item.open}
      <div class="big" role="alertdialog" tabindex="-1" aria-labelledby="emg-ttl" aria-describedby="emg-txt" bind:this={card} data-testid="aprs-emergency">
        <div class="hd">
          <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true"><path d="M12 3 22 20H2Z" /><path d="M12 10v4.5M12 17.4v.1" /></svg>
          <b id="emg-ttl">{$t(test ? "aprs_emg_test" : "aprs_emg_title")}</b>
          {@render pager()}
          <span class="time">{fmtTimeSec(a.time_ms, stil)} · {fill($t("aprs_ago"), { ago: durText(now - a.time_ms) })}</span>
        </div>
        <div class="bd">
          <div class="who"><b>{a.name}</b><span>{place}</span></div>
          <div class="txt" id="emg-txt" class:none={!a.text}>{a.text || $t("aprs_emg_no_text")}</div>
          <div class="kv">
            {#if pos}<b>{fmtCoord(pos, $units.coord)}</b>{#if $units.coord !== "loc"} · {toLocator(pos)}{/if}{:else}{$t("aprs_emg_no_pos")}{/if}
          </div>
          <div class="kv" data-testid="aprs-emergency-source">{source(a)}</div>
          {#if item.ended}<div class="kv ended" role="status">{$t("aprs_emg_ended")}</div>{/if}
        </div>
        <div class="ft">
          {#if item.ackedMs === null}
            <button type="button" class="p" data-testid="aprs-emergency-ack" onclick={() => ackEmergency(a.key)}>{$t("aprs_emg_ack")}</button>
          {:else}
            <button type="button" class="p" onclick={() => closeEmergency(a.key)}>{$t("close")}</button>
          {/if}
          {#if onmessage}<button type="button" onclick={() => onmessage(a.from)}>{$t("aprs_emg_msg")}</button>{/if}
          <button type="button" disabled={!pos} onclick={copy}>{$t(copied === a.key ? "aprs_emg_copied" : "aprs_emg_copy")}</button>
          <span class="sp"></span>
          {#if $emergencySound}
            <button type="button" data-testid="aprs-emergency-silent" onclick={() => emergencySilent.set(true)}>{$t("aprs_emg_sound_off")}</button>
          {/if}
        </div>
      </div>
    {:else}
      <div class="strip" role="status" data-testid="aprs-emergency-strip">
        <span class="mark" aria-hidden="true">▲</span>
        <span class="grow"><b>{a.name}</b> · {fill($t(test ? "aprs_emg_acked_test" : "aprs_emg_acked"), { time: fmtTimeSec(item.ackedMs ?? a.time_ms, stil) })}</span>
        {@render pager()}
        <button type="button" onclick={() => reopenEmergency(a.key)}>{$t("aprs_emg_show")}</button>
        <button type="button" onclick={() => closeEmergency(a.key)}>{$t("close")}</button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .emg {
    /* Kräftiges Rot bzw. Orange mit weißer Schrift, hell wie dunkel gleich. */
    --c: #c23b33;
    position: absolute;
    left: 50%;
    transform: translateX(-50%);
    width: min(560px, calc(100% - 20px));
    z-index: 1200;
  }
  .emg.test {
    --c: #a86500;
  }
  .big {
    background: var(--surface);
    color: var(--fg);
    border: 3px solid var(--c);
    border-radius: 12px;
    box-shadow: 0 14px 40px rgba(0, 0, 0, 0.45);
    overflow: hidden;
    outline: none;
  }
  .big:focus {
    box-shadow:
      0 0 0 3px #fff,
      0 14px 40px rgba(0, 0, 0, 0.45);
  }
  .hd {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 10px;
    background: var(--c);
    color: #fff;
    padding: 7px 14px;
  }
  .hd b {
    font: 700 19px var(--font-display);
    letter-spacing: 0.05em;
  }
  .hd .time {
    margin-left: auto;
    font-variant-numeric: tabular-nums;
  }
  .pg {
    white-space: nowrap;
  }
  .hd .pg button {
    border: 1px solid rgba(255, 255, 255, 0.7);
    background: transparent;
    color: #fff;
    border-radius: 6px;
    width: 26px;
    height: 24px;
    line-height: 1;
  }
  .bd {
    padding: 8px 14px 0;
  }
  .who {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 12px;
  }
  .who b {
    font: 600 21px var(--font-mono);
  }
  .who span,
  .kv,
  .txt.none {
    color: var(--muted);
  }
  .txt {
    font-size: 18px;
    font-weight: 600;
    margin: 3px 0 5px;
    padding-left: 10px;
    border-left: 4px solid var(--c);
    overflow-wrap: anywhere;
  }
  .kv {
    font-size: 13px;
  }
  .kv b {
    color: var(--fg);
    font: 600 13px var(--font-mono);
  }
  .ended {
    color: var(--fg);
    font-weight: 600;
  }
  .ft {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    padding: 8px 14px 10px;
  }
  .emg button {
    cursor: pointer;
  }
  .ft button,
  .strip button {
    border: 1px solid var(--line);
    background: var(--surface-2);
    color: var(--fg);
    border-radius: 8px;
    padding: 6px 12px;
    font-weight: 600;
  }
  .ft button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .ft .p {
    background: var(--c);
    border-color: var(--c);
    color: #fff;
  }
  .sp,
  .grow {
    flex: 1;
  }
  .strip {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
    background: var(--surface);
    color: var(--fg);
    border: 2px solid var(--c);
    border-radius: 10px;
    padding: 6px 8px 6px 12px;
  }
  .strip b {
    font-family: var(--font-mono);
  }
  .strip .mark {
    color: var(--err);
  }
  .test .strip .mark {
    color: var(--warn);
  }
  .strip button {
    padding: 3px 10px;
  }
</style>
