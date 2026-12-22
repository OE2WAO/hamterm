<script lang="ts">
  import SwitchRow from "./SwitchRow.svelte";
  import { t, fill } from "../../lib/i18n";
  import {
    changeSettings,
    settings,
    TRANSCRIPT_LIMIT_ENTRIES,
    TRANSCRIPT_MAX_ENTRIES,
    TRANSCRIPT_MIN_ENTRIES,
  } from "../../lib/stores";
  import type { TerminalSettings } from "../../lib/api";

  const STANDARD: TerminalSettings = { restore_tabs: true, max_entries: TRANSCRIPT_MAX_ENTRIES };
  let term = $derived<TerminalSettings>({ ...STANDARD, ...($settings?.terminal ?? {}) });

  function aendern(f: (t: TerminalSettings) => TerminalSettings): void {
    void changeSettings((s) => ({ ...s, terminal: f({ ...STANDARD, ...(s.terminal ?? {}) }) }));
  }

  /** Übernimmt die Zahl (auf den gültigen Bereich begrenzt); Unsinn stellt den alten Wert wieder her. */
  function anzahl(el: HTMLInputElement): void {
    const n = Math.round(Number(el.value));
    if (!el.value.trim() || !Number.isFinite(n)) {
      el.value = String(term.max_entries);
      return;
    }
    const v = Math.min(TRANSCRIPT_LIMIT_ENTRIES, Math.max(TRANSCRIPT_MIN_ENTRIES, n));
    el.value = String(v);
    if (v !== term.max_entries) aendern((x) => ({ ...x, max_entries: v }));
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_terminal")}</h2>
  <p>{$t("te_desc")}</p>
</div>

{#if $settings}
  <div class="card">
    <SwitchRow
      id="t-restore"
      title={$t("te_restore")}
      sub={$t("te_restore_sub")}
      checked={term.restore_tabs}
      onchange={(v) => aendern((x) => ({ ...x, restore_tabs: v }))}
    />
  </div>
  <div class="form-grid" style="margin-top:14px">
    <label class="field"
      ><span>{$t("te_max_entries")}</span><input
        type="number"
        id="t-max"
        class="mono"
        min={TRANSCRIPT_MIN_ENTRIES}
        max={TRANSCRIPT_LIMIT_ENTRIES}
        step="100"
        value={term.max_entries}
        onchange={(e) => anzahl(e.currentTarget)}
      /><small>{fill($t("te_max_entries_hint"), { min: String(TRANSCRIPT_MIN_ENTRIES), max: String(TRANSCRIPT_LIMIT_ENTRIES), std: String(TRANSCRIPT_MAX_ENTRIES) })}</small></label
    >
  </div>
{/if}
