<script lang="ts">
  // Karte „Updates“ in „Über hamterm“: Stand, Neuerungen, Prüfen auf Wunsch, Schalter.
  import Icon from "../Icon.svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { fill, lang, t } from "../../lib/i18n";
  import { dateStyle, fmtDateTime } from "../../lib/datetime";
  import { errText } from "../../lib/engineText";
  import { openUrl } from "../../lib/api";
  import { lastError, settings } from "../../lib/stores";
  import { checkNow, noteBlocks, setUpdates, skipVersion, updatesOn, updateStatus } from "../../lib/update";
  import { appVersion } from "../../lib/version";

  const FEHLER = ["upd_err_offline", "upd_err_answer"];
  let prueft = $state(false);
  let fehler = $state("");
  let neu = $derived($updateStatus?.newer ?? null);
  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));

  async function pruefen(): Promise<void> {
    prueft = true;
    fehler = "";
    try {
      await checkNow();
    } catch (e) {
      const k = String(e);
      fehler = FEHLER.includes(k) ? k : FEHLER[0];
    } finally {
      prueft = false;
    }
  }
  const melden = (p: Promise<unknown>) => void p.catch((e) => lastError.set(errText(e)));
</script>

<div class="card" data-testid="updates">
  <h3><Icon name="sync" small />{$t("upd_title")}</h3>
  {#if neu}
    <p data-testid="update-new"><b>{fill($t("upd_available"), { version: neu.version })}</b> {fill($t("upd_yours"), { version: $appVersion })}</p>
    {#if neu.notes}
      <div class="update-notes" data-testid="update-notes">
        {#each noteBlocks(neu.notes) as b, i (i)}
          <p class={b.kind}>{#each b.parts as p, j (j)}{#if p.bold}<b>{p.text}</b>{:else}{p.text}{/if}{/each}</p>
        {/each}
      </div>
    {/if}
  {:else if $updateStatus?.last_ok_ms}
    <p data-testid="update-current">{$t("upd_current")}</p>
  {/if}
  <p class="update-last">
    {$updateStatus?.last_ok_ms ? fill($t("upd_last"), { time: fmtDateTime($updateStatus.last_ok_ms, stil) }) : $t("upd_never")}
  </p>
  {#if fehler}<p class="form-error" role="alert">{$t(fehler)}</p>{/if}
  <div class="update-btns">
    {#if neu}
      {@const r = neu}
      <button type="button" class="btn primary" data-action="update-open" onclick={() => melden(openUrl(r.url))}>{$t("upd_open")}</button>
      <button type="button" class="btn" data-action="update-skip" onclick={() => melden(skipVersion($updateStatus?.skipped ? null : r.version))}
        >{$t($updateStatus?.skipped ? "upd_unskip" : "upd_skip")}</button
      >
    {/if}
    <button type="button" class="btn" data-action="update-check" disabled={prueft} onclick={() => void pruefen()}>{$t(prueft ? "upd_checking" : "upd_check")}</button>
  </div>
  <SwitchRow
    id="upd-auto"
    title={$t("upd_auto")}
    sub={$t("upd_auto_sub")}
    checked={updatesOn($settings)}
    disabled={!$settings}
    onchange={(v) => melden(setUpdates(v))}
  />
</div>
