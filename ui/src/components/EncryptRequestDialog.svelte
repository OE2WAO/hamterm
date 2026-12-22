<script lang="ts">
  // Rückfrage, wenn die Gegenstelle verschlüsseln möchte (Protokoll 9.6 Punkt 2).
  // Ohne Entscheidung lehnt die Engine nach 60 s selbst ab; der Dialog schließt,
  // sobald die Engine keine offene Anfrage mehr meldet.
  import { errText } from "../lib/engineText";
  import Icon from "./Icon.svelte";
  import { t, fill } from "../lib/i18n";
  import { encryptionAnswer, type EncryptionInfo } from "../lib/api";
  import { encName } from "../lib/encryption";
  import { lastError, type Session } from "../lib/stores";

  let { session, request }: { session: Session; request: EncryptionInfo } = $props();

  let call = $derived(session.hamterm?.security?.peer_call ?? session.remote);
  let laeuft = $state(false);

  async function antworten(accept: boolean): Promise<void> {
    if (laeuft) return;
    laeuft = true;
    try {
      await encryptionAnswer(session.id, accept);
    } catch (e) {
      lastError.set(fill($t("enc_failed"), { error: errText(e) }));
    } finally {
      laeuft = false;
    }
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      // Escape lehnt nicht still ab: die Entscheidung bleibt beim Nutzer (Frist der Engine).
      e.preventDefault();
      e.stopPropagation();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="enc-titel" tabindex="-1" data-testid="enc-dialog" onkeydown={taste}>
  <div class="dialog enc-req">
    <header>
      <h2 id="enc-titel"><Icon name="lock" />{$t("enc_dialog_title")}</h2>
    </header>
    <p class="enc-q" data-testid="enc-question">{fill($t("enc_dialog_question"), { call })}</p>
    <p class="enc-key">{fill($t("enc_dialog_key"), { key: encName($t, request) })}</p>
    <p class="enc-hint">{$t("enc_dialog_hint")}</p>
    <footer class="enc-actions">
      <button type="button" class="btn" data-testid="enc-reject" disabled={laeuft} onclick={() => antworten(false)}>{$t("enc_reject")}</button>
      <button type="button" class="btn primary" data-testid="enc-accept" disabled={laeuft} onclick={() => antworten(true)}>{$t("enc_accept")}</button>
    </footer>
  </div>
</div>

<style>
  .enc-req { max-width: 440px; }
  .enc-q { font-weight: 600; margin: 8px 0 4px; }
  .enc-key { margin: 0 0 6px; color: var(--enc); font-weight: 600; }
  .enc-hint { color: var(--muted); font-size: 12.5px; margin: 0 0 10px; }
  .enc-actions { display: flex; gap: 8px; justify-content: flex-end; margin-top: 14px; }
</style>
