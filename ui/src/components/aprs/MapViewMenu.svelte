<script lang="ts">
  // Menü ANSICHT der APRS-Karte: KARTEN (Auswahl der Karte), HELLIGKEIT
  // (Schieberegler wie in aprsmap „Config / Brightness“), SPUREN, NAMEN und NEU LADEN. Regler zeigen beim
  // Ziehen sofort (onpreview) und speichern beim Loslassen (onsave).
  import type { MapDef, MapLook } from "../../lib/api";
  import { LOOK_DEFAULT } from "../../lib/aprs";
  import { fill, t } from "../../lib/i18n";
  import Icon from "../Icon.svelte";

  let {
    maps,
    active,
    look,
    open = $bindable(false),
    onchoose,
    onpreview,
    onsave,
    tracks = $bindable(),
    names = $bindable(),
    canReload,
    onreload,
  }: {
    maps: MapDef[];
    active: string;
    look: MapLook;
    open?: boolean;
    onchoose: (id: string) => void;
    onpreview: (l: MapLook) => void;
    onsave: (l: MapLook) => void;
    tracks: boolean;
    names: boolean;
    canReload: boolean;
    onreload: () => void;
  } = $props();

  type Sub = "maps" | "bright" | null;
  let sub = $state<Sub>(null);
  let root: HTMLDivElement | undefined = $state();

  type Key = Exclude<keyof MapLook, "map_bright">;
  const PCT = { min: 0, max: 100, step: 5 } as const;
  const SLIDERS: { key: Key; label: string; min: number; max: number; step: number }[] = [
    { key: "full_min", label: "aprs_look_full", min: 0, max: 1440, step: 10 },
    { key: "fade_min", label: "aprs_look_fade", min: 0, max: 240, step: 5 },
    { key: "track_points", label: "aprs_look_waypoint", ...PCT },
    { key: "text", label: "aprs_look_text", ...PCT },
    { key: "symbol", label: "aprs_look_symbol", ...PCT },
    { key: "object", label: "aprs_look_object", ...PCT },
    { key: "track", label: "aprs_look_track", ...PCT },
    { key: "map", label: "aprs_look_map", ...PCT },
    { key: "gamma", label: "aprs_look_gamma", min: 0.5, max: 4, step: 0.1 },
  ];

  function shown(k: Key, v: number): string {
    if (k === "full_min" || k === "fade_min") {
      const h = Math.floor(v / 60);
      const m = Math.round(v % 60);
      return h ? fill($t("aprs_look_hm"), { h: String(h), m: String(m).padStart(2, "0") }) : fill($t("aprs_look_m"), { m: String(m) });
    }
    if (k === "gamma") return v.toFixed(1);
    return `${Math.round(v)} %`;
  }

  const val = (e: Event): number => Number((e.currentTarget as HTMLInputElement).value);

  function toggle(): void {
    open = !open;
    sub = null;
  }

  function close(): void {
    open = false;
    sub = null;
  }

  function onDoc(e: PointerEvent): void {
    if (open && root && !root.contains(e.target as Node)) close();
  }

  function onKey(e: KeyboardEvent): void {
    if (open && e.key === "Escape") {
      e.preventDefault();
      close();
    }
  }
</script>

<svelte:document onpointerdown={onDoc} />
<svelte:window onkeydown={onKey} />

