<script lang="ts">
  import { t } from "../lib/i18n";
  import { capturing, connectedCount, frameCount, lastError, ports, settings } from "../lib/stores";
  import { portDetail, portLabel, portOn, portReconnecting } from "../lib/portStatus";
  import { engineText } from "../lib/engineText";

  let liste = $derived($settings?.ports ?? []);
</script>

<footer class="statusbar">
  {#each liste as p (p.id)}
    {@const status = portOn(p) ? $ports[p.id] : "Off"}
    {#if status === "Up"}
      <span class="ok">● {p.name}</span>
    {:else if status === "Off"}
      <span class="off">● {p.name}: {$t("port_off")}</span>
    {:else if status}
      <span class={portReconnecting(status) ? "warn" : "err"} title={portDetail(status, $t)}>● {p.name}: {portLabel(status, $t)}</span>
    {:else}
      <span>● {p.name}</span>
    {/if}
  {:else}
    <span>● {$t("port_none")}</span>
  {/each}
  <span>TX <b>{$frameCount.tx}</b> · RX <b>{$frameCount.rx}</b> {$t("status_frames")}</span>
  <span
    ><b>{$connectedCount}</b>
    {$connectedCount === 1 ? $t("status_connections_one") : $t("status_connections_many")}</span
  >
  {#if $capturing}<span class="err">● {$t("status_capture")}</span>{/if}
  {#if $lastError}{@const fehler = engineText($lastError, $t)}<span class="err" title={fehler}>{fehler}</span>{/if}
</footer>
