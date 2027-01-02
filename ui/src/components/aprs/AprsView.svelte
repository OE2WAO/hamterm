<script lang="ts">
  import { onMount, untrack } from "svelte";
  // Bereich APRS: Karte links, Seitenleiste (Detail, Reiter Stationen/Nachrichten/Bulletins) rechts,
  // darunter Platz für die Bakenleiste.
  import AprsMap from "./AprsMap.svelte";
  import StationList from "./StationList.svelte";
  import StationDetail from "./StationDetail.svelte";
  import AprsMessages from "./AprsMessages.svelte";
  import AprsBulletins from "./AprsBulletins.svelte";
  import AprsObjectForm from "./AprsObjectForm.svelte";
  import AprsOwnObjects from "./AprsOwnObjects.svelte";
  import AprsBeaconBar from "./AprsBeaconBar.svelte";
  import {
    aprsOwnCall,
    aprsPeer,
    aprsSelected,
    aprsShownMessages,
    aprsSideOpen,
    aprsStations,
    aprsUnread,
    filterStations,
    filterWay,
    loadAprsBeacon,
    ownPosition,
    sortStations,
    type SortKey,
    type WayFilter,
  } from "../../lib/aprs";
  import { heldBulletins } from "../../lib/aprsOwnBulletins";
  import { heldObjects, objectDraft } from "../../lib/aprsObjects";
  import { framePorts } from "../../lib/portStatus";
  import { aprsBulletinsAll, bulletinSections, bulletinUnread } from "../../lib/aprsBulletins";
  import Icon from "../Icon.svelte";
  import { fill, t } from "../../lib/i18n";
  import { changeSettings, loadAprsNet, settings } from "../../lib/stores";

  let tab = $state<"stations" | "messages" | "bulletins">("stations");
  let sortKey = $state<SortKey>("time");
  let way = $state<WayFilter>("all");
  let query = $state("");
  let mapRef: AprsMap | undefined = $state();

  let own = $derived(ownPosition($settings));
  let all = $derived([...$aprsStations.values()]);
  /** Auf der Karte angeklickter Standort: nur diese Stationen in der Liste (`null` = alle). */
  let picked = $state<string[] | null>(null);
  let pickedStations = $derived(picked ? picked.map((k) => $aprsStations.get(k)).filter((s) => s !== undefined) : null);
  /**
   * Reihenfolge der Liste: höchstens alle 3 s neu (und sofort bei anderer Sortierung, Suche oder
   * Filter). Bei jedem Paket umzuordnen verschiebt alle sichtbaren Zeilen; ohne Grafikkarte kostet
   * das Neuzeichnen der Seitenleiste ein Vielfaches. Inhalte der Zeilen bleiben sofort aktuell,
   * entfernte Stationen verschwinden sofort.
   */
  const RESORT_MS = 3000;
  let resortTick = $state(0);
  let hasStations = $derived(all.length > 0);
  let order = $derived.by(() => {
    void resortTick;
    // Erste Stationen sofort (Start, Einspielen), nicht erst nach 3 s.
    void hasStations;
    const q = query;
    const w = way;
    const k = sortKey;
    const o = own;
    return untrack(() => sortStations(filterWay(filterStations(all, q), w), k, o).map((s) => s.key));
  });
  let sorted = $derived(order.map((k) => $aprsStations.get(k)).filter((s) => s !== undefined));
  let shown = $derived(pickedStations ?? sorted);
  let selectedStation = $derived($aprsSelected ? ($aprsStations.get($aprsSelected) ?? null) : null);

  // Bulletins: sofort bei neuen Nachrichten, Positionen der Absender und Alter im Takt der Liste.
  let ownCall = $derived(aprsOwnCall($settings));
  let bulletins = $derived.by(() => {
    void resortTick;
    const o = { ownCall, own, all: $aprsBulletinsAll, now: Date.now() };
    const rows = $aprsShownMessages;
    return untrack(() => bulletinSections(rows, { ...o, pos: (call) => $aprsStations.get(call)?.pos ?? null }));
  });
  /** Zähler am Reiter: immer nur der Umkreis, auch wenn gerade alle gezeigt werden. */
  let blnUnread = $derived.by(() => {
    void resortTick;
    const o = { ownCall, own, all: false, now: Date.now() };
    const rows = $aprsShownMessages;
    return untrack(() => bulletinUnread(bulletinSections(rows, { ...o, pos: (call) => $aprsStations.get(call)?.pos ?? null })));
  });
  let tabs = $derived([
    { id: "stations", icon: "pin", n: $heldObjects.length, warn: false },
    { id: "messages", icon: "bubble", n: $aprsUnread, warn: false },
    { id: "bulletins", icon: "megaphone", n: blnUnread.n + $heldBulletins.length, warn: blnUnread.warning },
  ] as const);

  /** Objektformular sichtbar: Klicks in die Karte setzen die Position. */
  let placing = $derived($objectDraft !== null && tab === "stations" && $aprsSideOpen);
  let rfUsable = $derived(framePorts($settings?.aprs?.tx_ports ?? [], $settings?.ports ?? []).length > 0);
  let netUsable = $derived(!!$settings?.aprs?.net_enabled);

  // NET-Zustand für Fußleiste und Gespräche.
  onMount(() => {
    void loadAprsNet();
    void loadAprsBeacon();
    const h = setInterval(() => resortTick++, RESORT_MS);
    return () => clearInterval(h);
  });

  // Verschwinden alle gewählten Stationen (Aufbewahrung abgelaufen), wieder alle zeigen.
  $effect(() => {
    if (pickedStations && pickedStations.length === 0) picked = null;
  });

  function select(key: string): void {
    aprsSelected.set(key);
  }

  /** Klick auf ein Symbol: derselbe Standort erneut → nächste Station (am Ende wieder die erste). */
  function pick(keys: string[]): void {
    const same = picked !== null && picked.length === keys.length && keys.every((k) => picked!.includes(k));
    if (same && picked) {
      const i = $aprsSelected ? picked.indexOf($aprsSelected) : -1;
      aprsSelected.set(picked[(i + 1) % picked.length] ?? keys[0]!);
      return;
    }
    picked = keys;
    aprsSelected.set(keys[0] ?? null);
    tab = "stations";
    // Zugeklappt: zum Anzeigen der Details wieder aufklappen.
    aprsSideOpen.set(true);
  }

  /** Klick in die freie Karte: Markierung, Details und Standort-Auswahl aufheben. */
  function clearPick(): void {
    picked = null;
    aprsSelected.set(null);
  }

  function openMessage(key: string): void {
    aprsPeer.set(key);
    tab = "messages";
  }

  function center(key: string): void {
    aprsSelected.set(key);
    const p = $aprsStations.get(key)?.pos;
    if (p) mapRef?.centerOn(p);
  }

  // ---- Breite der Seitenleiste: am Rand ziehen (oder Pfeil links/rechts, Doppelklick: Standard),
  // gespeichert wie die Spalten in MAIL. ----
  const SIDE = { min: 260, max: 720, std: 360 } as const;
  const SIDE_STEP = 20;
  const klemm = (w: number): number => Math.round(Math.min(SIDE.max, Math.max(SIDE.min, w)));
  let dragWidth = $state<number | undefined>(undefined);
  let width = $derived(klemm(dragWidth ?? $settings?.ui.aprs_side_width ?? SIDE.std));
  let drag: { x: number; w: number } | null = null;

  function dragStart(e: PointerEvent): void {
    if (e.button !== 0) return;
    e.preventDefault();
    drag = { x: e.clientX, w: width };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  }

  function dragMove(e: PointerEvent): void {
    if (!drag) return;
    // Seitenleiste rechts: nach links ziehen macht sie breiter.
    dragWidth = klemm(drag.w + drag.x - e.clientX);
  }

  function dragEnd(e: PointerEvent): void {
    if (!drag) return;
    drag = null;
    (e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId);
    saveWidth(width);
  }

  function dragKey(e: KeyboardEvent): void {
    const d = e.key === "ArrowLeft" ? SIDE_STEP : e.key === "ArrowRight" ? -SIDE_STEP : 0;
    if (!d) return;
    e.preventDefault();
    saveWidth(klemm(width + d));
  }

  function saveWidth(w: number): void {
    dragWidth = w;
    void changeSettings((x) => ({ ...x, ui: { ...x.ui, aprs_side_width: w } })).finally(() => {
      dragWidth = undefined;
    });
  }
