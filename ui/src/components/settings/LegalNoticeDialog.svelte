<script lang="ts">
  import Icon from "../Icon.svelte";
  import { t } from "../../lib/i18n";

  let { onconfirm, oncancel }: { onconfirm: () => void; oncancel: () => void } = $props();

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      oncancel();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="legal-titel" tabindex="-1" data-testid="legal-dialog" onkeydown={taste}>
  <div class="dialog">
    <header>
      <h2 id="legal-titel"><Icon name="info" />{$t("emg_legal_title")}</h2>
    </header>
    <p data-testid="legal-text">{$t("emg_legal_text")}</p>
    <footer class="legal-actions">
      <button type="button" class="btn ghost" data-testid="legal-cancel" onclick={oncancel}>{$t("emg_legal_cancel")}</button>
      <button type="button" class="btn primary" data-testid="legal-confirm" onclick={onconfirm}>{$t("emg_legal_confirm")}</button>
    </footer>
  </div>
</div>

<style>
  .legal-actions { display: flex; gap: 8px; justify-content: flex-end; }
</style>
