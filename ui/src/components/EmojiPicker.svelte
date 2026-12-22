<script lang="ts">
  // Emoji-Auswahl über dem Eingabefeld. Ein Klick fügt das Emoji ein; an Ports
  // ohne UTF-8 sendet der Kern die Textform (Tooltip zeigt sie).
  import { onMount } from "svelte";
  import { t, fill } from "../lib/i18n";
  import { EMOJIS } from "../lib/emoji";

  let {
    anchor,
    utf8,
    onpick,
    onclose,
  }: { anchor: HTMLElement; utf8: boolean; onpick: (e: string) => void; onclose: () => void } = $props();

  let box: HTMLDivElement | undefined = $state();

  const knoepfe = (): HTMLButtonElement[] => [...(box?.querySelectorAll<HTMLButtonElement>("button[data-emoji]") ?? [])];

  onMount(() => {
    knoepfe()[0]?.focus();
  });

  const SPALTEN = 8;

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
      return;
    }
    const k = knoepfe();
    const i = k.indexOf(document.activeElement as HTMLButtonElement);
    if (i < 0) return;
    const ziel =
      e.key === "ArrowRight" ? i + 1 : e.key === "ArrowLeft" ? i - 1 : e.key === "ArrowDown" ? i + SPALTEN : e.key === "ArrowUp" ? i - SPALTEN : -1;
    if (ziel >= 0 && ziel < k.length) {
      e.preventDefault();
      k[ziel].focus();
    }
  }

  // Über dem Knopf, rechtsbündig, im Fenster gehalten.
  const breite = 8 * 36 + 16;
  let lage = $derived.by(() => {
    const r = anchor.getBoundingClientRect();
    return {
      links: Math.max(4, Math.min(r.right - breite, window.innerWidth - breite - 4)),
      unten: Math.max(4, window.innerHeight - r.top + 6),
    };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="menu-backdrop" onmousedown={onclose}></div>
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
  class="emoji-picker"
  role="dialog"
  aria-label={$t("emoji_title")}
  bind:this={box}
  style:left="{lage.links}px"
  style:bottom="{lage.unten}px"
  style:width="{breite}px"
  onkeydown={taste}
  data-testid="emoji-picker"
>
  <div class="ep-grid">
    {#each EMOJIS as [e, txt] (e)}
      <button
        type="button"
        data-emoji={e}
        title={utf8 ? e : fill($t("emoji_as_text"), { text: txt })}
        aria-label={`${e} ${txt}`}
        onclick={() => onpick(e)}>{e}</button
      >
    {/each}
  </div>
  <small class="ep-hint">{utf8 ? $t("emoji_hint_utf8") : $t("emoji_hint_text")}</small>
</div>
