<script lang="ts">
  import SwitchRow from "./SwitchRow.svelte";
  import { t } from "../../lib/i18n";
  import { changeSettings, settings } from "../../lib/stores";
  import type { NotifySettings } from "../../lib/api";
  import { ton } from "../../lib/notify";

  const ZEILEN: { k: keyof NotifySettings; title: string; sub: string }[] = [
    { k: "flash", title: "no_flash", sub: "no_flash_sub" },
    { k: "toast", title: "no_toast", sub: "no_toast_sub" },
    { k: "badge", title: "no_badge", sub: "no_badge_sub" },
    { k: "sound", title: "no_sound", sub: "no_sound_sub" },
  ];

  function schalten(k: keyof NotifySettings, v: boolean): void {
    void changeSettings((s) => ({ ...s, notify: { ...s.notify, [k]: v } }));
    // Beim Einschalten einmal vorspielen.
    if (k === "sound" && v) ton();
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_notify")}</h2>
  <p>{$t("no_desc")}</p>
</div>

{#if $settings}
  <div class="card">
    {#each ZEILEN as z (z.k)}
      <SwitchRow
        id={"n-" + z.k}
        title={$t(z.title)}
        sub={$t(z.sub)}
        checked={$settings.notify[z.k]}
        onchange={(v) => schalten(z.k, v)}
      />
    {/each}
  </div>
{/if}
