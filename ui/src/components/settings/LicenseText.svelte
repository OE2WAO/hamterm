<script lang="ts">
  import { t } from "../../lib/i18n";

  /** Knopf, der einen mitgelieferten Lizenztext (ui/public) darunter ein- und ausblendet. */
  let { url, name, action, show, hide }: { url: string; name: string; action: string; show: string; hide: string } = $props();

  let text = $state<string | null>(null);
  let fehler = $state(false);

  async function umschalten(): Promise<void> {
    if (text !== null) {
      text = null;
      return;
    }
    fehler = false;
    try {
      const r = await fetch(url);
      if (!r.ok) throw new Error(String(r.status));
      text = await r.text();
    } catch {
      fehler = true;
    }
  }
</script>

<button type="button" class="btn" data-action={action} aria-expanded={text !== null} onclick={umschalten}>{text === null ? show : hide}</button>
{#if fehler}<p class="note" data-testid="{name}-error">{$t("ab_third_error")}</p>{/if}
{#if text !== null}<pre class="license-text" data-testid="{name}-text">{text}</pre>{/if}

<style>
  .license-text {
    margin-top: 10px;
    max-height: 420px;
    overflow: auto;
    padding: 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    font-family: var(--font-mono);
    font-size: 11.5px;
    white-space: pre-wrap;
    user-select: text;
  }
</style>
