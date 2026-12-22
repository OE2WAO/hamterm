<script lang="ts">
  import { tick } from "svelte";
  import Icon from "../Icon.svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { t, fill } from "../../lib/i18n";
  import { changeSettings, normalizeTermStyle, normalizeTheme, settings } from "../../lib/stores";
  import {
    ACCENTS,
    DENSITIES,
    FONTS,
    MAP_COLORS,
    MONITOR_COLORS,
    SIZE_MAX,
    SIZE_MIN,
    TERMINAL_COLORS,
  } from "../../lib/appearance";
  import type { UiSettings } from "../../lib/api";

  const THEMES = ["system", "light", "dark"] as const;
  const HEX = /^#[0-9a-f]{6}$/i;
  // Ersatz, wenn der Browser den Farbwert nicht als #rrggbb liefert.
  const ERSATZ: Record<string, string> = { "t-peer": "--fg", "t-sys": "--muted" };

  let ui = $derived($settings?.ui);
  let theme = $derived(normalizeTheme(ui?.theme ?? "system"));
  let akzent = $derived(ui?.accent ?? "");
  let eigeneFarbe = $derived(!ACCENTS.some((a) => a.value === akzent));
  let groesse = $derived(Math.min(SIZE_MAX, Math.max(SIZE_MIN, ui?.size ?? 14)));

  // Aktuell wirksame Farben (für die Farbwähler ohne eigene Farbe); nach dem
  // Anwenden von Farbschema/Farben neu gelesen.
  let wirksam = $state<Record<string, string>>({});
  function lesen(): void {
    const cs = getComputedStyle(document.documentElement);
    const hex = (n: string) => {
      const v = cs.getPropertyValue(n).trim();
      return HEX.test(v) ? v : "";
    };
    const out: Record<string, string> = {};
    for (const k of [...TERMINAL_COLORS, ...MONITOR_COLORS, ...MAP_COLORS]) {
      out[k] = hex(`--${k}`) || (ERSATZ[k] ? hex(ERSATZ[k]) : "") || "#888888";
    }
    wirksam = out;
  }
  $effect(() => {
    ui?.theme;
    ui?.colors;
    ui?.accent;
    void tick().then(lesen);
  });

  const farbe = (k: string): string => ui?.colors[k] ?? wirksam[k] ?? "#888888";

  function aendern(f: (u: UiSettings) => UiSettings): void {
    void changeSettings((s) => ({ ...s, ui: f(s.ui) }));
  }

  function setzeFarbe(k: string, v: string): void {
    aendern((u) => ({ ...u, colors: { ...u.colors, [k]: v } }));
  }

  function farbenZuruecksetzen(keys: readonly string[]): void {
    aendern((u) => ({ ...u, colors: Object.fromEntries(Object.entries(u.colors).filter(([k]) => !keys.includes(k))) }));
  }

  /** Farbe des Akzent-Musters (helle Variante, wie im Mockup). */
  const muster = (value: string): string => (value ? value.split(",")[0] : "#b0680a");
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_appearance")}</h2>
  <p>{$t("ap_desc")}</p>
</div>

