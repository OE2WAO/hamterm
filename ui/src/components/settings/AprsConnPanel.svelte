<script lang="ts">
  // OPTIONEN → APRS → Konnektivität: NET (APRS-IS), Ports, Aufbewahren.
  import { onMount } from "svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { kindKey } from "../../lib/portStatus";
  import { fill, t } from "../../lib/i18n";
  import type { AprsSettings, Settings } from "../../lib/api";
  import { APRS_KEEP_HOURS, aprsDefaults, aprsOwnCall, netStatusText } from "../../lib/aprs";
  import { profileById } from "../../lib/ownCalls";
  import { aprsNet, changeSettings, loadAprsNet, settings } from "../../lib/stores";

  let aprs = $derived($settings?.aprs ?? aprsDefaults());
  let chosen = $derived(profileById($settings, aprs.profile));
  let ownCall = $derived(aprsOwnCall($settings));

  let error = $state("");
  function change(f: (a: AprsSettings) => AprsSettings): Promise<boolean> {
    error = "";
    return changeSettings((s: Settings) => ({ ...s, aprs: f(s.aprs ?? aprsDefaults()) }), { onError: (e) => (error = e) });
  }

  onMount(() => void loadAprsNet());

  // ---- NET (APRS-IS) ----
  let netStatus = $derived(netStatusText($aprsNet, $t, fill));
  let netError = $state(false);

  function netServers(f: (l: AprsSettings["net_servers"]) => AprsSettings["net_servers"]): void {
    void change((a) => ({ ...a, net_servers: f(a.net_servers) }));
  }
  function netSwitch(i: number, on: boolean): void {
    netServers((l) => l.map((x, k) => (k === i ? { ...x, enabled: on } : x)));
  }
  function netMove(i: number, d: -1 | 1): void {
    netServers((l) => {
      const j = i + d;
      if (j < 0 || j >= l.length) return l;
      const n = l.slice();
      [n[i], n[j]] = [n[j], n[i]];
      return n;
    });
  }
  function netRemove(i: number): void {
    netServers((l) => l.filter((_, k) => k !== i));
  }
  function netAddrChanged(i: number, el: HTMLInputElement): void {
    const v = el.value.trim();
    if (v === aprs.net_servers[i]?.addr) return;
    netServers((l) => l.map((x, k) => (k === i ? { ...x, addr: v } : x)));
  }
  let netNewEl: HTMLInputElement | undefined = $state();
  function netAdd(el: HTMLInputElement): void {
    const v = el.value.trim();
    if (!v) return;
    el.value = "";
    netServers((l) => [...l, { addr: v, enabled: true }]);
  }
  function netRadiusChanged(el: HTMLInputElement): void {
    const v = el.value.trim();
    const n = Number(v);
    netError = v === "" || !Number.isInteger(n) || n < 1 || n > 2000;
    if (netError) return;
    if (n !== aprs.net_radius_km) void change((a) => ({ ...a, net_radius_km: n }));
  }

  // ---- Ports ----
  let ports = $derived($settings?.ports ?? []);
  function togglePort(key: "rx_ports" | "tx_ports", id: number, on: boolean): void {
    void change((a) => {
      const rest = a[key].filter((x) => x !== id);
      return { ...a, [key]: on ? [...rest, id] : rest };
    });
  }
  /** Externe Modems können weder einzelne Frames empfangen noch senden. */
  const isModem = (p: (typeof ports)[number]): boolean => p.kind.type === "external_modem";
  let unassigned = $derived(
    ports.filter((p) => !isModem(p) && aprs.tx_ports.includes(p.id) && !(chosen?.profile.ports ?? []).includes(p.id)),
  );
  let modemSelected = $derived(ports.filter((p) => isModem(p) && (aprs.rx_ports.includes(p.id) || aprs.tx_ports.includes(p.id))));
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_aprs_conn")}</h2>
  <p>{$t("aps_conn_desc")}</p>
