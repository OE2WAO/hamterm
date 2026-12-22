<script lang="ts">
  // Bakenleiste unter der Karte: Zustand der automatischen Bake, Jetzt senden, Pause/Fortsetzen.
  import { aprsBeaconNow, aprsBeaconPause } from "../../lib/api";
  import { aprsBeacon, durText, netStatusText } from "../../lib/aprs";
  import { dateStyle, fmtTime } from "../../lib/datetime";
  import { fill, lang, t } from "../../lib/i18n";
  import { aprsNet, clock, settings } from "../../lib/stores";

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  let error = $state("");
  let b = $derived($aprsBeacon);
  let canNow = $derived(b.state === "running" || b.state === "paused");
  const portName = (id: number) => $settings?.ports.find((p) => p.id === id)?.name || `#${id}`;

  let parts = $derived.by((): string[] => {
    if (b.state !== "running") return [];
    const l = [$t("aprs_bc_auto"), fill($t("aprs_bc_every"), { n: String(b.every_min) })];
    if (b.last_ms !== null) l.push(fill($t("aprs_bc_last"), { time: fmtTime(b.last_ms, stil) }));
    l.push(fill($t("aprs_bc_next"), { time: fmtTime(b.next_ms, stil) }));
    if (b.ports.length) l.push(fill($t("aprs_bc_port"), { ports: b.ports.map(portName).join(", ") }));
    const path = $settings?.aprs?.path?.trim();
    if (path) l.push(path);
    return l;
  });

  let netOn = $derived(!!$settings?.aprs?.net_enabled);
  let netText = $derived.by(() => {
    const n = $aprsNet;
    const base = netStatusText(n, $t, fill);
    // Verbindungsdauer; die grobe Uhr tickt alle 15 s.
    if (n.state !== "connected" || !n.since_ms) return base;
    return `${base} ${fill($t("aprs_net_since"), { dur: durText(Math.max($clock, Date.now()) - n.since_ms) })}`;
  });
  let missing = $derived(b.state === "missing" ? b.what.map((w) => $t(`aprs_bc_what_${w}`)).join(", ") : "");

  async function now(): Promise<void> {
    error = "";
    try {
      await aprsBeaconNow();
    } catch (e) {
      error = String(e);
    }
  }

  function pause(paused: boolean): void {
    error = "";
    void aprsBeaconPause(paused).catch((e) => (error = String(e)));
  }
</script>

<div class="beacon" class:on={b.state === "running"} data-slot="aprs-beacon" data-testid="aprs-beacon-bar" data-state={b.state}>
  <span class="dot"></span>
  <span class="txt">
    {#if b.state === "off"}
      {$t("aprs_bc_off")}
    {:else if b.state === "missing"}
      {fill($t("aprs_bc_missing"), { what: missing })}
    {:else if b.state === "paused"}
      {$t("aprs_bc_paused")}
    {:else}
      {$t("aprs_bc_beacon")} <b>{b.from}</b> · {parts.join(" · ")}
    {/if}
    {#if netOn}<span data-testid="aprs-beacon-net"> · {netText}</span>{/if}
    {#if error}<span class="err" role="alert"> · {error}</span>{/if}
  </span>
  <button class="btn" type="button" data-testid="aprs-beacon-now" disabled={!canNow} onclick={now}>{$t("aprs_bc_now")}</button>
  {#if b.state === "paused"}
    <button class="btn" type="button" data-testid="aprs-beacon-pause" onclick={() => pause(false)}>{$t("aprs_msg_resume")}</button>
  {:else}
    <button class="btn" type="button" data-testid="aprs-beacon-pause" disabled={b.state !== "running"} onclick={() => pause(true)}
      >{$t("aprs_bc_pause")}</button
    >
  {/if}
</div>

<style>
  .beacon {
    grid-column: 1 / -1;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border-top: 1px solid var(--line);
    background: var(--surface-2);
    font-size: 12.5px;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--faint);
    flex: none;
  }
  .on .dot {
    background: var(--ok);
  }
  .txt {
    flex: 1;
    min-width: 0;
    color: var(--muted);
  }
  .txt b {
    color: var(--fg);
    font-family: var(--font-mono);
  }
  .err {
    color: var(--err);
  }
</style>
