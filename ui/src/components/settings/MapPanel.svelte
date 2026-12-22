<script lang="ts">
  // OPTIONEN → Karte: Karten mit ihren Kachelquellen (Ein/Aus, Reihenfolge, Prüfen) und die Ablage.
  import { onMount, tick } from "svelte";
  import { errText } from "../../lib/engineText";
  import { fill, t } from "../../lib/i18n";
  import { mapFolders, srtmOpenFolder, tileCheck, tileClear, tileOpenFolder, tileUsage, type MapDef, type MapSettings, type Settings } from "../../lib/api";
  import { defaultMaps } from "../../lib/aprs";
  import { formatBytes } from "../../lib/format";
  import { changeSettings, settings } from "../../lib/stores";

  const mapDefaults = (): MapSettings => ({ maps: defaultMaps(), active: "standard", cache_max_mb: 1024, refresh_days: 0 });
  let map = $derived($settings?.map ?? mapDefaults());

  let error = $state("");
  function change(f: (m: MapSettings) => MapSettings): Promise<boolean> {
    error = "";
    return changeSettings((s: Settings) => ({ ...s, map: f(s.map ?? mapDefaults()) }), { onError: (e) => (error = e) });
  }
  /** Ändert die Karte `id` (die anderen bleiben unberührt). */
  function changeMap(id: string, f: (d: MapDef) => MapDef): void {
    void change((m) => ({ ...m, maps: m.maps.map((d) => (d.id === id ? f(d) : d)) }));
  }

  // ---- Quellen ----
  function toggleSource(id: string, i: number, on: boolean): void {
    changeMap(id, (d) => ({ ...d, sources: d.sources.map((s, k) => (k === i ? { ...s, enabled: on } : s)) }));
  }

  function moveSource(id: string, i: number, by: -1 | 1): void {
    changeMap(id, (d) => {
      const j = i + by;
      const a = d.sources[i];
      const b = d.sources[j];
      if (!a || !b) return d;
      const sources = d.sources.slice();
      sources[i] = b;
      sources[j] = a;
      return { ...d, sources };
    });
  }

  function removeSource(id: string, i: number): void {
    changeMap(id, (d) => ({ ...d, sources: d.sources.filter((_, k) => k !== i) }));
  }

  function sourceUrlChanged(id: string, i: number, el: HTMLInputElement): void {
    const v = el.value.trim();
    if (!v) {
      el.value = map.maps.find((d) => d.id === id)?.sources[i]?.url ?? "";
      return;
    }
    changeMap(id, (d) => ({ ...d, sources: d.sources.map((s, k) => (k === i ? { ...s, url: v } : s)) }));
  }

  function addSource(id: string, el: HTMLInputElement): void {
    const v = el.value.trim();
    if (!v) return;
    el.value = "";
    changeMap(id, (d) => ({ ...d, sources: [...d.sources, { url: v, enabled: true }] }));
  }

  // Prüfergebnis je URL (bleibt beim Umsortieren an der Quelle).
  let checks = $state<Record<string, { ok: boolean; text: string } | "busy">>({});
  async function check(url: string): Promise<void> {
    if (checks[url] === "busy") return;
    checks[url] = "busy";
    try {
      const ms = await tileCheck(url);
      checks[url] = { ok: true, text: fill($t("mps_check_ok"), { ms: String(ms) }) };
    } catch (e) {
      checks[url] = { ok: false, text: errText(e) };
    }
  }

  // ---- Karten ----
  let editing = $state<string | null>(null);

  async function startEdit(id: string, focusNew = false): Promise<void> {
    editing = id;
    if (!focusNew) return;
    await tick();
    document.getElementById(`map-newsrc-${id}`)?.focus();
  }

  function nameChanged(id: string, el: HTMLInputElement, key: "name" | "attribution"): void {
    const v = el.value.trim();
    changeMap(id, (d) => ({ ...d, [key]: v }));
  }

  function zoomChanged(d: MapDef, el: HTMLInputElement): void {
    const n = Number(el.value);
    if (!Number.isInteger(n) || n < 1 || n > 20) {
      el.value = String(d.max_zoom);
      return;
    }
    if (n !== d.max_zoom) changeMap(d.id, (x) => ({ ...x, max_zoom: n }));
  }

  function newMap(): void {
    const ids = new Set(map.maps.map((d) => d.id));
    let n = 1;
    while (ids.has(`map-${n}`)) n++;
    const id = `map-${n}`;
    void change((m) => ({
      ...m,
      maps: [...m.maps, { id, name: $t("mps_new_map_name"), ext: "png", max_zoom: 18, attribution: "", sources: [] }],
    }));
    editing = id;
  }

  function removeMap(id: string): void {
    void change((m) => {
      const maps = m.maps.filter((d) => d.id !== id);
      return { ...m, maps, active: maps.some((d) => d.id === m.active) ? m.active : (maps[0]?.id ?? "") };
    });
    if (editing === id) editing = null;
  }

  // ---- Rückfragen (Dialog der App, kein confirm()) ----
  let confirming = $state<"defaults" | "clear" | null>(null);
  /** Leere Auswahl = alle Karten. */
  let clearTarget = $state("");

  function restoreDefaults(): void {
    editing = null;
    void change((m) => ({ ...m, maps: defaultMaps(), active: "standard" }));
  }

  // ---- Ablage ----
  const LIMITS = [250, 500, 1024, 4096, 0];
  const REFRESH = [7, 30, 90, 0];
  let usage = $state<number | null>(null);
  let storeMsg = $state("");

  async function loadUsage(): Promise<void> {
    try {
      usage = await tileUsage();
    } catch (e) {
      storeMsg = errText(e);
    }
  }
  /** Pfade der Ablage und der Höhendaten (Anzeige). */
  let folders = $state<{ tiles: string; srtm: string; srtm_files: number } | null>(null);
  let srtmMsg = $state("");
  async function loadFolders(): Promise<void> {
    try {
      folders = await mapFolders();
    } catch (e) {
      srtmMsg = errText(e);
    }
  }
  async function openSrtm(): Promise<void> {
    srtmMsg = "";
    try {
      await srtmOpenFolder();
      await loadFolders();
    } catch (e) {
      srtmMsg = errText(e);
    }
  }
  onMount(() => {
    void loadUsage();
    void loadFolders();
  });

  async function clearStore(): Promise<void> {
    storeMsg = "";
    try {
      await tileClear(clearTarget || null);
      storeMsg = $t("mps_cleared");
    } catch (e) {
      storeMsg = errText(e);
    }
    await loadUsage();
  }

  async function openFolder(): Promise<void> {
    try {
      await tileOpenFolder();
    } catch (e) {
      storeMsg = errText(e);
    }
  }

  async function confirmOk(): Promise<void> {
    const what = confirming;
    confirming = null;
    if (what === "defaults") restoreDefaults();
    else if (what === "clear") await clearStore();
  }

  function dialogKey(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      confirming = null;
    }
  }

  const limitLabel = (mb: number): string => (mb === 0 ? $t("mps_unlimited") : mb >= 1024 ? `${mb / 1024} GB` : `${mb} MB`);
  let limits = $derived(LIMITS.includes(map.cache_max_mb) ? LIMITS : [...LIMITS, map.cache_max_mb]);
  let refreshes = $derived(REFRESH.includes(map.refresh_days) ? REFRESH : [...REFRESH, map.refresh_days]);
  let usedPct = $derived(usage === null || map.cache_max_mb === 0 ? 0 : Math.min(100, (usage / (map.cache_max_mb * 1024 * 1024)) * 100));
  let usageText = $derived(
    usage === null
      ? ""
      : map.cache_max_mb === 0
        ? fill($t("mps_usage_unlimited"), { used: formatBytes(usage) })
        : fill($t("mps_usage"), { used: formatBytes(usage), max: limitLabel(map.cache_max_mb) }),
  );
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_map")}</h2>
  <p>{$t("mps_desc")}</p>