</div>

{#if $settings}
  {#if error}<p class="form-error sticky" role="alert" data-error="aprs">{error}</p>{/if}
  <section class="msec">
    <h3 class="sec-h">{$t("aps_net")}</h3>
    <SwitchRow id="aprs-net-on" title={$t("aps_net_switch")} sub={$t("aps_net_switch_sub")} checked={aprs.net_enabled} onchange={(v) => void change((a) => ({ ...a, net_enabled: v }))} />
    <p class="mhint netstatus" data-net-status class:ok={$aprsNet.state === "connected" && $aprsNet.verified} class:warn={$aprsNet.state === "waiting" || $aprsNet.state === "missing" || ($aprsNet.state === "connected" && !$aprsNet.verified)}>{netStatus}</p>
    <div class="field netlist">
      <span>{$t("aps_net_servers")}</span>
      {#each aprs.net_servers as s, i (i)}
        <div class="srv" class:off={!s.enabled}>
          <span class="ord">{i + 1}</span>
          <label class="switch" title={$t("aps_net_server_switch")}
            ><input type="checkbox" data-net-switch={i} aria-label={$t("aps_net_server_switch")} checked={s.enabled} onchange={(e) => netSwitch(i, e.currentTarget.checked)} /><span></span></label
          >
          <input class="url mono" type="text" spellcheck="false" autocomplete="off" data-net-addr={i} aria-label={$t("aps_net_server")} value={s.addr} onchange={(e) => netAddrChanged(i, e.currentTarget)} />
          <span class="ops">
            <button type="button" class="btn ghost sm" data-net-up={i} title={$t("aps_net_server_up")} aria-label={$t("aps_net_server_up")} disabled={i === 0} onclick={() => netMove(i, -1)}>↑</button>
            <button type="button" class="btn ghost sm" data-net-down={i} title={$t("aps_net_server_down")} aria-label={$t("aps_net_server_down")} disabled={i === aprs.net_servers.length - 1} onclick={() => netMove(i, 1)}>↓</button>
            <button type="button" class="btn ghost sm" data-net-remove={i} title={$t("aps_net_server_remove")} aria-label={$t("aps_net_server_remove")} onclick={() => netRemove(i)}>✕</button>
          </span>
        </div>
      {/each}
      <div class="newsrc">
        <input id="aprs-net-new" class="mono" type="text" spellcheck="false" autocomplete="off" aria-label={$t("aps_net_server_add")} placeholder={$t("aps_net_server_new")} bind:this={netNewEl} onchange={(e) => netAdd(e.currentTarget)} />
        <button type="button" class="btn" data-net-add onclick={() => netNewEl && netAdd(netNewEl)}>{$t("aps_net_add_btn")}</button>
      </div>
      <small>{$t("aps_net_server_hint")}</small>
    </div>
    <div class="form-grid">
      <label class="field"
        ><span>{$t("aps_net_radius")}</span><input id="aprs-net-radius" type="number" min="1" max="2000" step="1" value={aprs.net_radius_km} onchange={(e) => netRadiusChanged(e.currentTarget)} />{#if netError}<small class="bad" data-error="aprs-net-radius"
            >{$t("aps_net_radius_hint")}</small
          >{:else}<small>{$t("aps_net_radius_hint")}</small>{/if}</label
      >
      <label class="field"
        ><span>{$t("aps_net_filter")}</span><input
          id="aprs-net-filter"
          type="text"
          class="mono"
          spellcheck="false"
          autocomplete="off"
          placeholder="-t/t"
          maxlength="200"
          value={aprs.net_filter}
          onchange={(e) => void change((a) => ({ ...a, net_filter: e.currentTarget.value.trim() }))}
        /><small>{$t("aps_net_filter_hint")}</small></label
      >
    </div>
    <SwitchRow id="aprs-net-beacon" title={$t("aps_net_beacon")} sub={$t("aps_net_beacon_sub")} checked={aprs.net_beacon} onchange={(v) => void change((a) => ({ ...a, net_beacon: v }))} />
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("aps_ports")}</h3>
    {#if ports.length === 0}
      <p class="mhint">{$t("aps_no_ports")}</p>
    {:else}
      <table class="ports">
        <thead><tr><th>{$t("aps_col_port")}</th><th>{$t("aps_col_kind")}</th><th>{$t("aps_col_rx")}</th><th>{$t("aps_col_tx")}</th></tr></thead>
        <tbody>
          {#each ports as p (p.id)}
            <tr data-port-row={p.id}>
              <td>{p.name}</td>
              <td>{$t(`po_kind_${kindKey(p.kind.type)}`)}</td>
              <td><input type="checkbox" id={`aprs-rx-${p.id}`} disabled={isModem(p) && !aprs.rx_ports.includes(p.id)} aria-label={`${$t("aps_col_rx")} ${p.name}`} checked={aprs.rx_ports.includes(p.id)} onchange={(e) => togglePort("rx_ports", p.id, e.currentTarget.checked)} /></td>
              <td><input type="checkbox" id={`aprs-tx-${p.id}`} disabled={isModem(p) && !aprs.tx_ports.includes(p.id)} aria-label={`${$t("aps_col_tx")} ${p.name}`} checked={aprs.tx_ports.includes(p.id)} onchange={(e) => togglePort("tx_ports", p.id, e.currentTarget.checked)} /></td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#each modemSelected as p (p.id)}
        <p class="mhint warn" data-hint="aprs-port-modem">{fill($t("aps_port_modem"), { port: p.name })}</p>
      {/each}
      {#each unassigned as p (p.id)}
        <p class="mhint warn" data-hint="aprs-port-unassigned">{fill($t("aps_port_unassigned"), { port: p.name, call: ownCall || "–" })}</p>
      {/each}
    {/if}
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("aps_keep")}</h3>
    <div class="form-grid">
      <label class="field"
        ><span>{$t("aps_keep_label")}</span><select id="aprs-keep" value={String(aprs.keep_hours)} onchange={(e) => void change((a) => ({ ...a, keep_hours: Number(e.currentTarget.value) }))}
          >{#each APRS_KEEP_HOURS as h (h)}<option value={String(h)}>{h === 168 ? $t("aps_keep_7d") : fill($t("aps_keep_h"), { n: String(h) })}</option>{/each}</select
        ><small>{$t("aps_keep_hint")}</small></label
      >
    </div>
  </section>
{/if}

<style>
  .msec{margin-bottom:22px}
  /* Fehler des Speicherns bleibt beim Scrollen sichtbar. */
  .sticky{position:sticky; top:0; z-index:5; margin-bottom:12px; background:color-mix(in srgb, var(--err) 9%, var(--surface))}
  .sec-h{margin:0 0 8px; font-size:15px}
  small.bad{color:var(--err)}
  .netstatus{margin:8px 0}
  .netstatus.ok{color:var(--ok)}
  .netstatus.warn{color:var(--warn)}
  .netlist{max-width:820px; margin:8px 0 12px}
  .srv{display:grid; grid-template-columns:22px 40px minmax(0,1fr) auto; gap:8px; align-items:center; padding:5px 0; border-top:1px dashed var(--line-soft)}
  .srv.off .url, .srv.off .ord{opacity:.45}
  .ord{color:var(--faint); font-family:var(--font-mono); font-size:12px}
  .ops{display:flex; gap:4px}
  .newsrc{display:flex; gap:6px; margin-top:8px}
  .newsrc input{flex:1; min-width:0}
  .ports{width:100%; max-width:820px; border-collapse:collapse; font-size:12.5px}
  .ports th{text-align:left; color:var(--faint); font-weight:500; font-size:11px; text-transform:uppercase; letter-spacing:.06em; padding:4px 6px}
  .ports td{padding:6px; border-top:1px solid var(--line-soft)}
</style>
