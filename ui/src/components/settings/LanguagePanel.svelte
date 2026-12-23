<script lang="ts">
  import { t, LANGS } from "../../lib/i18n";
  import { changeSettings, settings } from "../../lib/stores";
  import { dateStyle, fmtDateTime, type DateFormat } from "../../lib/datetime";
  import { fmtCoord, unitsOf, type CoordFormat, type DistUnit, type TempUnit } from "../../lib/units";

  const FORMATE: { id: DateFormat; label: string }[] = [
    { id: "auto", label: "la_dt_auto" },
    { id: "de", label: "la_dt_de" },
    { id: "iso", label: "la_dt_iso" },
    { id: "us", label: "la_dt_us" },
    { id: "eu", label: "la_dt_eu" },
  ];
  // Festes Beispiel: 22.11.2026 18:58 (Ortszeit)
  const BEISPIEL = new Date(2026, 10, 22, 18, 58).getTime();
  const beispiel = (f: DateFormat) => fmtDateTime(BEISPIEL, dateStyle(f, $settings?.ui.lang ?? "de"));
  // Einheiten der Anzeige: gerechnet wird metrisch, umgerechnet nur beim Anzeigen.
  let u = $derived(unitsOf($settings?.ui));
  const DIST: { id: DistUnit; label: string }[] = [
    { id: "metric", label: "la_dist_metric" },
    { id: "imperial", label: "la_dist_imperial" },
  ];
  const TEMP: { id: TempUnit; label: string }[] = [
    { id: "c", label: "°C" },
    { id: "f", label: "°F" },
  ];
  const KOORD: { id: CoordFormat; label: string }[] = [
    { id: "dm", label: "la_coord_dm" },
    { id: "dd", label: "la_coord_dd" },
    { id: "dms", label: "la_coord_dms" },
    { id: "loc", label: "la_coord_loc" },
  ];
  // Festes Beispiel: Salzburg.
  const ORT = { lat: 47.858833, lon: 13.109667 };
  const richtung = (d: "N" | "S" | "O" | "W") => $t(`aprs_dir_${d}`);
  function setzen(feld: "dist_unit" | "temp_unit" | "coord_format", wert: string): void {
    void changeSettings((s) => ({ ...s, ui: { ...s.ui, [feld]: wert } }));
  }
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

<div class="card" data-testid="la-units">
  <h3>{$t("la_units")}</h3>
  <p>{$t("la_units_desc")}</p>
  <div class="la-sub">{$t("la_dist")}</div>
  <div class="seg" role="group" aria-label={$t("la_dist")} style="justify-self:start">
    {#each DIST as d (d.id)}
      <button type="button" data-dist-unit={d.id} aria-pressed={u.dist === d.id} disabled={!$settings} onclick={() => setzen("dist_unit", d.id)}>{$t(d.label)}</button>
    {/each}
  </div>
  <div class="la-sub">{$t("la_temp")}</div>
  <div class="seg" role="group" aria-label={$t("la_temp")} style="justify-self:start">
    {#each TEMP as d (d.id)}
      <button type="button" data-temp-unit={d.id} aria-pressed={u.temp === d.id} disabled={!$settings} onclick={() => setzen("temp_unit", d.id)}>{d.label}</button>
    {/each}
  </div>
  <div class="la-sub">{$t("la_coord")}</div>
  <div class="seg" role="group" aria-label={$t("la_coord")} style="justify-self:start;flex-wrap:wrap">
    {#each KOORD as d (d.id)}
      <button type="button" data-coord-format={d.id} aria-pressed={u.coord === d.id} disabled={!$settings} onclick={() => setzen("coord_format", d.id)}
        >{$t(d.label)} · <span class="mono">{fmtCoord(ORT, d.id, richtung)}</span></button
      >
    {/each}
  </div>
</div>

<style>
  .la-sub {
    margin-top: 4px;
    font: 600 13px var(--font-ui);
  }
</style>
