<script lang="ts">
  // Zeile mit Schalter wie im Mockup (Titel, optionale Erklärung, Schalter rechts).
  let {
    id,
    title,
    sub = "",
    checked,
    disabled = false,
    onchange,
  }: { id: string; title: string; sub?: string; checked: boolean; disabled?: boolean; onchange: (v: boolean) => void } =
    $props();
</script>

<div class="setrow">
  <div class="lbl">
    <b>{title}</b>
    {#if sub}<small>{sub}</small>{/if}
  </div>
  <label class="switch">
    <input
      type="checkbox"
      {id}
      {checked}
      {disabled}
      aria-label={title}
      onchange={(e) => onchange(e.currentTarget.checked)}
    /><span></span>
  </label>
</div>
