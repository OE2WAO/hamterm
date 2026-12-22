<script lang="ts">
  import Monitor from "./Monitor.svelte";
  import { t } from "../lib/i18n";
  import Icon from "./Icon.svelte";
  import TraceView from "./TraceView.svelte";
  import { closeTrace, monitorTab, traces } from "../lib/trace";
  import { sessions, target } from "../lib/stores";

  let aktiv = $derived($sessions.filter((s) => s.state !== "Disconnected"));
</script>

<section class="view v-monitor">
  <div class="mon-main">
    {#if $traces.length > 0}
      <div class="tabs" role="tablist">
        <div class="tab" class:active={$monitorTab === null}>
          <button type="button" class="tab-main" role="tab" aria-selected={$monitorTab === null} onclick={() => monitorTab.set(null)}>{$t("trace_tab_monitor")}</button>
        </div>
        {#each $traces as tr (tr.id)}
          <div class="tab" class:active={$monitorTab === tr.id} data-id={tr.id}>
            <button type="button" class="tab-main" role="tab" aria-selected={$monitorTab === tr.id} onclick={() => monitorTab.set(tr.id)}>
              <span class="tab-call">TRACE {tr.a} ↔ {tr.b}</span>
            </button>
            <button type="button" class="tab-x" title={$t("trace_close")} aria-label={$t("trace_close")} onclick={() => void closeTrace(tr.id)}>
              <Icon name="x" small />
            </button>
          </div>
        {/each}
      </div>
    {/if}
    <!-- Monitor bleibt eingehängt (Scrollstand, Pause), bei gewählter Spur nur verborgen. -->
    <div class="mon-pane" hidden={$monitorTab !== null}><Monitor mode="full" /></div>
    {#each $traces as tr (tr.id)}
      {#if $monitorTab === tr.id}<TraceView trace={tr} />{/if}
    {/each}
  </div>
  <aside class="linkstate">
    <div class="eyebrow">{$t("mon_linkstate")}</div>
    {#each aktiv as s (s.id)}
      <div class="ls-card">
        <header>
          <span class="dot" class:on={s.state === "Connected"} class:conn={s.state !== "Connected"}></span>{target(s)}
          <span class="chip" style="margin-left:auto">{$t(`state_${s.state}`)}</span>
        </header>
        <dl class="kv">
          <dt>{$t("info_frames")}</dt><dd>{s.stats ? `${s.stats.tx_frames} / ${s.stats.rx_frames}` : $t("value_none")}</dd>
          <dt>{$t("info_retries")}</dt><dd>{s.stats ? s.stats.retries : $t("value_none")}</dd>
          <dt>{$t("info_rtt")}</dt><dd>{s.stats?.rtt_ms != null ? `${s.stats.rtt_ms} ms` : $t("value_none")}</dd>
        </dl>
      </div>
    {:else}
      <p class="note">{$t("mon_no_links")}</p>
    {/each}
    <p class="note">{$t("mon_linkstate_note")}</p>
  </aside>
</section>
