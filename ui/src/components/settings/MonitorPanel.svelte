<script lang="ts">
  import SwitchRow from "./SwitchRow.svelte";
  import { t } from "../../lib/i18n";
  import { changeSettings, settings } from "../../lib/stores";
  import type { MonitorFormat, MonitorSwitch } from "../../lib/api";
  import { MONITOR_LINES } from "../../lib/monitorFilter";

  const ZEILEN: { k: MonitorSwitch; title: string; sub?: string }[] = [
    { k: "time", title: "mo_time" },
    { k: "port", title: "mo_port", sub: "mo_port_sub" },
    { k: "hex", title: "mo_hex", sub: "mo_hex_sub" },
    { k: "info", title: "mo_info", sub: "mo_info_sub" },
    { k: "ui", title: "mo_ui", sub: "mo_ui_sub" },
    { k: "status", title: "mo_status", sub: "mo_status_sub" },
    { k: "debug", title: "mo_debug", sub: "mo_debug_sub" },
  ];

  function schalten(k: MonitorSwitch, v: boolean): void {
    void changeSettings((s) => ({ ...s, monitor: { ...s.monitor, [k]: v } }));
  }

  function format(v: string): void {
    void changeSettings((s) => ({ ...s, monitor: { ...s.monitor, format: v as MonitorFormat } }));
  }

  function zeilen(v: string): void {
    void changeSettings((s) => ({ ...s, monitor: { ...s.monitor, lines: Number(v) } }));
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_monitor")}</h2>
  <p>{$t("mo_desc")}</p>
</div>

{#if $settings}
  <div class="card">
    {#each ZEILEN as z (z.k)}
      <SwitchRow
        id={"m-" + z.k}
        title={$t(z.title)}
        sub={z.sub ? $t(z.sub) : ""}
        checked={$settings.monitor[z.k] ?? true}
        onchange={(v) => schalten(z.k, v)}
      />
    {/each}
  </div>
  <div class="card">
    <div class="form-grid">
      <label class="field"
        ><span>{$t("mo_format")}</span><select
          id="m-format"
          value={$settings.monitor.format ?? "hamterm"}
          onchange={(e) => format(e.currentTarget.value)}
          ><option value="hamterm">{$t("mon_fmt_hamterm")}</option><option value="tnc">{$t("mon_fmt_tnc")}</option></select
        ><small class="note">{$t("mo_format_sub")}</small></label
      >
      <label class="field"
        ><span>{$t("mo_lines")}</span><select
          id="m-lines"
          value={String($settings.monitor.lines ?? 500)}
          onchange={(e) => zeilen(e.currentTarget.value)}
          >{#each MONITOR_LINES as n (n)}<option value={String(n)}>{n}</option>{/each}</select
        ><small class="note">{$t("mo_lines_sub")}</small></label
      >
    </div>
  </div>
{/if}