</script>

<section class="aprs" style:grid-template-columns={$aprsSideOpen ? `minmax(0, 1fr) 6px ${width}px` : "minmax(0, 1fr)"}>
  <AprsMap
    bind:this={mapRef}
    bind:query
    stations={all}
    selected={$aprsSelected}
    {own}
    onpick={pick}
    onclear={clearPick}
    {placing}
    sideOpen={$aprsSideOpen}
    ontoggleside={() => aprsSideOpen.update((o) => !o)}
    unread={$aprsUnread}
    onmessage={(key) => {
      aprsSideOpen.set(true);
      openMessage(key);
    }}
  />
  {#if $aprsSideOpen}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="split"
    role="separator"
    aria-orientation="vertical"
    aria-label={$t("aprs_side_resize")}
    aria-valuenow={width}
    aria-valuemin={SIDE.min}
    aria-valuemax={SIDE.max}
    tabindex="0"
    onpointerdown={dragStart}
    onpointermove={dragMove}
    onpointerup={dragEnd}
    onpointercancel={dragEnd}
    onkeydown={dragKey}
    ondblclick={() => saveWidth(SIDE.std)}
  ></div>
  <aside class="side">
    {#if !placing}<StationDetail station={selectedStation} {own} oncenter={center} onmessage={openMessage} />{/if}
    <!-- Platz ist knapp: nur der aktive Reiter zeigt seinen Namen, die anderen Symbol und Zähler. -->
    <div class="tabs" role="tablist">
      {#each tabs as x (x.id)}
        {@const name = $t(`aprs_tab_${x.id}`)}
        <button
          type="button"
          role="tab"
          data-testid={`aprs-tab-${x.id}`}
          aria-selected={tab === x.id}
          title={name}
          aria-label={x.n ? `${name}, ${fill($t("aprs_tab_unread"), { n: String(x.n) })}` : name}
          onclick={() => (tab = x.id)}
          ><Icon name={x.icon} />{#if tab === x.id}<span class="name">{name}</span>{#if x.id === "stations"}<span class="n">{all.length}</span>{/if}{/if}{#if x.n}<span
              class="badge"
              class:warn={x.warn}>{x.n > 999 ? "999+" : x.n}</span
            >{/if}</button
        >
      {/each}
    </div>
    {#if tab === "stations" && $objectDraft}
      <AprsObjectForm draft={$objectDraft} {own} {rfUsable} {netUsable} />
    {:else if tab === "stations"}
      <AprsOwnObjects {rfUsable} onshow={(p) => mapRef?.centerOn(p)} />
      {#if picked}
        <div class="pickbar" data-testid="aprs-pickbar">
          <span>{picked.length === 1 ? $t("aprs_picked_one") : fill($t("aprs_picked_many"), { n: String(picked.length) })}</span>
          <button type="button" class="link" data-testid="aprs-show-all" onclick={() => (picked = null)}>{$t("aprs_show_all")}</button>
        </div>
      {/if}
      <StationList stations={shown} {own} selected={$aprsSelected} bind:sortKey bind:way onselect={select} oncenter={center} />
    {:else if tab === "bulletins"}
      <AprsBulletins sections={bulletins} hasOwn={own !== null} onselect={center} />
    {:else}
      <AprsMessages />
    {/if}
  </aside>
  {/if}
  <AprsBeaconBar />
</section>

<style>
  .pickbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 5px 12px;
    font-size: 12px;
    color: var(--muted);
    background: var(--accent-soft);
    border-bottom: 1px solid var(--line);
  }
  .pickbar .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent);
    font-size: 12px;
    cursor: pointer;
  }
  .aprs {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    height: 100%;
    min-height: 0;
    background: var(--surface);
  }
  .split {
    cursor: col-resize;
    background: var(--line);
    border-left: 2px solid var(--surface);
    border-right: 3px solid var(--surface);
  }
  .split:hover,
  .split:focus-visible {
    background: var(--accent);
    outline: none;
  }
  .side {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    background: var(--surface);
  }
  .tabs {
    display: flex;
    border-bottom: 1px solid var(--line);
    flex: none;
  }
  .tabs button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    flex: 0 0 auto;
    min-width: 58px;
    white-space: nowrap;
    border: 0;
    background: transparent;
    padding: 8px;
    cursor: pointer;
    color: var(--muted);
    border-bottom: 2px solid transparent;
    font-weight: 600;
    font-size: 13px;
  }
  .tabs button[aria-selected="true"] {
    flex: 1 1 auto;
    min-width: 0;
    color: var(--accent);
    border-bottom-color: var(--accent);
  }
  .tabs .n {
    font-weight: 400;
    color: var(--faint);
  }
  .tabs .badge.warn {
    background: var(--err);
    color: var(--surface);
  }
</style>
