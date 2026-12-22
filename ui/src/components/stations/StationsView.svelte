<script module lang="ts">
  /** Zuletzt gezeigter Kontakt, Suche und Filter: gelten wieder, wenn man aus einer anderen Ansicht zurückkehrt. */
  const merk: { call: string | null; query: string; filter: string } = { call: null, query: "", filter: "all" };

  /** Nur für Tests: Gedächtnis der Ansicht leeren. */
  export function resetStationsMemory(): void {
    merk.call = null;
    merk.query = "";
    merk.filter = "all";
  }
</script>

<script lang="ts">
  import { errText } from "../../lib/engineText";
  import { onMount, tick, untrack } from "svelte";
  import Icon from "../Icon.svelte";
  import StationForm from "./StationForm.svelte";
  import PeerKeys from "./PeerKeys.svelte";
  import NewConnectionDialog from "../NewConnectionDialog.svelte";
  import { t, fill } from "../../lib/i18n";
  import { deleteStation, listStations, stationInfo, storeStatus, type Station, type StationKind } from "../../lib/api";
  import { KIND_ICON, kindClass } from "../../lib/stationKind";
  import { invalidate } from "../../lib/stationCache";
  import { dialog, logCallFilter, onDirectoryChanged, stationFocus, view } from "../../lib/stores";

  type Filter = "all" | StationKind;
  const FILTER: Filter[] = ["all", "User", "Mailbox", "Digi"];
  const ICON = KIND_ICON;

  let query = $state(merk.query);
  let filter = $state<Filter>(FILTER.includes(merk.filter as Filter) ? (merk.filter as Filter) : "all");
  let items = $state<Station[]>([]);
  /** Grund, warum das Verzeichnis nicht zur Verfügung steht; `null` = nutzbar. */
  let storeErr = $state<string | null>(null);
  let loadErr = $state("");
  /** Angezeigte Station (bearbeitbar) oder `null`; `neu` öffnet das leere Formular. */
  let current = $state<Station | null>(null);
  let neu = $state<{ call: string; template?: Station; path?: string } | null>(null);
  let gespeichert = $state(false);
  let fragen = $state(false);
  let delErr = $state("");
  let delBtn = $state<HTMLButtonElement>();
  let nein = $state<HTMLButtonElement>();
  let formKey = $state(0);
  /** Formular hat ungespeicherte Änderungen (meldet `StationForm`). */
  let formGeaendert = false;
  /** Wartender Wechsel, solange die Rückfrage „Änderungen verwerfen?“ offen ist. */
  let wechselFrage = $state<(() => void) | null>(null);
  let wechselNein = $state<HTMLButtonElement>();
  let ladeNr = 0;
  let waehlNr = 0;

  async function laden(): Promise<void> {
    merk.query = query;
    merk.filter = filter;
    const n = ++ladeNr;
    try {
      const l = await listStations(query.trim(), filter === "all" ? null : filter);
      if (n !== ladeNr) return;
      items = l;
      loadErr = "";
    } catch (e) {
      if (n === ladeNr) loadErr = errText(e);
    }
  }

  /** Wechsel des Formulars; mit ungespeicherten Änderungen erst nach Rückfrage. */
  function mitRueckfrage(f: () => void): void {
    if (formGeaendert) {
      wechselFrage = f;
      // Wie die Lösch-Rückfrage: Fokus auf „Abbrechen“.
      void tick().then(() => wechselNein?.focus());
    } else {
      wechselFrage = null;
      f();
    }
  }

  function wechselTaste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.stopPropagation();
      wechselFrage = null;
    }
  }

  function wechselJa(): void {
    const f = wechselFrage;
    wechselFrage = null;
    formGeaendert = false;
    f?.();
  }

  function zeigen(s: Station | null, neuCall: string | null = null, template?: Station, path?: string): void {
    waehlNr++;
    wechselFrage = null;
    formGeaendert = false;
    current = s;
    merk.call = s?.call ?? null;
    neu = neuCall === null ? null : { call: neuCall, template, path };
    gespeichert = false;
    fragen = false;
    delErr = "";
    formKey++;
  }

  function anlegen(call = "", template?: Station, path?: string): void {
    zeigen(null, call, template, path);
  }

  function gespeichertUebernehmen(s: Station): void {
    zeigen(s);
    gespeichert = true;
    void laden();
  }

  async function fokussieren(f: { call: string; create?: boolean; template?: Station; path?: string }): Promise<void> {
    if (f.create) {
      anlegen(f.call, f.template, f.path);
      return;
    }
    // Die Liste soll die Zielstation enthalten können: Suche und Filter zurücksetzen.
    query = "";
    filter = "all";
    void laden();
    const n = ++waehlNr;
    try {
      // Zuordnungsregel wie in Info-Spalte und Protokoll: OE5DXL-7 findet OE5DXL.
      const s = (await stationInfo(f.call)).station;
      if (n !== waehlNr) return;
      if (s) zeigen(s);
      else anlegen(f.call);
    } catch (e) {
      if (n === waehlNr) loadErr = errText(e);
    }
  }

  /** Zurück in die Kontakte: den zuletzt gezeigten Kontakt wieder zeigen und in der Liste fokussieren. */
  async function wiederherstellen(call: string): Promise<void> {
    const n = ++waehlNr;
    await laden();
    if (n !== waehlNr) return;
    let s = items.find((x) => x.call === call) ?? null;
    if (!s) {
      // Durch Suche/Filter ausgeblendet: trotzdem zeigen (genauer Treffer, sonst gelöscht).
      try {
        const st = (await stationInfo(call)).station;
        s = st && st.call === call ? st : null;
      } catch {
        s = null;
      }
    }
    if (n !== waehlNr || !s) return;
    zeigen(s);
    await tick();
    const el = document.querySelector<HTMLButtonElement>('.v-stationen .sitem[aria-current="true"]');
    el?.scrollIntoView?.({ block: "nearest" });
    el?.focus();
  }

  /** Ein Sprung aus einer anderen Ansicht hat Vorrang vor dem Wiederherstellen. */
  let gesprungen = false;

  // Sprung aus anderen Ansichten (Protokoll, Infospalte, Rufzeichenmenü).
  $effect(() => {
    const f = $stationFocus;
    if (!f) return;
    gesprungen = true;
    stationFocus.set(null);
    untrack(() => mitRueckfrage(() => void fokussieren(f)));
  });

  onMount(() => {
    storeStatus()
      .then((e) => {
        storeErr = e === null ? null : errText(e);
        if (e !== null) return;
        if (!gesprungen && merk.call) void wiederherstellen(merk.call);
        else void laden();
      })
      .catch((e) => (storeErr = errText(e)));
    // Übernommene Stationsdaten einer hamterm-Gegenstelle: Liste neu laden (das offene Formular bleibt).
    return onDirectoryChanged(() => {
      if (storeErr === null) void laden();
    });
  });

  function verbinden(s: Station): void {
    // Dialog hier öffnen; ins Terminal (zum neuen Tab) erst nach erfolgreichem Verbinden.
    dialog.set({ open: true, remote: s.call, ...(s.preferred_port !== null ? { port: s.preferred_port } : {}) });
  }

  function imProtokoll(s: Station): void {
    logCallFilter.set(s.call);
    view.set("log");
  }

  async function rueckfrage(): Promise<void> {
    fragen = true;
    delErr = "";
    await tick();
    nein?.focus();
  }

  async function abbrechen(): Promise<void> {
    fragen = false;
    await tick();
    delBtn?.focus();
  }

  async function loeschen(): Promise<void> {
    if (!current) return;
    try {
      await deleteStation(current.call);
      invalidate();
      zeigen(null);
      void laden();
    } catch (e) {
      delErr = fill($t("sv_delete_failed"), { error: errText(e) });
    }
  }

  function askTaste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.stopPropagation();
      void abbrechen();
    }
  }