<div class="vm" bind:this={root}>
  <button class="btn" type="button" data-testid="aprs-view-menu" aria-haspopup="menu" aria-expanded={open} onclick={toggle}
    >{$t("aprs_view")}<Icon name="chevron-down" small /></button
  >
  {#if open}
    <div class="menu" role="menu" data-testid="aprs-view-panel">
      <button type="button" role="menuitem" class="item" aria-expanded={sub === "maps"} data-testid="aprs-view-maps" onclick={() => (sub = sub === "maps" ? null : "maps")}
        >{$t("aprs_view_maps")}<span class="arrow">›</span></button
      >
      <button type="button" role="menuitem" class="item" aria-expanded={sub === "bright"} data-testid="aprs-view-bright" onclick={() => (sub = sub === "bright" ? null : "bright")}
        >{$t("aprs_view_bright")}<span class="arrow">›</span></button
      >
      <hr />
      <button type="button" role="menuitemcheckbox" class="item" aria-checked={tracks} data-testid="aprs-view-tracks" onclick={() => (tracks = !tracks)}
        ><span class="mark check">{#if tracks}<Icon name="check" small />{/if}</span>{$t("aprs_tracks")}</button
      >
      <button type="button" role="menuitemcheckbox" class="item" aria-checked={names} data-testid="aprs-view-names" onclick={() => (names = !names)}
        ><span class="mark check">{#if names}<Icon name="check" small />{/if}</span>{$t("aprs_names")}</button
      >
      <hr />
      <button
        type="button"
        role="menuitem"
        class="item"
        data-testid="aprs-reload"
        title={$t("aprs_reload_tip")}
        disabled={!canReload}
        onclick={() => {
          onreload();
          close();
        }}><span class="mark check"><Icon name="sync" small /></span>{$t("aprs_reload")}</button
      >
      {#if sub === "maps"}
        <div class="submenu" role="menu" data-testid="aprs-view-maps-panel">
          {#each maps as m (m.id)}
            <button
              type="button"
              role="menuitemradio"
              class="item"
              aria-checked={m.id === active}
              data-map={m.id}
              onclick={() => {
                onchoose(m.id);
                close();
              }}><span class="mark">{m.id === active ? "●" : ""}</span>{m.name}</button
            >
          {/each}
        </div>
      {:else if sub === "bright"}
        <div class="submenu bright" role="group" aria-label={$t("aprs_view_bright")} data-testid="aprs-view-bright-panel">
          {#each SLIDERS as s (s.key)}
            <label class="sl">
              <span class="name">{$t(s.label)}</span>
              <input
                type="range"
                data-look={s.key}
                min={s.min}
                max={s.max}
                step={s.step}
                value={look[s.key]}
                oninput={(e) => onpreview({ ...look, [s.key]: val(e) })}
                onchange={(e) => onsave({ ...look, [s.key]: val(e) })}
              />
              <span class="v">{shown(s.key, look[s.key])}</span>
            </label>
          {/each}
          <div class="foot">
            <button type="button" class="btn sm" data-testid="aprs-look-reset" onclick={() => onsave({ ...LOOK_DEFAULT, map_bright: { ...LOOK_DEFAULT.map_bright } })}>{$t("aprs_look_reset")}</button>
          </div>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .vm {
    position: relative;
    /* Die Kartenleiste schaltet Mausereignisse ab; das Menü braucht sie. */
    pointer-events: auto;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--fg);
    border-radius: 8px;
    padding: 5px 10px;
    font-size: 12.5px;
    cursor: pointer;
  }
  .btn.sm {
    padding: 3px 9px;
  }
  .menu {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    min-width: 170px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 8px;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.18);
    padding: 4px;
    z-index: 1100;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    border: 0;
    background: transparent;
    color: var(--fg);
    text-align: left;
    padding: 6px 9px;
    border-radius: 6px;
    font-size: 12.5px;
    cursor: pointer;
  }
  .item:hover,
  .item[aria-expanded="true"] {
    background: var(--surface-3);
  }
  .item:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  hr {
    margin: 4px 6px;
    border: 0;
    border-top: 1px solid var(--line-soft);
  }
  .arrow {
    margin-left: auto;
    color: var(--muted);
  }
  .mark {
    width: 12px;
    color: var(--accent);
    font-size: 10px;
  }
  .mark.check {
    display: inline-flex;
    flex: none;
    width: 16px;
  }
  .submenu {
    position: absolute;
    left: calc(100% + 4px);
    top: 0;
    min-width: 170px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 8px;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.18);
    padding: 4px;
  }
  .submenu.bright {
    width: 330px;
    padding: 8px 10px;
    display: grid;
    gap: 6px;
  }
  .sl {
    display: grid;
    grid-template-columns: 130px 1fr 58px;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--fg);
  }
  .sl input {
    width: 100%;
  }
  .v {
    text-align: right;
    font-variant-numeric: tabular-nums;
    color: var(--muted);
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    padding-top: 4px;
  }
</style>
