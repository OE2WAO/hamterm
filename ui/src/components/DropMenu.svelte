<script lang="ts">
  // Aufklappmenü unter einem Knopf der Titelleiste (Port, Rufzeichen).
  // Schließt mit Escape, Tab, Klick daneben; Pfeiltasten wandern durch die Einträge.
  import { onMount, type Snippet } from "svelte";

  let {
    anchor,
    label,
    onclose,
    children,
  }: { anchor: HTMLElement; label: string; onclose: () => void; children: Snippet } = $props();

  let menu: HTMLDivElement | undefined = $state();

  const eintraege = (): HTMLElement[] =>
    [...(menu?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? [])].filter(
      (b) => !(b as HTMLButtonElement).disabled,
    );

  onMount(() => {
    eintraege()[0]?.focus();
  });

  function schliessen(): void {
    onclose();
    anchor.focus();
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      schliessen();
      return;
    }
    const items = eintraege();
    const i = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      items[(i + 1) % items.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      items[(i - 1 + items.length) % items.length]?.focus();
    }
  }

  // Unter dem Knopf, rechtsbündig, im Fenster gehalten.
  const breite = 240;
  let lage = $derived.by(() => {
    const r = anchor.getBoundingClientRect();
    return { links: Math.max(4, Math.min(r.right - breite, window.innerWidth - breite - 4)), oben: r.bottom + 6 };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="menu-backdrop" onmousedown={schliessen}></div>
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
  class="call-menu drop-menu"
  role="menu"
  aria-label={label}
  bind:this={menu}
  style:left="{lage.links}px"
  style:top="{lage.oben}px"
  style:min-width="{breite}px"
  onkeydown={taste}
>
  {@render children()}
</div>
