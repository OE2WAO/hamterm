<script lang="ts">
  // Schlüssel der Gegenstelle direkt aus dem Terminal prüfen und bestätigen
  // (Prüfcode über einen anderen Weg vergleichen). Strittige Schlüssel
  // entscheidet der Warnungsdialog (KeyWarningDialog).
  import { errText } from "../lib/engineText";
  import Icon from "./Icon.svelte";
  import { t, fill } from "../lib/i18n";
  import { setPeerKeyStatus } from "../lib/api";
  import { sessions, stationFocus, view, type Session } from "../lib/stores";

  let { session, onclose }: { session: Session; onclose: () => void } = $props();

  // Immer den aktuellen Stand aus dem Store (Vertrauen ändert sich nach „Bestätigen“).
  let live = $derived($sessions.find((s) => s.id === session.id) ?? session);
  let sec = $derived(live.hamterm?.security ?? null);
  let gruppen = $derived((sec?.check_code ?? "").split(/\s+/).filter(Boolean));
  let codeOk = $derived(gruppen.length === 8);
  let teil1 = $derived(gruppen.slice(0, 4).join(" "));
  let teil2 = $derived(gruppen.slice(4).join(" "));
  let fehler = $state("");
  let laeuft = $state(false);

  async function bestaetigen(): Promise<void> {
    if (!sec || laeuft) return;
    laeuft = true;
    fehler = "";
    try {
      await setPeerKeyStatus(sec.peer_call, sec.peer_pubkey, "confirm");
      onclose();
    } catch (e) {
      fehler = fill($t("kw_failed"), { error: errText(e) });
    } finally {
      laeuft = false;
    }
  }

  function stationen(): void {
    if (sec) stationFocus.set({ call: sec.peer_call });
    view.set("stations");
    onclose();
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="kc-titel" tabindex="-1" data-testid="kc-dialog" onkeydown={taste}>
  <div class="dialog kc">
    <header>
      <h2 id="kc-titel"><Icon name={sec?.trust === "confirmed" ? "shield-check" : "shield"} />{$t("kc_title")}</h2>
    </header>
    {#if sec}
      <dl class="kv">
        <dt>{$t("kc_station")}</dt><dd>{sec.peer_call}</dd>
        <dt>{$t("info_sec_fp")}</dt><dd class="mono" data-testid="kc-fp">{sec.peer_fingerprint}</dd>
        <dt>{$t("info_sec_signature")}</dt><dd data-testid="kc-trust" class="kc-{sec.trust}">{$t(`info_sec_sig_${sec.trust}`)}</dd>
      </dl>
      <div class="kc-code">
        {#if codeOk}
          <p>{$t("kw_code_hint")}</p>
          <div class="mono"><span>{$t("kw_code_part1")}</span> <b data-testid="kc-code-1">{teil1}</b></div>
          <div class="mono"><span>{$t("kw_code_part2")}</span> <b data-testid="kc-code-2">{teil2}</b></div>
        {:else}
          <p data-testid="kc-code-missing">{$t("kw_code_missing")}</p>
        {/if}
      </div>
      {#if sec.trust === "confirmed"}<p class="note" data-testid="kc-done">{$t("kc_confirmed_note")}</p>{/if}
      {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
      <footer class="kc-actions">
        <button type="button" class="btn ghost" data-testid="kc-stations" onclick={stationen}>{$t("kc_stations")}</button>
        {#if sec.trust === "unconfirmed"}
          <button type="button" class="btn ghost" data-testid="kc-later" onclick={onclose}>{$t("kw_later")}</button>
          <button type="button" class="btn primary" data-testid="kc-confirm" disabled={laeuft || !codeOk} onclick={() => void bestaetigen()}>{$t("kw_match")}</button>
        {:else}
          <button type="button" class="btn" data-testid="kc-close" onclick={onclose}>{$t("close")}</button>
        {/if}
      </footer>
    {:else}
      <p class="note">{$t("kc_none")}</p>
      <footer class="kc-actions"><button type="button" class="btn" onclick={onclose}>{$t("close")}</button></footer>
    {/if}
  </div>
</div>

<style>
  .kc { max-width: 480px; }
  .kc-code { margin: 12px 0; padding: 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--surface-2); display: grid; gap: 6px; }
  .kc-code p { margin: 0; font-size: 12.5px; color: var(--muted); }
  .kc-confirmed { color: var(--ok); }
  .kc-unconfirmed { color: var(--warn); }
  .kc-disputed { color: var(--err); }
  .kc-actions { display: flex; flex-wrap: wrap; gap: 8px; justify-content: flex-end; margin-top: 14px; }
</style>
