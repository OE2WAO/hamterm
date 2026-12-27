<script lang="ts">
  import Icon from "./Icon.svelte";
  import { openHelp } from "../lib/help";
  import { lang, t } from "../lib/i18n";

  /** Seite des Handbuchs (siehe `helpPages.json`). */
  let { page }: { page: string } = $props();
</script>

<button type="button" class="icon-btn" data-help={page} title={$t("help_title")} aria-label={$t("help_title")} onclick={() => openHelp(page, $lang)}
  ><Icon name="help" /></button
>