<div class="card">
  <h3><Icon name="auto" small />{$t("ap_scheme")}</h3>
  <div class="seg" role="group" aria-label={$t("ap_scheme")} style="justify-self:start">
    {#each THEMES as th (th)}
      <button
        type="button"
        data-theme-set={th}
        aria-pressed={theme === th}
        disabled={!ui}
        onclick={() => aendern((u) => ({ ...u, theme: th }))}>{$t("theme_" + th)}</button
      >
    {/each}
  </div>
  <div class="eyebrow" style="margin-top:6px">{$t("ap_accent")}</div>
  <div class="swatches">
    {#each ACCENTS as a (a.id)}
      <button
        type="button"
        class="swatch"
        data-accent={a.id}
        aria-pressed={akzent === a.value}
        style="--sw:{muster(a.value)}"
        disabled={!ui}
        onclick={() => aendern((u) => ({ ...u, accent: a.value }))}><i></i>{$t(a.label)}</button
      >
    {/each}
    <label class="colorpick" style="padding:4px 10px 4px 8px">
      <input
        type="color"
        data-accent="custom"
        class:active={eigeneFarbe}
        value={eigeneFarbe && HEX.test(akzent) ? akzent : "#b0680a"}
        disabled={!ui}
        oninput={(e) => aendern((u) => ({ ...u, accent: e.currentTarget.value }))}
      />{$t("acc_custom")}
    </label>
  </div>
</div>

<div class="card">
  <h3><Icon name="term" small />{$t("ap_term_colors")}</h3>
  <p>{$t("ap_term_colors_desc")}</p>
  <div class="colors">
    {#each TERMINAL_COLORS as k (k)}
      <label class="colorpick"
        ><input type="color" data-color={k} value={farbe(k)} disabled={!ui} oninput={(e) => setzeFarbe(k, e.currentTarget.value)} />{$t(
          "col_" + k,
        )}</label
      >
    {/each}
  </div>
  <div>
    <button type="button" class="btn sm" data-reset="terminal" onclick={() => farbenZuruecksetzen(TERMINAL_COLORS)}
      >{$t("ap_reset")}</button
    >
  </div>
</div>

<div class="card">
  <h3><Icon name="wave" small />{$t("ap_mon_colors")}</h3>
  <div class="colors">
    {#each MONITOR_COLORS as k (k)}
      <label class="colorpick"
        ><input type="color" data-color={k} value={farbe(k)} disabled={!ui} oninput={(e) => setzeFarbe(k, e.currentTarget.value)} />{$t(
          "col_" + k,
        )}</label
      >
    {/each}
  </div>
  <div>
    <button type="button" class="btn sm" data-reset="monitor" onclick={() => farbenZuruecksetzen(MONITOR_COLORS)}
      >{$t("ap_reset")}</button
    >
  </div>
</div>

<div class="card">
  <h3><Icon name="map" small />{$t("ap_map_colors")}</h3>
  <p>{$t("ap_map_colors_desc")}</p>
  <div class="colors">
    {#each MAP_COLORS as k (k)}
      <label class="colorpick"
        ><input type="color" data-color={k} value={farbe(k)} disabled={!ui} oninput={(e) => setzeFarbe(k, e.currentTarget.value)} />{$t(
          "col_" + k,
        )}</label
      >
    {/each}
  </div>
  <div>
    <button type="button" class="btn sm" data-reset="map" onclick={() => farbenZuruecksetzen(MAP_COLORS)}>{$t("ap_reset")}</button>
  </div>
</div>

<div class="card">
  <h3>{$t("ap_font_card")}</h3>
  <div class="form-grid">
    <label class="field"
      ><span>{$t("ap_font")}</span><select
        id="ap-font"
        value={ui?.font ?? ""}
        disabled={!ui}
        onchange={(e) => aendern((u) => ({ ...u, font: e.currentTarget.value }))}
        >{#if ui && !FONTS.some((x) => x.value === ui.font)}<option value={ui.font}>{ui.font || "–"}</option>{/if}{#each FONTS as x (x.value)}<option
            value={x.value}>{$t(x.label)}</option
          >{/each}</select
      ></label
    >
    <label class="field"
      ><span>{fill($t("ap_size"), { size: String(groesse) })}</span><input
        type="range"
        id="ap-size"
        min={SIZE_MIN}
        max={SIZE_MAX}
        value={groesse}
        disabled={!ui}
        oninput={(e) => aendern((u) => ({ ...u, size: Number(e.currentTarget.value) }))}
      /></label
    >
  </div>
  <div class="eyebrow">{$t("ap_density")}</div>
  <div class="seg" role="group" aria-label={$t("ap_density")} style="justify-self:start">
    {#each DENSITIES as d (d)}
      <button
        type="button"
        data-density={d}
        aria-pressed={(ui?.density || "normal") === d}
        disabled={!ui}
        onclick={() => aendern((u) => ({ ...u, density: d }))}>{$t("dens_" + d)}</button
      >
    {/each}
  </div>
  <div class="eyebrow">{$t("ap_term_style")}</div>
  <div class="seg" role="group" aria-label={$t("ap_term_style")} style="justify-self:start">
    {#each ["messenger", "simple"] as st (st)}
      <button
        type="button"
        data-term-style={st}
        aria-pressed={normalizeTermStyle(ui?.term_style) === st}
        disabled={!ui}
        onclick={() => aendern((u) => ({ ...u, term_style: st }))}>{$t("tstyle_" + st)}</button
      >
    {/each}
  </div>
  <SwitchRow
    id="ap-term-times"
    title={$t("ap_term_times")}
    checked={ui?.term_times !== false}
    disabled={!ui}
    onchange={(v) => aendern((u) => ({ ...u, term_times: v }))}
  />
</div>
