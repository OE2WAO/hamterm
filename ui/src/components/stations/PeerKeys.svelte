<script lang="ts">
  // Liste der gespeicherten Schlüssel einer Gegenstelle (Vertrauensspeicher, Phase 5c).
  import { errText } from "../../lib/engineText";
  import { untrack } from "svelte";
  import { t, fill, lang } from "../../lib/i18n";
  import { peerKeys, removePeerKey, setPeerKeyStatus, type PeerKey, type PeerKeyAction } from "../../lib/api";
  import { dateStyle, fmtDateTime } from "../../lib/datetime";
  import { settings } from "../../lib/stores";

  let { call }: { call: string } = $props();

  let keys = $state<PeerKey[]>([]);
  let loadErr = $state("");
  let actErr = $state("");
  /** Schlüssel, für den die Rückfrage „Entfernen?“ offen ist. */
  let removing = $state<string | null>(null);
  let nr = 0;

  async function laden(): Promise<void> {
    const n = ++nr;
    try {
      const l = await peerKeys(call);
      if (n !== nr) return;
      keys = l;
      loadErr = "";
    } catch (e) {
      if (n === nr) loadErr = errText(e);
    }
  }

  $effect(() => {
    void call;
    untrack(() => {
      removing = null;
      actErr = "";
      void laden();
    });
  });

  async function aktion(k: PeerKey, a: PeerKeyAction): Promise<void> {
    actErr = "";
    try {
      await setPeerKeyStatus(call, k.pubkey, a);
    } catch (e) {
      actErr = fill($t("pk_failed"), { error: errText(e) });
    }
    await laden();
  }

  async function entfernen(k: PeerKey): Promise<void> {
    actErr = "";
    removing = null;
    try {
      await removePeerKey(call, k.pubkey);
    } catch (e) {
      actErr = fill($t("pk_failed"), { error: errText(e) });
    }
    await laden();
  }

  const zeit = (ms: number) => fmtDateTime(ms, dateStyle($settings?.ui.date_format, $lang));
  const chipStil = (s: PeerKey["status"]) =>
    s === "confirmed" ? "color:var(--ok)" : s === "disputed" ? "color:var(--err)" : s === "replaced" ? "" : "color:var(--warn)";
</script>

<section class="card peer-keys" aria-label={$t("pk_title")} style="margin-top:12px">
  <h3 style="margin:0">{$t("pk_title")}</h3>
  {#if loadErr}
    <p class="form-error" role="alert">{fill($t("pk_load_failed"), { error: loadErr })}</p>
  {:else if keys.length === 0}
    <p class="note" data-role="pk-none">{$t("pk_none")}</p>
  {:else}
    {#each keys as k (k.pubkey)}
      <div class="pk-row" data-status={k.status} style="display:grid;gap:6px;padding-top:8px;border-top:1px solid var(--line-soft)">
        <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap">
          <span class="mono" data-role="pk-fp">{k.fingerprint}</span>
          <span class="chip" data-role="pk-status" style={chipStil(k.status)}>{$t(`pk_status_${k.status}`)}</span>
        </div>
        <div class="note" style="display:grid;gap:2px">
          <span>{$t("pk_first")}: {zeit(k.first_seen_ms)} · {$t("pk_last")}: {zeit(k.last_seen_ms)}</span>
          {#if (k.check_codes?.length ?? 0) > 1}
            <!-- Mehrere eigene Rufzeichen: der Prüfcode hängt vom eigenen Schlüssel ab. -->
            {#each k.check_codes ?? [] as c (c.own_call)}
              <span data-role="pk-check-line"
                >{fill($t("pk_check_with"), { call: c.own_call })}: <span class="mono" data-role="pk-check">{c.code}</span></span
              >
            {/each}
          {:else}
            <span
              >{$t("pk_check")}:
              {#if k.check_code}<span class="mono" data-role="pk-check">{k.check_code}</span>{:else}{$t("pk_check_none")}{/if}</span
            >
          {/if}
        </div>
        {#if k.status === "disputed"}<p class="form-error" role="alert">{$t("pk_disputed_note")}</p>{/if}
        {#if k.check_code && k.status !== "replaced"}<p class="note">{$t("pk_check_hint")}</p>{/if}
        <div class="actions">
          {#if (k.status === "unconfirmed" || k.status === "disputed") && k.check_code}
            <button type="button" class="btn sm" data-action="pk-confirm" onclick={() => void aktion(k, "confirm")}>{$t("pk_confirm")}</button>
          {/if}
          {#if k.status === "disputed"}
            <button type="button" class="btn sm ghost" data-action="pk-add-also" onclick={() => void aktion(k, "add_also")}>{$t("pk_add_also")}</button>
            <button type="button" class="btn sm ghost" data-action="pk-replace" onclick={() => void aktion(k, "replace")}>{$t("pk_replace")}</button>
          {/if}
          <button type="button" class="btn sm danger" data-action="pk-remove" onclick={() => (removing = k.pubkey)}>{$t("pk_remove")}</button>
        </div>
        {#if removing === k.pubkey}
          <div class="confirm" role="alertdialog" aria-label={$t("pk_remove")}>
            <span>{fill($t("pk_remove_ask"), { fp: k.fingerprint })}</span>
            <button type="button" class="btn sm ghost" data-action="pk-remove-no" onclick={() => (removing = null)}>{$t("cancel")}</button>
            <button type="button" class="btn sm danger" data-action="pk-remove-yes" onclick={() => void entfernen(k)}>{$t("pk_remove_yes")}</button>
          </div>
        {/if}
      </div>
    {/each}
  {/if}
  {#if actErr}<p class="form-error" role="alert">{actErr}</p>{/if}
</section>
