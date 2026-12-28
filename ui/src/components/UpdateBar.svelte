<script lang="ts">
  // Einmalige Frage vor der ersten Abfrage: hamterm sieht auf GitHub nach neuen Versionen.
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";
  import { errText } from "../lib/engineText";
  import { lastError } from "../lib/stores";
  import { setUpdates } from "../lib/update";

  let busy = $state(false);
  async function antwort(an: boolean): Promise<void> {
    busy = true;
    try {
      await setUpdates(an);
    } catch (e) {
      lastError.set(errText(e));
    } finally {
      busy = false;
    }
  }
</script>

<div class="update-bar" role="region" aria-label={$t("upd_title")} data-testid="update-bar">
  <Icon name="info" small />
  <span>{$t("upd_intro")}</span>
  <button type="button" class="btn sm primary" data-action="update-on" disabled={busy} onclick={() => void antwort(true)}>{$t("upd_intro_ok")}</button>
  <button type="button" class="btn sm" data-action="update-off" disabled={busy} onclick={() => void antwort(false)}>{$t("upd_intro_off")}</button>
</div>
