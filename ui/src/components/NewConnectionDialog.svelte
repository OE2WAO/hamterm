<script lang="ts">
  import { portOn } from "../lib/portStatus";
  import { allProfiles, defaultProfile, profileById, profileForLocal, profileLabel } from "../lib/ownCalls";
  import HelpButton from "./HelpButton.svelte";
  import Icon from "./Icon.svelte";
  import { dialogPages } from "../lib/help";
  import { t, fill } from "../lib/i18n";
  import { connect, listStations, previewSsid, queryLog, type LogEntry, type SessionId, type SsidPreview, type Station } from "../lib/api";
  import { buildSuggestions, recentOutgoing, suggestPort, type CallSuggestion } from "../lib/callSuggest";
  import { activateWhenOpen, dialog, lastError, replaceSession, sessions, settings } from "../lib/stores";
  import { engineText, errText } from "../lib/engineText";
  import { firstHop, firstHopHasDigis } from "../lib/path";

  let {
    onconnected,
  }: {
    /** Nach erfolgreichem Verbindungsaufbau (z. B. Wechsel ins Terminal aus der Stationsansicht). */
    onconnected?: (id: SessionId) => void;
  } = $props();

  let remote = $state("");
  /** Pfad (Digipeater und Knoten); vorbelegt aus der Vorgabe bzw. dem Kontakt der Gegenstelle. */
  let pfad = $state("");
  /** Pfad kam aus der Vorgabe oder wurde von Hand geändert: nicht mehr aus dem Kontakt übernehmen. */
  let pfadFest = false;
  /** Gespeicherte Pfade der zuletzt gefundenen Kontakte (Rufzeichen → Pfad). */
  let pfade = $state<Record<string, string>>({});
  let portWahl: number | null = $state(null);
  /** Gewählte Unterkonfiguration („Von“); `null` = Vorauswahl. */
  let profilWahl: number | null = $state(null);
  let vorschau = $state<SsidPreview | null>(null);
  let fehler = $state("");
  let laeuft = $state(false);
  let stationen = $state<Station[]>([]);
  /** Zuletzt ausgehend angerufene Rufzeichen (Verbindungsprotokoll). */
  let zuletztGerufen = $state<string[]>([]);
  /** Ausgehende Einträge des Verbindungsprotokolls (für den Port-Vorschlag). */
  let protokoll = $state<LogEntry[]>([]);
  /** Liste unter dem Feld sichtbar (nach Klick ins Feld oder Tippen). */
  let listeOffen = $state(false);
  let markiert = $state(-1);
  let sucheNr = 0;
  /** Gerade aus den Vorschlägen gewähltes Rufzeichen: dafür keine neue Suche. */
  let gewaehlt = "";
  /** Gewählt ohne Angabe eines Ports (zuletzt angerufen, Schnellauswahl): Kontakt nachschlagen. */
  let nachschlagen = false;
  let auswahlNr = $state(0);
  let letzteOffen = false;
  let zaehler = 0;

  // Nur eingeschaltete Ports; ein ausgeschalteter Vorzugsport fällt auf den ersten an.
  let alle = $derived($settings?.ports ?? []);
  let aktive = $derived(alle.filter(portOn));
  // „Von“ bietet nur Unterkonfigurationen mit mindestens einem eingeschalteten Port.
  let vonListe = $derived(
    allProfiles($settings).filter((x) => x.profile.ports.some((id) => aktive.some((p) => p.id === id))),
  );
  // Vorauswahl: Rufzeichen der letzten ausgehenden Verbindung zu dieser Gegenstelle, sonst Standard, sonst erste.
  let logProfil = $derived.by(() => {
    const e = protokoll
      .filter((x) => x.remote.toUpperCase() === remoteNorm)
      .reduce<LogEntry | undefined>((m, x) => (!m || x.started_ms > m.started_ms ? x : m), undefined);
    const id = e?.local ? profileForLocal($settings, e.local) : null;
    return id !== null && vonListe.some((x) => x.profile.id === id) ? id : null;
  });
  let profilId = $derived.by(() => {
    if (profilWahl !== null && vonListe.some((x) => x.profile.id === profilWahl)) return profilWahl;
    if (logProfil !== null) return logProfil;
    const std = defaultProfile($settings)?.profile.id;
    if (std !== undefined && vonListe.some((x) => x.profile.id === std)) return std;
    return vonListe[0]?.profile.id ?? null;
  });
  let profil = $derived(profilId === null ? undefined : profileById($settings, profilId));
  // Die Ports richten sich nach dem gewählten „Von“.
  let ports = $derived(aktive.filter((p) => profil?.profile.ports.includes(p.id)));
  const gibtPort = (id: number | null): id is number => id !== null && ports.some((p) => p.id === id);
  // Ohne Vorgabe bzw. Wahl des Nutzers: Port aus Stationsverzeichnis bzw.
  // letzter zustande gekommener Verbindung zu genau diesem Rufzeichen.
  let portVorschlag = $derived(suggestPort(remote, protokoll, stationen));
  let portId = $derived(
    gibtPort(portWahl) ? portWahl : gibtPort(portVorschlag) ? portVorschlag : (ports[0]?.id ?? null),
  );
  // Externes Modem: der erste Schritt ohne Digipeater (wie die Engine).
  let modemPort = $derived(ports.find((p) => p.id === portId && p.kind?.type === "external_modem"));
  let digiFehler = $derived(
    modemPort && firstHopHasDigis(pfad) ? engineText(`Port ${modemPort.name} ist ein Modemport: keine Digipeater möglich`, $t) : "",
  );
  let remoteNorm = $derived(remote.trim().toUpperCase());
  let zuletzt = $derived(
    [...new Set($sessions.map((s) => s.remote))].slice(-6).reverse(),
  );

  // Beim Öffnen Felder zurücksetzen und Vorbelegung übernehmen.
  $effect(() => {
    const offen = $dialog.open;
    if (offen && !letzteOffen) {
      remote = $dialog.remote;
      gewaehlt = "";
      listeOffen = false;
      markiert = -1;
      // Ohne Protokoll (Fehler) bleibt die Liste leer; der Dialog funktioniert weiter.
      Promise.resolve()
        .then(() => queryLog({ direction: false, limit: 200 }))
        .then((l) => {
          protokoll = l;
          zuletztGerufen = recentOutgoing(l);
        })
        .catch(() => {
          protokoll = [];
          zuletztGerufen = [];
        });
      portWahl = $dialog.port ?? null;
      profilWahl = $dialog.profile ?? null;
      pfad = $dialog.path ?? "";
      pfade = {};
      pfadFest = $dialog.path !== undefined;
      fehler = "";
      laeuft = false;
      vorschau = null;
    }
    letzteOffen = offen;
  });

  // Hinweis auf die SSID kommt vom Backend (feste SSID oder automatisch nächste freie).
  $effect(() => {
    // Die Engine wählt die SSID gegen die Station des ersten Schritts (erster Knoten bzw. Ziel).
    const r = remoteNorm ? firstHop(pfad, remoteNorm) : "";
    const p = portId;
    const pr = profilId;
    const offen = $dialog.open;
    const n = ++zaehler;
    if (!offen || !r || p === null || pr === null) {
      vorschau = null;
      return;
    }
    previewSsid(r, pr)
      .then((v) => {
        if (n === zaehler) vorschau = v;
      })
      .catch(() => {
        if (n === zaehler) vorschau = null;
      });
  });

  // Vorschläge aus dem Stationsverzeichnis; ohne Datenbank bleibt die Liste leer.
  $effect(() => {
    const q = remoteNorm;
    const offen = $dialog.open;
    const n = ++sucheNr;
    // Auch dieselbe Station noch einmal gewählt: neu nachschlagen.
    void auswahlNr;
    if (!offen || q.length < 2 || (q === gewaehlt && !nachschlagen)) {
      stationen = [];
      return;
    }
    listStations(q, null)
      .then((l) => {
        pfade = { ...pfade, ...Object.fromEntries(l.map((x) => [x.call.toUpperCase(), x.path ?? ""])) };
        if (n === sucheNr) stationen = l;
      })
      .catch(() => {
        if (n === sucheNr) stationen = [];
      });
  });

  // Gespeicherter Pfad des Kontakts zur Gegenstelle (aus den Vorschlägen; änderbar, gilt nur für diese Verbindung).
  $effect(() => {
    const p = pfade[remoteNorm];
    if (!$dialog.open || pfadFest) return;
    pfad = p ?? "";
  });

  let vorschlaege = $derived<CallSuggestion[]>(
    listeOffen && (remoteNorm === "" || remoteNorm !== gewaehlt) ? buildSuggestions(remoteNorm, zuletztGerufen, stationen) : [],
  );
  // Neue Liste: nichts markiert. Erst Pfeiltasten markieren; Enter ohne
  // Markierung verbindet mit dem eingetippten Rufzeichen.
  $effect(() => {
    vorschlaege;
    markiert = -1;
  });

  /** Andere Gegenstelle gewählt: Pfad und Port kommen aus deren Kontakt, nicht mehr von der vorigen. */
  function uebernehmen(call: string, port: number | null): void {
    gewaehlt = call.toUpperCase();
    remote = call;
    portWahl = port;
    nachschlagen = port === null;
    auswahlNr++;
    pfadFest = false;
    pfad = pfade[gewaehlt] ?? "";
    listeOffen = false;
  }

  function waehlen(s: CallSuggestion): void {
    uebernehmen(s.call, s.port);
    document.getElementById("nc-call")?.focus({ preventScroll: true });
  }

  function feldTaste(e: KeyboardEvent): void {
    if (e.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!listeOffen || !vorschlaege.length) {
        gewaehlt = "";
        listeOffen = true;
        return;
      }
      const n = vorschlaege.length;
      markiert = markiert < 0 ? (e.key === "ArrowDown" ? 0 : n - 1) : (markiert + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
    } else if (e.key === "Enter" && vorschlaege.length && markiert >= 0) {
      e.preventDefault();
      waehlen(vorschlaege[Math.min(markiert, vorschlaege.length - 1)]);
    } else if (e.key === "Escape" && vorschlaege.length) {
      e.preventDefault();
      e.stopPropagation();
      listeOffen = false;
    }
  }

  let hinweis = $derived(
    vorschau?.auto
      ? fill($t("nc_hint_auto"), { remote: firstHop(pfad, remoteNorm), call: vorschau.call })
      : fill($t("nc_hint_fixed"), { call: vorschau?.call ?? "" }),
  );

  function schliessen(): void {
    dialog.set({ open: false, remote: "" });
  }

  async function absenden(e: Event): Promise<void> {
    e.preventDefault();
    if (laeuft || portId === null || profilId === null || !remoteNorm || digiFehler) return;
    laeuft = true;
    fehler = "";
    try {
      const ersetzt = $dialog.replace;
      const id = await connect(portId, profilId, remoteNorm, pfad.trim());
      // Der Tab entsteht aus `SessionOpened`; aktiv wird er über die Kennung. Aus einem
      // getrennten Tab heraus übernimmt die neue Verbindung dessen Verlauf.
      if (ersetzt !== undefined && $sessions.some((s) => s.id === ersetzt)) replaceSession(ersetzt, id);
      else activateWhenOpen(id);
      schliessen();
      onconnected?.(id);
    } catch (err) {
      fehler = fill($t("nc_error"), { error: errText(err) });
      lastError.set(errText(err));
    } finally {
      laeuft = false;
    }
  }

  function fokus(el: HTMLElement): void {
    el.focus({ preventScroll: true });
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.stopPropagation();
      schliessen();
    } else if (e.key === "Tab") {
      // Fokusfalle: Tab bleibt im Dialog.
      const el = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("button, input, select, textarea")].filter(
        (x) => !(x as HTMLButtonElement).disabled,
      );
      if (el.length === 0) return;
      const erstes = el[0];
      const letztes = el[el.length - 1];
      const a = document.activeElement as HTMLElement | null;
      if (e.shiftKey && (a === erstes || !a || !el.includes(a))) {
        e.preventDefault();
        letztes.focus();
      } else if (!e.shiftKey && (a === letztes || !a || !el.includes(a))) {
        e.preventDefault();
        erstes.focus();
      }
    }
  }