</div>

{#if $settings}
  <section class="msec">
    <h3 class="sec-h">{$t("mps_maps")} <span class="tag">{$t("mps_maps_tag")}</span></h3>
    {#if error}<p class="form-error" role="alert" data-error="map">{error}</p>{/if}
    <div class="maps">
      {#each map.maps as d (d.id)}
        <div class="mapcard" data-map={d.id}>
          <div class="h">
            <b>{d.name || d.id}</b><span class="tag">{fill($t("mps_tag"), { ext: d.ext, z: String(d.max_zoom) })}</span>
            <span class="sp"></span>
            <button type="button" class="btn" data-add-source={d.id} onclick={() => void startEdit(d.id, true)}>{$t("mps_add_source")}</button>
            {#if editing === d.id}
              <button type="button" class="btn" data-done-map={d.id} onclick={() => (editing = null)}>{$t("mps_done")}</button>
            {:else}
              <button type="button" class="btn" data-edit-map={d.id} onclick={() => void startEdit(d.id)}>{$t("mps_edit")}</button>
            {/if}
          </div>

          {#if editing === d.id}
            <div class="form-grid edit">
              <label class="field"><span>{$t("mps_name")}</span><input id={`map-name-${d.id}`} type="text" value={d.name} onchange={(e) => nameChanged(d.id, e.currentTarget, "name")} /></label>
              <label class="field"
                ><span>{$t("mps_ext")}</span><select id={`map-ext-${d.id}`} value={d.ext} onchange={(e) => changeMap(d.id, (x) => ({ ...x, ext: e.currentTarget.value }))}
                  ><option value="png">png</option><option value="jpg">jpg</option></select
                ></label
              >
              <label class="field"><span>{$t("mps_zoom")}</span><input id={`map-zoom-${d.id}`} type="number" min="1" max="20" value={d.max_zoom} onchange={(e) => zoomChanged(d, e.currentTarget)} /></label>
              <label class="field"><span>{$t("mps_attr")}</span><input id={`map-attr-${d.id}`} type="text" value={d.attribution} onchange={(e) => nameChanged(d.id, e.currentTarget, "attribution")} /></label>
            </div>
          {/if}

          {#each d.sources as s, i (i)}
            {@const key = `${d.id}:${i}`}
            {@const res = checks[s.url]}
            <div class="src" class:off={!s.enabled}>
              <span class="ord">{i + 1}</span>
              <label class="switch" title={$t("mps_src_switch")}
                ><input type="checkbox" data-src-switch={key} aria-label={$t("mps_src_switch")} checked={s.enabled} onchange={(e) => toggleSource(d.id, i, e.currentTarget.checked)} /><span></span></label
              >
              {#if editing === d.id}
                <input class="url mono" type="text" spellcheck="false" data-src-url={key} aria-label={$t("mps_url")} value={s.url} onchange={(e) => sourceUrlChanged(d.id, i, e.currentTarget)} />
              {:else}
                <span class="url mono" title={s.url}>{s.url}</span>
              {/if}
              <span class="res" class:ok={res !== undefined && res !== "busy" && res.ok} class:err={res !== undefined && res !== "busy" && !res.ok} data-src-result={key}
                ><small>{res === undefined ? $t("mps_not_checked") : res === "busy" ? $t("ml_checking") : res.text}</small></span
              >
              <span class="ops">
                <button type="button" class="btn ghost sm" data-src-up={key} title={$t("mps_up")} aria-label={$t("mps_up")} disabled={i === 0} onclick={() => moveSource(d.id, i, -1)}>↑</button>
                <button type="button" class="btn ghost sm" data-src-down={key} title={$t("mps_down")} aria-label={$t("mps_down")} disabled={i === d.sources.length - 1} onclick={() => moveSource(d.id, i, 1)}>↓</button>
                <button type="button" class="btn sm" data-src-check={key} disabled={res === "busy"} onclick={() => void check(s.url)}>{$t("mps_check")}</button>
                {#if editing === d.id}<button type="button" class="btn ghost sm" data-src-remove={key} title={$t("mps_remove_src")} aria-label={$t("mps_remove_src")} onclick={() => removeSource(d.id, i)}>✕</button>{/if}
              </span>
            </div>
          {:else}
            <p class="mhint warn">{$t("mps_no_sources")}</p>
          {/each}

          {#if editing === d.id}
            <div class="newsrc">
              <input id={`map-newsrc-${d.id}`} class="mono" type="text" spellcheck="false" autocomplete="off" aria-label={$t("mps_new_src")} placeholder={"https://…/{z}/{x}/{y}." + d.ext} onchange={(e) => addSource(d.id, e.currentTarget)} />
              <button type="button" class="btn ghost" data-remove-map={d.id} disabled={map.maps.length <= 1} onclick={() => removeMap(d.id)}>{$t("mps_remove_map")}</button>
            </div>
          {/if}
        </div>
      {/each}
    </div>
    <div class="actions top">
      <button type="button" id="map-new" class="btn" onclick={newMap}>{$t("mps_new_map")}</button>
      <button type="button" id="map-defaults" class="btn" onclick={() => (confirming = "defaults")}>{$t("mps_defaults")}</button>
    </div>
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("mps_storage")}</h3>
    <div class="form-grid">
      <div class="field full">
        <span>{$t("mps_folder")}</span>
        <div class="actions"><button type="button" id="map-open" class="btn" onclick={() => void openFolder()}>{$t("mps_open")}</button></div>
        {#if folders}<code class="path" data-testid="map-tiles-path">{folders.tiles}</code>{/if}
        <small>{$t("mps_folder_hint")}</small>
      </div>
      <div class="field full">
        <span data-testid="map-usage">{usageText}</span>
        <div class="meter"><i style:width={`${usedPct}%`}></i></div>
      </div>
      <label class="field"
        ><span>{$t("mps_limit")}</span><select id="map-limit" value={String(map.cache_max_mb)} onchange={(e) => void change((m) => ({ ...m, cache_max_mb: Number(e.currentTarget.value) }))}
          >{#each limits as mb (mb)}<option value={String(mb)}>{limitLabel(mb)}</option>{/each}</select
        ></label
      >
      <label class="field"
        ><span>{$t("mps_refresh")}</span><select id="map-refresh" value={String(map.refresh_days)} onchange={(e) => void change((m) => ({ ...m, refresh_days: Number(e.currentTarget.value) }))}
          >{#each refreshes as n (n)}<option value={String(n)}>{n === 0 ? $t("mps_never") : fill($t("mps_days"), { n: String(n) })}</option>{/each}</select
        ><small>{$t("mps_refresh_hint")}</small></label
      >
    </div>
    <div class="actions top">
      <button type="button" id="map-clear" class="btn" onclick={() => ((clearTarget = ""), (confirming = "clear"))}>{$t("mps_clear")}</button>
      {#if storeMsg}<span class="mhint" role="status">{storeMsg}</span>{/if}
    </div>
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("mps_srtm")}</h3>
    <div class="form-grid">
      <div class="field full">
        <span>{$t("mps_folder")}</span>
        <div class="actions"><button type="button" id="srtm-open" class="btn" onclick={() => void openSrtm()}>{$t("mps_open")}</button></div>
        {#if folders}<code class="path" data-testid="map-srtm-path">{folders.srtm}</code>
          <small data-testid="map-srtm-files">{fill($t("mps_srtm_files"), { n: String(folders.srtm_files) })}</small>{/if}
        <small>{$t("mps_srtm_hint")}</small>
        {#if srtmMsg}<span class="mhint" role="status">{srtmMsg}</span>{/if}
      </div>
    </div>
  </section>

  {#if confirming}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="modal" role="dialog" aria-modal="true" aria-labelledby="map-confirm-title" tabindex="-1" data-testid="map-confirm" onkeydown={dialogKey}>
      <div class="dialog">
        <header><h2 id="map-confirm-title">{$t(confirming === "defaults" ? "mps_defaults" : "mps_clear_title")}</h2></header>
        {#if confirming === "defaults"}
          <p>{$t("mps_defaults_confirm")}</p>
        {:else}
          <label class="field"
            ><span>{$t("mps_clear_what")}</span><select id="map-clear-target" bind:value={clearTarget}
              ><option value="">{$t("mps_clear_all")}</option>{#each map.maps as d (d.id)}<option value={d.id}>{d.name || d.id}</option>{/each}</select
            ></label
          >
          <p>{$t("mps_clear_confirm")}</p>
        {/if}
        <footer class="actions end">
          <button type="button" class="btn ghost" data-testid="map-confirm-cancel" onclick={() => (confirming = null)}>{$t("cancel")}</button>
          <button type="button" class="btn primary" data-testid="map-confirm-ok" onclick={() => void confirmOk()}>{$t(confirming === "defaults" ? "mps_defaults_ok" : "mps_clear_ok")}</button>
        </footer>
      </div>
    </div>
  {/if}
{/if}

<style>
  .path{display:block; font:12px var(--font-mono); overflow-wrap:anywhere; user-select:text; margin-top:4px}
  .msec{margin-bottom:22px}
  .sec-h{margin:0 0 8px; font-size:15px; display:flex; align-items:center; gap:8px}
  .tag{font:500 11px var(--font-ui); color:var(--muted); border:1px solid var(--line); border-radius:999px; padding:1px 8px; text-transform:none; letter-spacing:0}
  .maps{display:flex; flex-direction:column; gap:10px; max-width:820px}
  .mapcard{border:1px solid var(--line-soft); border-radius:10px; padding:10px 12px; background:var(--surface-2)}
  .mapcard .h{display:flex; gap:8px; align-items:center; flex-wrap:wrap}
  .mapcard .h b{font-weight:600}
  .mapcard .sp{flex:1}
  .edit{margin:10px 0}
  .src{display:grid; grid-template-columns:22px 40px minmax(0,1fr) 150px auto; gap:8px; align-items:center; font-size:12px; padding:5px 0; border-top:1px dashed var(--line-soft)}
  .src.off .url, .src.off .ord{opacity:.45}
  .ord{color:var(--faint); font-family:var(--font-mono)}
  .url{overflow:hidden; text-overflow:ellipsis; white-space:nowrap; min-width:0}
  .res small{color:var(--muted); overflow-wrap:anywhere}
  .res small::before{content:""; display:inline-block; width:7px; height:7px; border-radius:50%; margin-right:5px; background:var(--faint)}
  .res.ok small::before{background:var(--ok)}
  .res.err small::before{background:var(--err)}
  .ops{display:flex; gap:4px}
  .newsrc{display:flex; gap:6px; margin-top:8px}
  .newsrc input{flex:1; min-width:0}
  .actions.top{padding-top:12px; align-items:center}
  .actions.end{justify-content:flex-end}
  .meter{height:8px; border-radius:999px; background:var(--surface-3); overflow:hidden; margin-top:6px}
  .meter i{display:block; height:100%; background:var(--accent)}
</style>
