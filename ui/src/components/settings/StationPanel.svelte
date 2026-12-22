<script lang="ts">
  // Optionen → Station: Liste der eigenen Rufzeichen mit ihren SSID-Unterkonfigurationen;
  // „Bearbeiten“/„Rufzeichen hinzufügen“ öffnet das Formular darunter (Muster Ports-Seite).
  // Darunter die Schalter, die für alle Rufzeichen gelten.
  import { onDestroy } from "svelte";
  import { get } from "svelte/store";
  import SwitchRow from "./SwitchRow.svelte";
  import CallForm from "./CallForm.svelte";
  import CallImportDialog, { importReport } from "./CallImportDialog.svelte";
  import Icon from "../Icon.svelte";
  import { t, fill } from "../../lib/i18n";
  import { changeSettings, settings } from "../../lib/stores";
  import { appVersion } from "../../lib/version";
  import { defaultProfile, poolText } from "../../lib/ownCalls";
  import type { PortSettings } from "../../lib/api";

  /** Offenes Formular: `call` null = neues Rufzeichen; `key` erzwingt ein frisches Formular. */
  let offen = $state<{ key: number; call: string | null } | null>(
    (get(settings)?.calls ?? []).length === 0 ? { key: 0, call: null } : null,
  );

  // Seite verlassen: das Import-Ergebnis ist gelesen.
  onDestroy(() => importReport.set(null));

  /** Ungespeicherte Änderungen im offenen Formular. */
  let formDirty = $state(false);

  // Ohne gespeichertes Rufzeichen (erster Start) steht oben ein Hinweis.
  let ohneRufzeichen = $derived(($settings?.calls ?? []).length === 0);
  let standardId = $derived(defaultProfile($settings)?.profile.id);

  function oeffnen(call: string | null): void {
    formDirty = false;
    offen = { key: (offen?.key ?? 0) + 1, call };
  }

  /** Formular schließen (z. B. nach einem Import: der Entwurf wäre veraltet). */
  function schliessen(): void {
    offen = null;
    formDirty = false;
  }

  function portNamen(ids: number[], ports: PortSettings[]): string {
    const namen = ports.filter((p) => ids.includes(p.id)).map((p) => p.name);
    return namen.length ? namen.join(", ") : $t("st_no_ports");
  }

  function angaben(name: string, locator: string): string {
    return [name.trim(), locator.trim()].filter(Boolean).join(" · ");
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_station")}</h2>
  <p>{$t("st_desc")}</p>
</div>

{#if ohneRufzeichen}
  <p class="note" role="status" style="max-width:820px">{$t("st_first_hint")}</p>
{/if}

{#if $settings && ohneRufzeichen}
  <!-- Erster Start: ein Rufzeichen aus einer Datei übernehmen statt eintragen. -->
  <!-- Ein angefangener Entwurf sperrt hier nicht: es wird nichts ersetzt, das Formular schließt danach. -->
  <section class="card" aria-label={$t("cm_import")}>
    <CallImportDialog unsaved={false} onports={oeffnen} onimported={schliessen} />
  </section>
{/if}

{#if $settings && !ohneRufzeichen}
  <section class="card call-list" aria-labelledby="cl-h">
    <h3 id="cl-h">{$t("st_calls")}</h3>
    {#each $settings.calls as c (c.call)}
      <div class="call-row" data-call-row={c.call}>
        <b class="mono">{c.call}</b>
        <span class="call-info">{angaben(c.name, c.locator)}</span>
        <button type="button" class="btn sm" data-edit-call={c.call} onclick={() => oeffnen(c.call)}>{$t("po_edit")}</button>
        {#each c.profiles as p (p.id)}
          <div class="profile-row" data-profile-row={p.id} data-default={p.id === standardId ? "" : undefined}>
            <span class="star" title={p.id === standardId ? $t("st_is_default") : undefined}>{p.id === standardId ? "★" : ""}</span>
            <span class="mono">{poolText(p.ssids)}</span>
            <span>{p.label}</span>
            <span class="muted">{$t("st_ports")}: {portNamen(p.ports, $settings.ports)}</span>
          </div>
        {/each}
      </div>
    {/each}
    <div class="actions">
      <button type="button" class="btn sm" data-add-call onclick={() => oeffnen(null)}><Icon name="plus" small />{$t("st_add_call")}</button>
    </div>
    <CallImportDialog unsaved={formDirty} onports={oeffnen} onimported={schliessen} />
  </section>
{/if}

{#if offen}
  {#key offen.key}
    <CallForm call={offen.call} cancelable={!ohneRufzeichen} bind:dirty={formDirty} onclose={schliessen} />
  {/key}
{/if}

{#if $settings}
  <section class="card" aria-labelledby="fa-h">
    <h3 id="fa-h">{$t("st_for_all")}</h3>
    <SwitchRow
      id="s-auto"
      title={$t("st_auto")}
      sub={$t("st_auto_sub")}
      checked={$settings.station.auto_ssid}
      onchange={(v) => changeSettings((s) => ({ ...s, station: { ...s.station, auto_ssid: v } }))}
    />
    <SwitchRow
      id="s-remote"
      title={$t("st_remote")}
      sub={$t("st_remote_sub")}
      checked={$settings.station.remote_commands ?? true}
      onchange={(v) => changeSettings((s) => ({ ...s, station: { ...s.station, remote_commands: v } }))}
    />
    <SwitchRow
      id="s-sid"
      title={$t("st_sid")}
      sub={fill($t("st_sid_sub"), { sid: `[hamterm-${$appVersion}]` })}
      checked={true}
      disabled={true}
      onchange={() => {}}
    />
  </section>
{/if}