</script>

<section class="view v-stationen" data-view="stations">
  {#if storeErr !== null}
    <p class="note sv-note" role="alert" style="margin:20px">{fill($t("sv_unavailable"), { error: storeErr })}</p>
  {:else}
    <div class="slist">
      <div class="slist-head">
        <div style="display:flex;align-items:center;gap:10px">
          <h2 style="flex:1">{$t("sv_title")}</h2>
          <button type="button" class="btn sm" onclick={() => mitRueckfrage(() => anlegen())}
            ><Icon name="plus" small /><span>{$t("sv_new")}</span></button
          >
        </div>
        <input
          type="search"
          aria-label={$t("sv_search")}
          placeholder={$t("sv_search")}
          bind:value={query}
          oninput={() => void laden()}
        />
        <div class="seg" role="group" aria-label={$t("sv_filter")} style="justify-self:start">
          {#each FILTER as f (f)}
            <button
              type="button"
              aria-pressed={filter === f}
              onclick={() => {
                filter = f;
                void laden();
              }}>{f === "all" ? $t("sv_all") : $t(`sv_kind_${f}`)}</button
            >
          {/each}
        </div>
      </div>
      <div class="sitems">
        {#if loadErr}
          <p class="note" role="alert" style="margin:12px">{fill($t("sv_load_failed"), { error: loadErr })}</p>
        {:else}
          {#each items as s (s.call)}
            <button
              type="button"
              class="sitem"
              aria-current={current?.call === s.call}
              onclick={() => mitRueckfrage(() => zeigen(s))}
            >
              <span class="avatar {kindClass(s.kind)}"><Icon name={ICON[s.kind]} /></span>
              <span class="c">{s.call}</span>
              <span class="r">{$t(`sv_kind_${s.kind}`)}</span>
              <span class="n">{[s.name, s.qth].filter(Boolean).join(" · ")}</span>
              <span class="r">{s.locator}</span>
            </button>
          {:else}
            <div class="empty">{$t("sv_empty")}</div>
          {/each}
        {/if}
      </div>
    </div>
    <div class="sdetail">
      {#if wechselFrage}
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div class="confirm" role="alertdialog" aria-label={$t("sv_discard")} tabindex="-1" onkeydown={wechselTaste} style="max-width:820px;margin-bottom:12px">
          <Icon name="info" small /><span>{$t("sv_confirm_unsaved")}</span>
          <button type="button" class="btn sm ghost" data-action="unsaved-no" bind:this={wechselNein} onclick={() => (wechselFrage = null)}>{$t("cancel")}</button>
          <button type="button" class="btn sm danger" data-action="unsaved-yes" onclick={wechselJa}>{$t("sv_discard")}</button>
        </div>
      {/if}
      {#if neu || current}
        {@const k = current?.kind ?? "User"}
        <div class="inf-head" style="max-width:820px">
          <div class="avatar {kindClass(k)}"><Icon name={ICON[k]} /></div>
          <div style="flex:1;min-width:0">
            <div class="inf-call">{current?.call ?? $t("sv_form_new")}</div>
            {#if current}<div class="inf-name">{[current.name, current.qth].filter(Boolean).join(" · ")}</div>{/if}
          </div>
          {#if current}
            <button type="button" class="btn primary" onclick={() => current && verbinden(current)}
              ><Icon name="plug" small /><span>{$t("connect")}</span></button
            >
          {/if}
        </div>
        {#if current}
          <div class="chips">
            <span class="chip {kindClass(k)}">{$t(`sv_kind_${k}`)}</span>
            {#if gespeichert}<span class="chip acc" role="status">{$t("sv_saved")}</span>{/if}
          </div>
        {/if}
        {#key formKey}
          <StationForm
            station={current}
            initialCall={neu?.call ?? ""}
            template={neu?.template ?? null}
            initialPath={neu?.path ?? ""}
            onsaved={gespeichertUebernehmen}
            oncancel={neu ? () => zeigen(null) : undefined}
            ondirty={(d) => (formGeaendert = d)}
          />
        {/key}
        {#if current}
          <PeerKeys call={current.call} />
          <div class="actions">
            <button type="button" class="btn ghost" onclick={() => current && imProtokoll(current)}
              ><Icon name="log" small /><span>{$t("sv_show_log")}</span></button
            >
            <button type="button" class="btn danger" bind:this={delBtn} onclick={rueckfrage}
              ><Icon name="trash" small /><span>{$t("sv_delete")}</span></button
            >
          </div>
          {#if fragen}
            <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
            <div class="card" role="alertdialog" aria-label={$t("sv_delete")} aria-describedby="sv-del-text" tabindex="-1" onkeydown={askTaste}>
              <p id="sv-del-text">{fill($t("sv_delete_ask"), { call: current.call })}</p>
              <div class="actions">
                <button type="button" class="btn danger" onclick={loeschen}>{$t("sv_delete_yes")}</button>
                <button type="button" class="btn ghost" bind:this={nein} onclick={abbrechen}>{$t("cancel")}</button>
              </div>
            </div>
          {/if}
          {#if delErr}<p class="form-error" role="alert">{delErr}</p>{/if}
        {/if}
      {:else}
        <div class="empty">{$t("sv_pick")}</div>
      {/if}
    </div>
  {/if}
  <NewConnectionDialog onconnected={() => view.set("terminal")} />
</section>