</script>

{#if $dialog.open}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="nc-titel" tabindex="-1" onkeydown={taste} onmousedown={(e) => e.target === e.currentTarget && schliessen()}>
    <form class="dialog" aria-labelledby="nc-titel" autocomplete="off" onsubmit={absenden}>
      <header>
        <span style="color:var(--accent)"><Icon name="plug" /></span>
        <h2 id="nc-titel">{$t("nc_title")}</h2>
        <HelpButton page={dialogPages.connection} />
        <button type="button" class="icon-btn" aria-label={$t("close")} onclick={schliessen}><Icon name="x" /></button>
      </header>
      {#if zuletzt.length}
        <div class="quickpick" aria-label={$t("nc_recent")}>
          {#each zuletzt as r (r)}
            <button
              type="button"
              onclick={() => uebernehmen(r, null)}>{r}</button
            >
          {/each}
        </div>
      {/if}
      <label class="field">
        <span>{$t("nc_target")}</span>
        <input id="nc-call" type="text" class="mono" style="text-transform:uppercase" placeholder={$t("nc_target_ph")} bind:value={remote} use:fokus
          role="combobox"
          aria-expanded={vorschlaege.length > 0}
          aria-controls="nc-suggest"
          aria-autocomplete="list"
          onmousedown={() => (listeOffen = true)}
          oninput={() => (listeOffen = true)}
          onkeydown={feldTaste}
          onblur={() => (listeOffen = false)} />
      </label>
      {#if vorschlaege.length}
        <div class="suggest" id="nc-suggest" role="listbox" aria-label={$t("nc_suggest")}>
          {#each vorschlaege as s, i (s.call)}
            <!-- Maus: Fokus bleibt im Feld (kein blur), Tastatur läuft über das Feld. -->
            <div
              class="opt"
              class:sel={i === markiert}
              role="option"
              tabindex="-1"
              aria-selected={i === markiert}
              onmousedown={(e) => e.preventDefault()}
              onclick={() => waehlen(s)}
              onkeydown={() => {}}
            >
              <span class="sc">{s.call}</span><span class="sn">{s.name}</span>
              {#if s.recent}<span class="sr">{$t("nc_recent")}</span>{/if}
            </div>
          {/each}
        </div>
      {/if}
      {#if vonListe.length > 1}
        <label class="field">
          <span>{$t("nc_from")}</span>
          <select id="nc-from" value={profilId} onchange={(e) => (profilWahl = Number(e.currentTarget.value))}>
            {#each vonListe as x (x.profile.id)}
              <option value={x.profile.id}>{profileLabel(x.entry, x.profile)}</option>
            {/each}
          </select>
        </label>
      {:else if profil}
        <div class="field">
          <span>{$t("nc_from")}</span>
          <span class="mono" data-nc-from>{profileLabel(profil.entry, profil.profile)}</span>
        </div>
      {/if}
      <div class="row">
        <label class="field">
          <span>{$t("nc_via")}</span>
          <input id="nc-via" type="text" class="mono" style="text-transform:uppercase" spellcheck="false"
            placeholder={$t(modemPort ? "nc_via_modem" : "nc_via_ph")} title={$t(modemPort ? "nc_via_modem" : "nc_via_hint")}
            bind:value={pfad} oninput={() => (pfadFest = true)} />
        </label>
        <label class="field">
          <span>{$t("nc_port")}</span>
          <select id="nc-port" value={portId} onchange={(e) => (portWahl = Number(e.currentTarget.value))}>
            {#each ports as p (p.id)}
              <option value={p.id}>{p.name}</option>
            {/each}
          </select>
        </label>
      </div>
      <small class="path-hint" data-nc-path-hint>{$t(modemPort ? "nc_via_modem" : "nc_via_hint")}</small>
      {#if digiFehler}<div class="banner-err" role="alert" data-nc-digis>{digiFehler}</div>{/if}
      {#if ports.length === 0 || profilId === null}
        <div class="ssid-hint"><Icon name="info" small /><span>{aktive.length === 0 ? (alle.length ? $t("nc_all_off") : $t("nc_no_port")) : $t("nc_no_profile_port")}</span></div>
      {:else}
        <div class="ssid-hint" class:auto={vorschau?.auto}>
          <Icon name="info" small /><span>{hinweis}</span>
        </div>
      {/if}
      {#if fehler}<div class="banner-err" role="alert">{fehler}</div>{/if}
      <div style="display:flex;gap:8px;justify-content:flex-end">
        <button type="button" class="btn ghost" onclick={schliessen}>{$t("cancel")}</button>
        <button type="submit" class="btn primary" disabled={laeuft || portId === null || profilId === null || !remoteNorm || !!digiFehler}>
          <Icon name="plug" small /><span>{$t("connect")}</span>
        </button>
      </div>
    </form>
  </div>
{/if}

<style>
  .path-hint{display:block; margin:-4px 0 8px; font-size:11.5px; color:var(--faint)}
</style>
