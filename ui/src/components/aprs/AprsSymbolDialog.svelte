<script lang="ts">
  // Auswahl eines APRS-Symbols aus beiden Tabellen, mit Überlagerung (eigene Station, Objekte).
  import { untrack } from "svelte";
  import { symbolName, symbolOf } from "../../lib/aprs";
  import { t } from "../../lib/i18n";
  import AprsSymbol from "./AprsSymbol.svelte";

  let {
    symbol,
    emergencyHint = "aps_sym_emergency",
    onapply,
    onclose,
  }: { symbol: string; emergencyHint?: string; onapply: (symbol: string) => void; onclose: () => void } = $props();

  const SYMBOL_TABLES: ["/" | "\\", string][] = [
    ["/", "aps_sym_primary"],
    ["\\", "aps_sym_alternate"],
  ];
  const CODES = Array.from({ length: 94 }, (_, i) => String.fromCharCode(33 + i));
  /** Notfallsymbol: andere Programme schlagen damit Alarm. Nicht versehentlich wählen lassen. */
  const EMERGENCY_SYMBOL = "\\!";

  const start = untrack(() => symbol);
  let selTable = $state<"/" | "\\">(start.charAt(0) === "/" ? "/" : "\\");
  let selCode = $state(start.charAt(1) || "-");
  let overlay = $state(/^[/\\]/.test(start) ? "" : start.charAt(0));
  let overlayError = $state(false);
  let picked = $derived((selTable === "\\" && overlay ? overlay : selTable) + selCode);

  /** Tooltip: Name (englisch wie in aprsmap) und Kürzel. */
  const symTitle = (sym: string) => {
    const n = symbolName(symbolOf(sym));
    return n ? `${n} ${sym}` : sym;
  };

  function overlayChanged(el: HTMLInputElement): void {
    const v = el.value.trim().toUpperCase();
    el.value = v;
    overlayError = !/^[0-9A-Z]?$/.test(v);
    if (!overlayError) overlay = v;
  }

  function apply(): void {
    if (overlayError) return;
    onapply(picked);
    onclose();
  }

  function dialogKey(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="aprs-sym-title" tabindex="-1" data-testid="aprs-sym-dialog" onkeydown={dialogKey}>
  <div class="dialog symdialog">
    <header><h2 id="aprs-sym-title">{$t("aps_sym_title")}</h2></header>
    {#each SYMBOL_TABLES as [table, label] (table)}
      <div class="symtable">
        <h3 class="sec-h">{$t(label)}</h3>
        <div class="symgrid">
          {#each CODES as code (code)}
            <button
              type="button"
              data-sym={table + code}
              title={symTitle(table + code)}
              aria-pressed={selTable === table && selCode === code}
              onclick={() => {
                selTable = table;
                selCode = code;
              }}><AprsSymbol sym={symbolOf(table + code)} size={22} /></button
            >
          {/each}
        </div>
      </div>
    {/each}
    <label class="field"
      ><span>{$t("aps_overlay")}</span><input id="aprs-overlay" type="text" class="mono overlay" maxlength="1" spellcheck="false" autocomplete="off" disabled={selTable !== "\\"} value={overlay} onchange={(e) => overlayChanged(e.currentTarget)} />{#if overlayError}<small
          class="bad">{$t("aps_overlay_bad")}</small
        >{:else}<small>{$t("aps_overlay_hint")}</small>{/if}</label
    >
    {#if picked === EMERGENCY_SYMBOL}<p class="form-error lines" role="alert" data-hint="aprs-emergency-pick">{$t(emergencyHint)}</p>{/if}
    <footer class="actions end">
      <button type="button" class="btn ghost" onclick={onclose}>{$t("cancel")}</button>
      <button type="button" id="aprs-sym-ok" class="btn primary" disabled={overlayError} onclick={apply}>{$t(picked === EMERGENCY_SYMBOL ? "aps_apply_anyway" : "aps_apply")}</button>
    </footer>
  </div>
</div>

<style>
  .lines{white-space:pre-line}
  .sec-h{margin:0 0 8px; font-size:15px}
  small.bad{color:var(--err)}
  .symdialog{width:min(760px, 100%)}
  .symgrid{display:flex; gap:4px; flex-wrap:wrap; margin-top:4px}
  .symgrid button{width:30px; height:30px; border:1px solid var(--line); border-radius:7px; background:var(--surface-2); color:var(--fg); font-size:13px; font-family:var(--font-mono); cursor:pointer; padding:0}
  .symgrid button[aria-pressed="true"]{border-color:var(--accent); background:var(--accent-soft)}
  .overlay{width:4em}
  .actions.end{justify-content:flex-end}
</style>
