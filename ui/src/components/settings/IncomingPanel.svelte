<script lang="ts">
  import SwitchRow from "./SwitchRow.svelte";
  import { t } from "../../lib/i18n";
  import { changeSettings, settings, settingsPanel } from "../../lib/stores";
  import type { AcceptMode } from "../../lib/api";

  const OPTIONEN: { v: AcceptMode; title: string; sub: string }[] = [
    { v: "all", title: "in_all", sub: "in_all_sub" },
    { v: "known", title: "in_known", sub: "in_known_sub" },
    { v: "none", title: "in_none", sub: "in_none_sub" },
  ];

  function waehlen(v: AcceptMode): void {
    void changeSettings((s) => ({ ...s, incoming: { ...s.incoming, accept: v } }));
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_incoming")}</h2>
  <p>{$t("in_desc")}</p>
</div>

{#if $settings}
  <div class="card" role="radiogroup" aria-label={$t("in_accept")}>
    <h3>{$t("in_accept")}</h3>
    {#each OPTIONEN as o (o.v)}
      <label class="setrow">
        <input
          type="radio"
          name="in-accept"
          value={o.v}
          checked={$settings.incoming.accept === o.v}
          onchange={() => waehlen(o.v)}
        />
        <span class="lbl">
          <b>{$t(o.title)}</b>
          <small>{$t(o.sub)}</small>
        </span>
      </label>
    {/each}
  </div>
  <p class="note" data-testid="in-reach-moved">
    {$t("in_reach_moved")}
    <button type="button" class="linkbtn" data-goto-station onclick={() => settingsPanel.set("station")}
      >{$t("set_station")}</button
    >
  </p>
  <div class="card">
    <SwitchRow
      id="in-focus"
      title={$t("in_focus")}
      sub={$t("in_focus_sub")}
      checked={$settings.incoming.focus_tab}
      onchange={(v) => void changeSettings((s) => ({ ...s, incoming: { ...s.incoming, focus_tab: v } }))}
    />
  </div>
  <p class="note">
    {$t("in_texts_hint")}
    <button type="button" class="linkbtn" data-goto-texts onclick={() => settingsPanel.set("texts")}
      >{$t("set_texts")}</button
    >
  </p>
{/if}
