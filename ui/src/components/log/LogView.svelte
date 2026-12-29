<script lang="ts">
  import { errText } from "../../lib/engineText";
  import { onMount, untrack } from "svelte";
  import { get } from "svelte/store";
  import { t, fill, lang } from "../../lib/i18n";
  import { dateStyle, fmtDate, fmtTimeSec } from "../../lib/datetime";
  import { queryLog, storeStatus, type EndReason, type LogEntry, type LogFilter } from "../../lib/api";
  import { formatBytes, formatDuration } from "../../lib/format";
  import { logCallFilter, logTick, sessions, settings, stationFocus, view } from "../../lib/stores";
  import { ownCallList } from "../../lib/ownCalls";
  import { aprsSelected, aprsStations, mapView } from "../../lib/aprs";
  import { fmtCoord, units } from "../../lib/units";

  type Dir = "all" | "out" | "in";
  type Range = "30" | "7" | "all";
  const LIMIT = 500;
  const TAG_MS = 86_400_000;
  const POLL_MS = 5000;
  /** Das Journal schreibt asynchron: nach einem Ereignis noch einmal nachfragen. */
  const NACH_MS = 1000;
  /** Suche erst abschicken, wenn so lange nicht mehr getippt wurde. */
  const SUCHE_MS = 250;

  /** Text im Suchfeld. */
  let query = $state(get(logCallFilter));
  /** Abgefragter Suchtext: folgt `query` nach `SUCHE_MS` Ruhe (Sprung von außen sofort). */
  let suche = $state(untrack(() => query));
  let dir = $state<Dir>("all");
  let range = $state<Range>("30");
  /** Eigenes Grundrufzeichen; leer = alle. */
  let eigenes = $state("");
  const eigene = $derived(ownCallList($settings));
  let items = $state<LogEntry[]>([]);
  /** Grund, warum das Protokoll nicht zur Verfügung steht; `null` = nutzbar. */
  let storeErr = $state<string | null>(null);
  let loadErr = $state("");
  let bereit = $state(false);
  /** Aktuelle Zeit für laufende Verbindungen (Dauer); jede Sekunde und mit jeder Abfrage erneuert. */
  let jetzt = $state(Date.now());
  let ladeNr = 0;

  const hatLaufende = $derived(items.some((e) => e.end === null));
  /** Eine Sitzung ist offen, ihr Eintrag kann aber noch fehlen (Journal schreibt verzögert). */
  const hatLive = $derived($sessions.some((x) => x.state !== "Disconnected"));

  async function laden(): Promise<void> {
    const n = ++ladeNr;
    const filter: LogFilter = {
      call: suche.trim(),
      own_call: eigenes,
      direction: dir === "all" ? null : dir === "in",
      since_ms: range === "all" ? null : Date.now() - (range === "7" ? 7 : 30) * TAG_MS,
      limit: LIMIT,
    };
    try {
      const l = await queryLog(filter);
      if (n !== ladeNr) return;
      items = l;
      jetzt = Date.now();
      loadErr = "";
    } catch (e) {
      if (n === ladeNr) loadErr = fill($t("log_load_failed"), { error: errText(e) });
    }
  }

  onMount(() => {
    storeStatus()
      .then((e) => {
        storeErr = e === null ? null : errText(e);
        bereit = true;
      })
      .catch((e) => {
        storeErr = errText(e);
        bereit = true;
      });
    return () => {
      ladeNr++;
    };
  });

  // Abfrage bei Änderung von Filter oder Protokoll (Sitzung geöffnet/getrennt).
  $effect(() => {
    if (!bereit || storeErr !== null) return;
    void [suche, eigenes, dir, range, $logTick];
    untrack(() => void laden());
  });

  // Gewähltes Rufzeichen gelöscht: wieder alle.
  $effect(() => {
    if (eigenes && !eigene.includes(eigenes)) eigenes = "";
  });

  // Getippter Suchtext: erst nach kurzer Ruhe abfragen, nicht bei jeder Taste.
  $effect(() => {
    const q = query;
    if (q === untrack(() => suche)) return;
    const h = setTimeout(() => (suche = q), SUCHE_MS);
    return () => clearTimeout(h);
  });

  // Rufzeichenfilter von außen (Stationsansicht): sofort abfragen.
  $effect(() => {
    const c = $logCallFilter;
    untrack(() => {
      if (c !== query) {
        query = c;
        suche = c;
      }
    });
  });

  // Eine zweite Abfrage kurz nach jedem Ereignis, falls der Eintrag beim ersten Mal noch fehlte.
  let letzterTick = get(logTick);
  $effect(() => {
    const n = $logTick;
    if (n === letzterTick) return;
    letzterTick = n;
    const h = setTimeout(() => {
      if (bereit && storeErr === null) void laden();
    }, NACH_MS);
    return () => clearTimeout(h);
  });

  // Dauer laufender Verbindungen sekündlich weiterzählen (ohne neue Abfrage).
  $effect(() => {
    if (!hatLaufende) return;
    const h = setInterval(() => (jetzt = Date.now()), 1000);
    return () => clearInterval(h);
  });

  // Solange laufende Verbindungen sichtbar oder Sitzungen offen sind, regelmäßig neu abfragen.
  $effect(() => {
    if (!hatLaufende && !hatLive) return;
    const h = setInterval(() => void laden(), POLL_MS);
    return () => clearInterval(h);
  });

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  const datum = (ms: number) => fmtDate(ms, stil);
  const zeit = (ms: number) => fmtTimeSec(ms, stil);
  const dauer = (e: LogEntry) =>
    formatDuration(e.connected_ms === null ? null : (e.ended_ms ?? jetzt) - e.connected_ms);
  const kette = (e: LogEntry) => (e.visits.length ? `${e.remote} › ${e.visits.join(", ")}` : e.remote);

  function endKlasse(end: EndReason | null): string {
    if (end === "Timeout" || end === "TestAlarm") return "to";
    if (end === "Refused" || end === "Aborted" || end === "Emergency") return "err";
    return "";
  }

  /** Notfallmeldung über APRS: keine Verbindung, eigene Farbe. */
  const notfall = (e: LogEntry): boolean => e.end === "Emergency" || e.end === "TestAlarm";

  /** Eigenes APRS-Objekt gesetzt oder gelöscht. */
  const objekt = (e: LogEntry): boolean => e.end === "Object" || e.end === "ObjectRemoved";

  /** Eigene Bulletins und Objekte: ebenfalls keine Verbindung. */
  const ohneVerbindung = (e: LogEntry): boolean => notfall(e) || objekt(e) || e.end === "Bulletin";

  function oeffnen(e: LogEntry): void {
    if (e.end === "Bulletin") {
      view.set("aprs");
      return;
    }
    if (notfall(e) || objekt(e)) {
      if (!e.pos) return;
      mapView.center = e.pos;
      mapView.zoom = 14;
      aprsSelected.set([e.remote, `obj:${e.remote}`].find((k) => $aprsStations.has(k)) ?? null);
      view.set("aprs");
      return;
    }
    stationFocus.set({ call: e.visits.length ? e.visits[e.visits.length - 1] : e.remote });
    view.set("stations");
  }
