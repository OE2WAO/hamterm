<script lang="ts">
  // Kontextmenü einer Monitor-Zeile: Kopieren, bei passenden Frames auch TRACE.
  import { onMount } from "svelte";
  import { t } from "../lib/i18n";

  let {
    x,
    y,
    oncopy,
    ontrace,
    onclose,
  }: { x: number; y: number; oncopy: () => void; ontrace?: () => void; onclose: () => void } = $props();

  let menu: HTMLDivElement | undefined = $state();

  onMount(() => {
    menu?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
  });

  function taste(e: KeyboardEvent): void {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const items = [...(menu?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
      const i = items.indexOf(document.activeElement as HTMLElement);
      items[(i + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
      return;
    }
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }

  // Lage im Fenster halten.
  let links = $derived(Math.max(4, Math.min(x, window.innerWidth - 230)));
  let oben = $derived(Math.max(4, Math.min(y, window.innerHeight - 80)));
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="menu-backdrop" onmousedown={onclose}></div>
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div class="call-menu" role="menu" aria-label={$t("mon_menu")} bind:this={menu} style:left="{links}px" style:top="{oben}px" onkeydown={taste}>
  <button type="button" role="menuitem" data-action="copy" onclick={oncopy}>{$t("mon_menu_copy")}</button>
  {#if ontrace}
    <button type="button" role="menuitem" data-action="trace" onclick={ontrace}>{$t("trace_menu")}</button>
  {/if}
</div>
