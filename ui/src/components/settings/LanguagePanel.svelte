<script lang="ts">
  import { t, LANGS } from "../../lib/i18n";
  import { changeSettings, settings } from "../../lib/stores";
  import { dateStyle, fmtDateTime, type DateFormat } from "../../lib/datetime";

  const FORMATE: { id: DateFormat; label: string }[] = [
    { id: "auto", label: "la_dt_auto" },
    { id: "de", label: "la_dt_de" },
    { id: "iso", label: "la_dt_iso" },
    { id: "us", label: "la_dt_us" },
  ];
  // Festes Beispiel: 22.11.2026 18:58 (Ortszeit)
  const BEISPIEL = new Date(2026, 10, 22, 18, 58).getTime();
  const beispiel = (f: DateFormat) => fmtDateTime(BEISPIEL, dateStyle(f, $settings?.ui.lang ?? "de"));
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_language")}</h2>
  <p>{$t("la_desc")}</p>
</div>

<div class="card">
  <div class="seg" role="group" aria-label={$t("set_language")} style="justify-self:start">
    {#each LANGS as l (l.id)}
      <button
        type="button"
        data-lang={l.id}
        aria-pressed={$settings?.ui.lang === l.id}
        disabled={!$settings}
        onclick={() => changeSettings((s) => ({ ...s, ui: { ...s.ui, lang: l.id } }))}>{l.name}</button
      >
    {/each}
  </div>
</div>

<div class="card">
  <h3>{$t("la_datetime")}</h3>
  <div class="seg" role="group" aria-label={$t("la_datetime")} style="justify-self:start">
    {#each FORMATE as f (f.id)}
      <button
        type="button"
        data-date-format={f.id}
        aria-pressed={$settings?.ui.date_format === f.id}
        disabled={!$settings}
        onclick={() => changeSettings((s) => ({ ...s, ui: { ...s.ui, date_format: f.id } }))}
        >{$t(f.label)} · {beispiel(f.id)}</button
      >
    {/each}
  </div>
</div>