</script>

<section class="view v-protokoll" data-view="log">
  {#if storeErr !== null}
    <p class="note" role="alert" style="margin:20px">{fill($t("log_unavailable"), { error: storeErr })}</p>
  {:else}
    <div class="toolbar">
      <h2 class="page-h">{$t("log_title")}</h2>
      <div class="grow"></div>
      <input
        type="search"
        aria-label={$t("log_search")}
        placeholder={$t("log_search")}
        bind:value={query}
        oninput={() => logCallFilter.set(query)}
      />
      <select data-log-call aria-label={$t("log_own_call")} bind:value={eigenes}>
        <option value="">{$t("log_own_all")}</option>
        {#each eigene as c (c)}<option value={c}>{c}</option>{/each}
      </select>
      <select aria-label={$t("log_dir_label")} bind:value={dir}>
        <option value="all">{$t("log_alldir")}</option>
        <option value="out">{$t("log_out")}</option>
        <option value="in">{$t("log_in")}</option>
      </select>
      <select aria-label={$t("log_range_label")} bind:value={range}>
        <option value="30">{$t("log_30")}</option>
        <option value="7">{$t("log_7")}</option>
        <option value="all">{$t("log_allt")}</option>
      </select>
    </div>
    <div class="tablewrap">
      {#if loadErr}<p class="note" role="alert" style="margin:12px 18px">{loadErr}</p>{/if}
      <table>
        <thead>
          <tr>
            <th>{$t("log_th_date")}</th><th>{$t("log_th_start")}</th><th>{$t("log_th_dur")}</th>
            <th>{$t("log_th_peer")}</th><th>{$t("log_th_dir")}</th><th>{$t("log_th_port")}</th>
            <th>{$t("log_th_traffic")}</th><th>{$t("log_th_end")}</th>
          </tr>
        </thead>
        <tbody>
          {#each items as e (e.id)}
            <!-- Zeilenklick als Mausabkürzung; per Tastatur dient der Knopf in der Gegenstelle. -->
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
            <tr class:emg={e.end === "Emergency"} class:emgtest={e.end === "TestAlarm"} onclick={() => oeffnen(e)}>
              <td class="m">{datum(e.started_ms)}</td>
              <td class="m">{zeit(e.started_ms)}</td>
              <td class="m">{dauer(e)}</td>
              <td class="m"
                ><button
                  type="button"
                  class="linkbtn"
                  onclick={(ev) => {
                    ev.stopPropagation();
                    oeffnen(e);
                  }}>{kette(e)}</button
                >{#if ohneVerbindung(e)}<div class="emgnote">{#if e.note}<b>{e.note}</b>{/if}{#if e.pos}<span>{fmtCoord(e.pos, $units.coord)}</span>{/if}</div>{/if}</td
              >
              <td>{e.incoming ? $t("dir_in") : $t("dir_out")}</td>
              <td>{e.port_name}</td>
              <td class="m">{#if !ohneVerbindung(e)}{formatBytes(e.rx_bytes)} / {formatBytes(e.tx_bytes)}{/if}</td>
              <td
                ><span class="endst {endKlasse(e.end)}"
                  >{e.end === null ? $t("log_running") : $t(`log_end_${e.end}`)}</span
                ></td
              >
            </tr>
          {/each}
        </tbody>
      </table>
      {#if bereit && items.length === 0 && !loadErr}
        <p class="note" style="margin:16px 18px">{$t("log_empty")}</p>
      {/if}
    </div>
  {/if}
</section>

<style>
  /* Notfallmeldung rot, Probealarm orange hinterlegt; der Balken links hilft auch ohne Farbsehen. */
  tr.emg {
    --c: var(--err);
  }
  tr.emgtest {
    --c: var(--warn);
  }
  tr.emg,
  tr.emgtest {
    background: color-mix(in srgb, var(--c) 16%, transparent);
  }
  tr.emg:hover,
  tr.emgtest:hover {
    background: color-mix(in srgb, var(--c) 24%, transparent);
  }
  tr.emg td:first-child,
  tr.emgtest td:first-child {
    box-shadow: inset 4px 0 0 var(--c);
  }
  tr.emg :global(.endst),
  tr.emgtest :global(.endst) {
    font-weight: 700;
  }
  .emgnote {
    display: flex;
    flex-wrap: wrap;
    gap: 0 10px;
    font-size: 12px;
  }
  .emgnote b {
    font-family: var(--font-ui);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
</style>
