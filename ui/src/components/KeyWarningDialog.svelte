<script lang="ts">
  import { errText } from "../lib/engineText";
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import { t, fill } from "../lib/i18n";
  import { peerKeys, setPeerKeyStatus, type PeerKey, type PeerKeyAction } from "../lib/api";
  import { type Session } from "../lib/stores";

  let { session, onclose }: { session: Session; onclose: () => void } = $props();

  let sec = $derived(session.hamterm?.security ?? null);
  let liste = $state<PeerKey[]>([]);
  let fehler = $state("");
  let pruefen = $state(false);
  let laeuft = $state(false);

  // Der neue Schlüssel ist der der aktuellen Verbindung; „alte“ sind die übrigen nicht ersetzten.
  let neu = $derived(liste.find((k) => k.pubkey === sec?.peer_pubkey) ?? null);
  let alte = $derived(liste.filter((k) => k.pubkey !== neu?.pubkey && k.status !== "replaced"));
  // Prüfcode: 8 Gruppen zu 4 Ziffern, je Schlüssel ein Teil (je vier Gruppen).
  let gruppen = $derived((sec?.check_code ?? "").split(/\s+/).filter(Boolean));
  // Bestätigen nur mit vollständigem Prüfcode (8 Gruppen).
  let codeOk = $derived(gruppen.length === 8);
  let teil1 = $derived(gruppen.slice(0, 4).join(" "));
  let teil2 = $derived(gruppen.slice(4).join(" "));

  onMount(() => {
    if (!sec) return;
    peerKeys(sec.peer_call)
      .then((l) => (liste = l))
      .catch((e) => (fehler = fill($t("kw_failed"), { error: errText(e) })));
  });

  async function aktion(a: PeerKeyAction): Promise<void> {
    if (!sec || !neu || laeuft) return;
    laeuft = true;
    fehler = "";
    try {
      await setPeerKeyStatus(sec.peer_call, neu.pubkey, a);
      onclose();
    } catch (e) {
      fehler = fill($t("kw_failed"), { error: errText(e) });
      laeuft = false;
    }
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
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="kw-titel" tabindex="-1" data-testid="kw-dialog" onkeydown={taste}>
  <div class="dialog kw">
    <header>
      <h2 id="kw-titel"><Icon name="info" />{$t("kw_title")}</h2>
    </header>
    {#if sec}
      <p class="kw-q" data-testid="kw-question">{fill($t("kw_question"), { call: sec.peer_call })}</p>
      <p class="kw-hint">{$t("kw_hint")}</p>
      <dl class="kv">
        <dt>{$t("kw_old")}</dt>
        <dd data-testid="kw-old">{alte.length ? alte.map((k) => k.fingerprint).join(" · ") : $t("value_none")}</dd>
        <dt>{$t("kw_new")}</dt>
        <dd data-testid="kw-new">{sec.peer_fingerprint}</dd>
      </dl>
      {#if pruefen}
        <div class="kw-code" data-testid="kw-code">
          {#if codeOk}
            <p>{$t("kw_code_hint")}</p>
            <div class="mono"><span>{$t("kw_code_part1")}</span> <b data-testid="kw-code-1">{teil1}</b></div>
            <div class="mono"><span>{$t("kw_code_part2")}</span> <b data-testid="kw-code-2">{teil2}</b></div>
          {:else}
            <p data-testid="kw-code-missing">{$t("kw_code_missing")}</p>
          {/if}
          <button type="button" class="btn primary sm" data-testid="kw-match" disabled={laeuft || !neu || !codeOk} onclick={() => aktion("confirm")}>{$t("kw_match")}</button>
        </div>
      {/if}
      {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
      <footer class="kw-actions">
        <button type="button" class="btn" data-testid="kw-compare" aria-pressed={pruefen} onclick={() => (pruefen = !pruefen)}>{$t("kw_compare")}</button>
        <button type="button" class="btn" data-testid="kw-add" disabled={laeuft || !neu} onclick={() => aktion("add_also")}>{$t("kw_add")}</button>
        <button type="button" class="btn danger" data-testid="kw-replace" disabled={laeuft || !neu} onclick={() => aktion("replace")}>{$t("kw_replace")}</button>
        <button type="button" class="btn ghost" data-testid="kw-later" onclick={onclose}>{$t("kw_later")}</button>
      </footer>
    {/if}
  </div>
</div>

<style>
  .kw { max-width: 520px; }
  .kw-q { font-weight: 600; color: var(--err); margin: 8px 0 4px; }
  .kw-hint { color: var(--muted); font-size: 12.5px; margin: 0 0 10px; }
  .kw-code { margin: 12px 0; padding: 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--surface-2); display: grid; gap: 6px; }
  .kw-code p { margin: 0; font-size: 12.5px; color: var(--muted); }
  .kw-actions { display: flex; flex-wrap: wrap; gap: 8px; justify-content: flex-end; margin-top: 14px; }
</style>
