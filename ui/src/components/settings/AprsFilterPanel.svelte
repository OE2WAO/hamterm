<script lang="ts">
  // OPTIONEN → APRS → Filter: Absender, von denen nichts angezeigt wird.
  import { fill, t } from "../../lib/i18n";
  import type { AprsSettings, Settings } from "../../lib/api";
  import { aprsDefaults, parseIgnored } from "../../lib/aprs";
  import { changeSettings, settings } from "../../lib/stores";

  let ignored = $derived($settings?.aprs?.ignored ?? []);

  let error = $state("");
  let bad = $state("");
  let draft = $state("");

  function change(f: (l: string[]) => string[]): Promise<boolean> {
    error = "";
    const next = (a: AprsSettings): AprsSettings => ({ ...a, ignored: f(a.ignored ?? []) });
    return changeSettings((s: Settings) => ({ ...s, aprs: next(s.aprs ?? aprsDefaults()) }), { onError: (e) => (error = e) });
  }

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const p = parseIgnored(draft);
    bad = p.bad;
    if (bad || !p.calls.length) return;
    if (await change((l) => [...new Set([...l, ...p.calls])].sort())) draft = "";
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_aprs_filter")}</h2>
  <p>{$t("aps_filter_desc")}</p>
</div>

{#if $settings}
  {#if error}<p class="form-error" role="alert" data-error="aprs">{error}</p>{/if}
  <section class="msec">
    <h3 class="sec-h">{$t("aps_ign")}</h3>
    <p class="mhint">{$t("aps_ign_sub")}</p>
    <form class="new" onsubmit={add}>
      <input
        id="aprs-ign-new"
        class="mono"
        type="text"
        spellcheck="false"
        autocomplete="off"
        aria-label={$t("aps_ign_call")}
        placeholder={$t("aps_ign_call")}
        bind:value={draft}
        oninput={() => (bad = "")}
      />
      <button type="submit" class="btn" data-ign-add disabled={!draft.trim()}>{$t("aps_net_add_btn")}</button>
    </form>
    {#if bad}<small class="bad" role="alert" data-error="aprs-ign">{fill($t("aps_ign_bad"), { call: bad })}</small>{:else}<small>{$t("aps_ign_hint")}</small>{/if}
    <ul class="list">
      {#each ignored as c (c)}
        <li data-ign={c}>
          <span class="mono">{c}</span>
          <button
            type="button"
            class="btn ghost sm"
            title={fill($t("aps_ign_remove"), { call: c })}
            aria-label={fill($t("aps_ign_remove"), { call: c })}
            onclick={() => void change((l) => l.filter((x) => x !== c))}>✕</button
          >
        </li>
      {:else}<li class="none">{$t("aps_ign_none")}</li>{/each}
    </ul>
    <p class="mhint warn" data-hint="aprs-ign-emergency">{$t("aps_ign_emergency")}</p>
  </section>
{/if}

<style>
  .msec{margin-bottom:22px; max-width:560px}
  .sec-h{margin:0 0 8px; font-size:15px}
  .new{display:flex; gap:6px; margin:10px 0 4px}
  .new input{flex:1; min-width:0; text-transform:uppercase}
  .new input::placeholder{text-transform:none}
  small{color:var(--muted)}
  small.bad{color:var(--err)}
  .list{list-style:none; margin:12px 0; padding:0}
  .list li{display:flex; align-items:center; justify-content:space-between; padding:5px 0; border-top:1px dashed var(--line-soft)}
  .list .none{color:var(--muted); font-size:12.5px}
</style>
