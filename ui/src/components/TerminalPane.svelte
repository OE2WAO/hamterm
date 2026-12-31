<script lang="ts">
  import { tick, untrack } from "svelte";
  import { get } from "svelte/store";
  import Icon from "./Icon.svelte";
  import Composer from "./Composer.svelte";
  import CallMenu from "./CallMenu.svelte";
  import ImageCard from "./ImageCard.svelte";
  import KeyWarningDialog from "./KeyWarningDialog.svelte";
  import KeyCheckDialog from "./KeyCheckDialog.svelte";
  import EncryptRequestDialog from "./EncryptRequestDialog.svelte";
  import { dateStyle, fmtTime, fmtTimeSec } from "../lib/datetime";
  import { t, fill, lang } from "../lib/i18n";
  import { profileForLocal } from "../lib/ownCalls";
  import { connect, encryptionOff, encryptionRequest, groupKeys, openUrl, revealFile, type GroupKeyEntry } from "../lib/api";
  import { encName } from "../lib/encryption";
  import { markEmoji } from "../lib/emojiLine";
  import { listRows, markRows } from "../lib/boxListView";
  import type { ListRow } from "../lib/boxList";
  import { readSelection, toggleRead } from "../lib/readQueue";
  import { engineText, errText } from "../lib/engineText";
  import { focusComposer } from "../lib/focus";
  import { linkify } from "../lib/linkify";
  import { findMatches, offsets, segments } from "../lib/search";
  import {
    delivered,
    dialog,
    closeKeyDialog,
    isDisconnecting,
    keyPending,
    keyCheck,
    openKeyCheck,
    lastError,
    muted,
    normalizeTermStyle,
    recallCommand,
    reconnectTarget,
    sameOutBlock,
    replaceSession,
    requestDisconnect,
    searchRequest,
    settings,
    termStyleOverride,
    toggleMute,
    toggleTermStyle,
    changeSettings,
    transcripts,
    type Entry,
    type Session,
  } from "../lib/stores";

  let { session, infoOpen = $bindable(true) }: { session: Session; infoOpen?: boolean } = $props();

  // Uhrzeit nach Einstellung, nicht nach der Systemsprache (die liefert unter Linux oft AM/PM).
  let zeitStil = $derived(dateStyle($settings?.ui?.date_format, $lang));
  let eintraege = $derived($transcripts[session.id] ?? []);
  /** Nummern aufgelisteter Nachrichten je Eintrag (Box-Liste), zum Auswählen. */
  let listen = $derived(session.state !== "Disconnected" ? listRows(eintraege) : []);
  let gewaehlt = $derived(new Set(($readSelection[session.id] ?? []).map((x) => x.cmd)));
  /**
   * Einträge zur Anzeige: aufeinanderfolgende Ausgabeblöcke mit gleicher Kennzeichnung (nur
   * wegen der Blockgröße getrennt) stehen in einem Element. Sonst entstünde an der Grenze
   * im Messenger-Stil eine Lücke und beim Kopieren eine Leerzeile. `i`: Index in `eintraege`.
   * Unveränderte Zeilen und Gruppen bleiben dieselben Objekte: So baut ein neues Paket nur den
   * letzten Block neu auf und nicht den ganzen Verlauf (sonst hinkt die Anzeige dem Funk nach).
   */
  type Zeile = { e: Entry; i: number; rows: ListRow[] };
  const KEINE: ListRow[] = [];
  let anzeigeVorher: Zeile[][] = [];
  let anzeige = $derived.by(() => {
    const alt = anzeigeVorher;
    const altZeile = new Map<Entry, Zeile>();
    for (const l of alt) for (const z of l) altZeile.set(z.e, z);
    const g: Zeile[][] = [];
    eintraege.forEach((e, i) => {
      const rows = listen[i]?.length ? listen[i] : KEINE;
      const v = altZeile.get(e);
      const z = v && v.i === i && v.rows === rows ? v : { e, i, rows };
      const letzte = g[g.length - 1];
      if (letzte && sameOutBlock(letzte[letzte.length - 1].e, e)) letzte.push(z);
      else g.push([z]);
    });
    anzeigeVorher = g.map((l, n) => (alt[n]?.length === l.length && l.every((z, k) => z === alt[n][k]) ? alt[n] : l));
    return anzeigeVorher;
  });
  /**
   * Lesemarke: Eintrag und Zeichen, vor dem der neue Text beginnt. Sie steht als leeres
   * Element im Text; Strich und Uhrzeit (`an`: Ankunft des ersten neuen Texts) liegen
   * außerhalb des Textflusses und verschieben nichts.
   */
  type Marke = { i: number; off: number; an: string | undefined } | null;
  let markeVorher: Marke = null;
  let marke = $derived.by(() => {
    const m = markeSuchen();
    const v = markeVorher;
    // Gleiche Marke, gleiches Objekt: sonst würde jede Zeile neu aufgebaut.
    return (markeVorher = v && m && v.i === m.i && v.off === m.off && v.an === m.an ? v : m);
  });
  function markeSuchen(): Marke {
    const i = eintraege.findIndex((e) => e.read !== undefined);
    if (i < 0) return null;
    const e = eintraege[i];
    const an = e.readAt === undefined ? undefined : fmtTime(e.readAt, zeitStil);
    // Zeilen mit eigener Uhrzeit brauchen am Strich keine zweite.
    const hat = (x: Entry, off: number) => x.k !== "out" || (x.at ?? [[0, x.time]]).some(([o]) => o === off);
    if (e.k === "out" && (e.read ?? 0) < e.text.length) return { i, off: e.read ?? 0, an: hat(e, e.read ?? 0) ? undefined : an };
    if (i + 1 >= eintraege.length) return null;
    return { i: i + 1, off: 0, an: hat(eintraege[i + 1], 0) ? undefined : an };
  }
  /** Uhrzeiten aller Zeilen (Knopf in der Leiste, gilt für alle Tabs). */
  let zeiten = $derived($settings?.ui?.term_times !== false);
  function zeitenUmschalten(): void {
    void changeSettings((s) => ({ ...s, ui: { ...s.ui, term_times: s.ui.term_times === false } }));
  }
  /** Teilt empfangenen Text an den Stellen, an denen eine Uhrzeit steht. */
  function nachZeit(text: string, e: Entry, off: number): { off: number; text: string; time?: string }[] {
    if (!zeiten || e.k !== "out") return [{ off, text }];
    const l: { off: number; text: string; time?: string }[] = [];
    let ab = 0;
    let time: string | undefined;
    for (const [o, ms] of e.at ?? [[0, e.time]]) {
      const p = o - off;
      if (p < 0 || p >= text.length) continue;
      if (p > ab) l.push({ off: off + ab, text: text.slice(ab, p), time });
      ab = p;
      time = zeit(ms);
    }
    l.push({ off: off + ab, text: text.slice(ab), time });
    return l;
  }
  /** Block `n` der Gruppe beginnt und endet an einer Zeilengrenze und ist nicht der letzte: eigener Absatz. */
  function ganzeZeilen(g: Zeile[], n: number): boolean {
    const endet = (z: Zeile | undefined) => z?.e.k === "out" && z.e.text.endsWith("\n");
    return n < g.length - 1 && endet(g[n]) && (n === 0 || endet(g[n - 1]));
  }
  /** Zeilen eines Ausgabeblocks (`--z`): Höhe, solange die WebView ihn noch nicht berechnet hat. */
  const zeilenZahl = new WeakMap<Entry, number>();
  function zeilen(e: Entry): number {
    if (e.k !== "out") return 0;
    let n = zeilenZahl.get(e);
    if (n === undefined) {
      n = e.text.split("\n").length - (e.text.endsWith("\n") ? 1 : 0);
      zeilenZahl.set(e, n);
    }
    return n;
  }
  let scroller: HTMLDivElement | undefined = $state();
  let verbindet = $state(false);
  let getrennt = $derived(session.state === "Disconnected");
  let aktiv = $derived(session.state !== "Disconnected");
  // Stummschalter nur, wenn Hinweisfenster oder Ton überhaupt eingeschaltet sind.
  let stummBar = $derived(!!($settings?.notify?.toast || $settings?.notify?.sound));
  let stumm = $derived($muted[session.id] === true);
  let stilGlobal = $derived(normalizeTermStyle($settings?.ui?.term_style));
  let stil = $derived($termStyleOverride[session.id] ?? stilGlobal);

  // Verschlüsselung (Notfallfunktionen): Schlüssel-Symbol nur mit eingeschalteten
  // Notfallfunktionen und Modus mit Signatur nach abgeschlossenem Handshake.
  let sicherheit = $derived(session.hamterm?.state === "active" && !session.hamterm.authenticating ? (session.hamterm.security ?? null) : null);
  let notfall = $derived($settings?.advanced?.emergency?.enabled === true);
  let schluesselZeigen = $derived(notfall && aktiv && (session.hamterm?.protocol ?? 0) >= 3 && !!sicherheit);
  let strittig = $derived(sicherheit?.trust === "disputed");
  let verschluesselt = $derived(sicherheit?.encryption ?? null);
  let anfrage = $derived(sicherheit?.enc_pending ?? null);
  let schluesselTitel = $derived(
    strittig
      ? $t("enc_key_disputed")
      : verschluesselt
        ? fill($t("enc_key_off"), { key: encName($t, verschluesselt) })
        : anfrage
          ? fill($t("enc_key_pending"), { key: encName($t, anfrage) })
          : $t("enc_key_on"),
  );
  let auswahlOffen = $state(false);
  let gruppen = $state<GroupKeyEntry[]>([]);

  function fehlerEnc(e: unknown): void {
    lastError.set(fill($t("enc_failed"), { error: errText(e) }));
  }

  async function schluesselKlick(): Promise<void> {
    if (strittig) return;
    if (verschluesselt || anfrage) {
      auswahlOffen = false;
      await encryptionOff(session.id).catch(fehlerEnc);
      return;
    }
    if (auswahlOffen) {
      auswahlOffen = false;
      return;
    }
    // Nur Gruppen, die dieser Rechner öffnen kann; die Gegenstelle prüft die Kennung.
    gruppen = (await groupKeys().catch(() => [] as GroupKeyEntry[])).filter((g) => g.readable === true);
    auswahlOffen = true;
  }

  async function verschluesseln(gruppe: string | null): Promise<void> {
    auswahlOffen = false;
    await encryptionRequest(session.id, gruppe).catch(fehlerEnc);
    focusComposer();
  }

  // Suche im Verlauf (Strg+F): Treffer über alle Einträge, laufend nummeriert.
  let sucheOffen = $state(false);
  let suchText = $state("");
  let aktuellerTreffer = $state(0);
  let suchFeld: HTMLInputElement | undefined = $state();
  let gesehen = get(searchRequest);

  function eintragText(e: Entry): string {
    return e.k === "sys" ? sysText(e) : e.k === "img" ? "" : e.text;
  }
  /** Ohne Suche immer dasselbe Objekt, unabhängig vom Verlauf. */
  const OHNE_SUCHE = { je: [] as { base: number; ranges: [number, number][] }[], total: 0, liste: [] as Entry[] };
  let treffer = $derived.by(() => {
    const q = sucheOffen ? suchText : "";
    const je: { base: number; ranges: [number, number][] }[] = [];
    if (!q) return OHNE_SUCHE;
    let n = 0;
    for (const e of eintraege) {
      const ranges = q ? findMatches(eintragText(e), q) : [];
      je.push({ base: n, ranges });
      n += ranges.length;
    }
    return { je, total: n, liste: eintraege };
  });

  // Neue Suche beginnt beim neuesten Treffer.
  $effect(() => {
    suchText;
    sucheOffen;
    aktuellerTreffer = Math.max(0, untrack(() => treffer.total) - 1);
  });
  // Verlauf vorne gekürzt (Limit): Nummer um die weggefallenen Treffer
  // verringern, damit derselbe Treffer aktuell bleibt; sonst im Bereich halten.
  let vorher: { liste: Entry[]; je: { base: number }[]; q: string } | null = null;
  $effect(() => {
    const t = treffer;
    const q = untrack(() => (sucheOffen ? suchText : ""));
    untrack(() => {
      if (vorher && q && vorher.q === q && t.liste.length && vorher.liste !== t.liste) {
        const d = vorher.liste.indexOf(t.liste[0]);
        if (d > 0 && d < vorher.je.length) aktuellerTreffer = Math.max(0, aktuellerTreffer - vorher.je[d].base);
      }
      if (aktuellerTreffer >= t.total) aktuellerTreffer = Math.max(0, t.total - 1);
      vorher = { liste: t.liste, je: t.je, q };
    });
  });
  // Aktuellen Treffer sichtbar machen – nur beim Springen oder neuer Suche,
  // nicht bei jeder neuen Zeile (man soll woanders lesen können).
  $effect(() => {
    aktuellerTreffer;
    suchText;
    if (!sucheOffen || !untrack(() => treffer.total)) return;
    tick().then(() => {
      const el = scroller?.querySelector("mark.cur") as HTMLElement | null;
      el?.scrollIntoView?.({ block: "center" });
    });
  });
  // Strg+F aus dem Terminal.
  $effect(() => {
    const n = $searchRequest;
    if (n === gesehen) return;
    gesehen = n;
    sucheOffen = true;
    tick().then(() => {
      suchFeld?.focus();
      suchFeld?.select();
    });
  });

  function springen(richtung: 1 | -1): void {
    const n = treffer.total;
    if (!n) return;
    aktuellerTreffer = (aktuellerTreffer + richtung + n) % n;
  }

  function sucheSchliessen(): void {
    sucheOffen = false;
    focusComposer();
  }

  function suchTaste(e: KeyboardEvent): void {
    if (e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      sucheSchliessen();
    } else if (e.key === "Enter" || e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      // Enter und ↑: älterer Treffer (rückwärts wie im Verlauf), Umschalt+Enter und ↓: neuerer.
      const neuer = e.key === "ArrowDown" || (e.key === "Enter" && e.shiftKey);
      springen(neuer ? 1 : -1);
    }
  }

  // Nach unten scrollen, solange man nicht weit oben liest.
  let unten = true;
  let obenVorher = 0;
  function gescrollt(): void {
    if (!scroller) return;
    const oben = scroller.scrollTop;
    const amEnde = scroller.scrollHeight - oben - scroller.clientHeight < 80;
    // Wächst nur der Inhalt (Block kommt in Sicht und wird höher als geschätzt), bleibt „unten“ gültig.
    unten = amEnde || (unten && oben >= obenVorher);
    obenVorher = oben;
  }
  /** Nach dem Absenden einer Zeile: wieder ganz nach unten (auch wenn man oben gelesen hat). */
  function nachUnten(): void {
    unten = true;
    tick().then(() => scroller && (scroller.scrollTop = scroller.scrollHeight));
  }
  $effect(() => {
    eintraege.length;
    eintraege[eintraege.length - 1];
    session.id;
    // Während der Suche bleibt die Ansicht beim Treffer.
    if (!scroller || untrack(() => sucheOffen)) return;
    if (unten) tick().then(() => scroller && (scroller.scrollTop = scroller.scrollHeight));
  });

  // Stil Einfach/Messenger oder Uhrzeiten umgeschaltet: Die Höhe der Einträge ändert sich. War man ganz
  // unten, bleibt die Ansicht unten; sonst bleibt die unterste sichtbare Zeile unten stehen.
  let stilVorher: string | undefined;
  $effect.pre(() => {
    const s = `${stil} ${zeiten}`;
    const vorher = stilVorher;
    stilVorher = s;
    const el = untrack(() => scroller);
    if (vorher === undefined || vorher === s || !el || untrack(() => sucheOffen)) return;
    if (unten) {
      tick().then(() => (el.scrollTop = el.scrollHeight));
      return;
    }
    const anker = untersteZeile(el);
    if (anker) tick().then(() => ankerHalten(el, anker));
  });
  /** Unterster Eintrag, der in den sichtbaren Bereich hineinragt, und sein Abstand zum unteren Rand. */
  function untersteZeile(el: HTMLElement): { i: number; ab: number } | null {
    const rand = el.getBoundingClientRect().bottom;
    let treffer: { i: number; ab: number } | null = null;
    for (const k of el.querySelectorAll<HTMLElement>(":scope > [data-i]")) {
      const r = k.getBoundingClientRect();
      if (r.top >= rand) break;
      treffer = { i: Number(k.dataset.i), ab: r.bottom - rand };
    }
    return treffer;
  }
  function ankerHalten(el: HTMLElement, anker: { i: number; ab: number }): void {
    let ziel: HTMLElement | null = null;
    for (const k of el.querySelectorAll<HTMLElement>(":scope > [data-i]")) {
      if (Number(k.dataset.i) > anker.i) break;
      ziel = k;
    }
    if (!ziel) return;
    const jetzt = ziel.getBoundingClientRect().bottom - el.getBoundingClientRect().bottom;
    el.scrollTop += jetzt - anker.ab;
    gescrollt();
  }

  // Wird der Verlauf niedriger (Monitor geöffnet, Eingabe wächst, Schriftgröße), bleibt
  // die Ansicht unten, wenn sie vorher unten war; sonst verschwänden die letzten Zeilen.
  $effect(() => {
    const el = scroller;
    if (!el) return;
    const untenHalten = () => {
      if (unten && !untrack(() => sucheOffen)) el.scrollTop = el.scrollHeight;
    };
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(untenHalten);
    ro?.observe(el);
    // Kommen Blöcke in Sicht, gilt ihre echte statt der geschätzten Höhe: wieder ganz nach unten.
    el.addEventListener("contentvisibilityautostatechange", untenHalten, true);
    return () => {
      ro?.disconnect();
      el.removeEventListener("contentvisibilityautostatechange", untenHalten, true);
    };
  });

  // Bild auf/ab blättert die Ausgabe um eine Seite (der Fokus bleibt in der Eingabe).
  function blaettern(e: KeyboardEvent): void {
    if ((e.key !== "PageUp" && e.key !== "PageDown") || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || !scroller) return;
    e.preventDefault();
    // Eine Seite minus etwas Überlappung, damit die Lesestelle sichtbar bleibt.
    const seite = Math.max(scroller.clientHeight - 40, 20);
    scroller.scrollTop += e.key === "PageUp" ? -seite : seite;
    gescrollt();
  }

  /**
   * Steuerzeichen einer gesendeten Zeile sichtbar (0x1A → ␚, 0x18 → ␘), Länge bleibt gleich.
   * Zeilenumbruch und Tabulator bleiben, damit mehrzeiliger Text umbricht; einzelnes CR ist ein Zeilenende.
   */
  function sichtbar(text: string): string {
    // eslint-disable-next-line no-control-regex
    return text.replace(/\r(?!\n)/g, "\n").replace(/[\x00-\x08\x0b\x0c\x0e-\x1f]/g, (c) => String.fromCharCode(0x2400 + c.charCodeAt(0)));
  }

  function zeit(ms: number): string {
    return fmtTimeSec(ms, zeitStil);
  }

  function sysText(e: Extract<Entry, { k: "sys" }>): string {
    const vars = { ...e.vars };
    if (vars.reason) {
      // Feste Gründe (Local, enc_1 …) haben einen Schlüssel; sonst ist es ein Text des Rust-Teils.
      const key = `reason_${vars.reason}`;
      const text = $t(key);
      vars.reason = text === key ? engineText(vars.reason, $t) : text;
    }
    if (vars.message) vars.message = engineText(vars.message, $t);
    return fill($t(e.key), vars);
  }

  function ordnerOeffnen(path: string): void {
    revealFile(path).catch((err) => lastError.set(errText(err)));
  }

  function linkOeffnen(url: string): void {
    openUrl(url).catch((err) => lastError.set(errText(err)));
  }

  let menue: { call: string; x: number; y: number } | null = $state(null);
  function rufzeichen(call: string, ev: Event): void {
    const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
    menue = { call, x: r.left, y: r.bottom + 2 };
  }

  function beiTaste(e: KeyboardEvent, f: () => void): void {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      f();
    }
  }

  /** Getrennter Tab: Verbindungsdialog mit Gegenstelle, Port und Weg vorbelegt; die neue Verbindung übernimmt diesen Tab. */
  function andersVerbinden(): void {
    // „Von“ wie die bisherige Sitzung, falls deren Rufzeichen noch zu einer Unterkonfiguration passt.
    const profil = profileForLocal($settings, session.local);
    const ziel = reconnectTarget(session);
    dialog.set({
      open: true,
      remote: ziel.remote,
      port: session.port,
      path: ziel.path,
      replace: session.id,
      ...(profil === null ? {} : { profile: profil }),
    });
  }

  async function neuVerbinden(): Promise<void> {
    if (verbindet) return;
    // Immer unter dem eigenen Rufzeichen der Sitzung; ohne Zuordnung nie still unter anderer Kennung senden.
    const profil = profileForLocal($settings, session.local);
    if (profil === null) {
      lastError.set(fill($t("term_reconnect_no_profile"), { local: session.local }));
      return;
    }
    verbindet = true;
    try {
      // Über einen Pfad: wieder über denselben Pfad zum Ziel.
      const ziel = reconnectTarget(session);
      const id = await connect(session.port, profil, ziel.remote, ziel.path);
      replaceSession(session.id, id);
    } catch (err) {
      lastError.set(errText(err));
    } finally {
      verbindet = false;
    }
  }

  // Klick in die Ausgabe holt den Fokus zurück, außer beim Markieren von Text.
  function ausgabeKlick(): void {
    if (window.getSelection()?.toString()) return;
    // Bei offener Suche zurück ins Suchfeld: Enter soll den nächsten Treffer
    // suchen und nicht eine Leerzeile an die Gegenstelle senden.
    if (sucheOffen && suchFeld) suchFeld.focus({ preventScroll: true });
    else focusComposer();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="term-pane" onkeydown={blaettern}>
  <div class="linkbar">
    <div class="path" aria-label={$t("info_path")} title={[session.local, ...session.via, session.remote, ...session.hops].join(" › ")}>
      <span class="hop me">{session.local}</span>
      {#each session.via as v (v)}<span class="arr">›</span><span class="hop">{v}</span>{/each}
      <span class="arr">›</span><span class="hop">{session.remote}</span>
      {#each session.hops as h, i (i)}<span class="arr">›</span><span class="hop">{h}</span>{/each}
    </div>
    <span class="sp"></span>
    {#if sicherheit && aktiv}
      {@const tr = sicherheit.trust}
      {@const sigTitel = fill($t(`term_sig_${tr}`), { call: sicherheit.peer_call })}
      <button
        type="button"
        class="icon-btn sig-btn {tr}"
        data-testid="term-sig"
        data-trust={tr}
        title={sigTitel}
        aria-label={sigTitel}
        onclick={() => openKeyCheck(session.id)}
      >
        <Icon name={tr === "confirmed" ? "shield-check" : tr === "disputed" ? "shield-alert" : "shield"} />
      </button>
    {/if}
    {#if schluesselZeigen}
      <span class="enc-wrap">
        <button
          type="button"
          class="icon-btn enc-key"
          class:on={!!verschluesselt}
          class:pending={!!anfrage}
          data-testid="enc-key"
          title={schluesselTitel}
          aria-label={schluesselTitel}
          aria-pressed={!!verschluesselt}
          disabled={strittig}
          onclick={() => void schluesselKlick()}
        >
          <Icon name="lock" />
        </button>
        {#if auswahlOffen}
          <div class="enc-menu" role="menu" data-testid="enc-menu">
            <div class="enc-menu-h">{$t("enc_menu_title")}</div>
            <button type="button" role="menuitem" data-group="" onclick={() => void verschluesseln(null)}>{$t("enc_station")}</button>
            {#each gruppen as g (g.id)}
              <button type="button" role="menuitem" data-group={g.id} onclick={() => void verschluesseln(g.id)}>{fill($t("enc_group"), { name: g.name })}</button>
            {:else}
              <div class="enc-menu-none">{$t("enc_menu_groups_none")}</div>
            {/each}
          </div>
        {/if}
      </span>
    {/if}
    {#if aktiv}
      {@const trennt = isDisconnecting(session)}
      <button
        type="button"
        class="btn sm"
        data-testid="term-disconnect"
        title={$t(trennt ? "term_disconnecting_tip" : "term_disconnect_tip")}
        onclick={() => requestDisconnect(session.id)}
      >
        {$t(trennt ? "term_disconnecting" : "term_disconnect")}
      </button>
    {/if}
    {#if stummBar}
      <button type="button" class="icon-btn" title={$t(stumm ? "term_unmute" : "term_mute")} aria-label={$t("term_mute")} aria-pressed={stumm} onclick={() => toggleMute(session.id)}>
        <Icon name={stumm ? "bell-off" : "bell"} />
      </button>
    {/if}
    <button
      type="button"
      class="icon-btn"
      data-testid="term-search"
      title={$t("term_search")}
      aria-label={$t("term_search")}
      aria-pressed={sucheOffen}
      onclick={() => (sucheOffen ? sucheSchliessen() : searchRequest.update((n) => n + 1))}
    >
      <Icon name="search" />
    </button>
    <button
      type="button"
      class="icon-btn"
      data-testid="term-times"
      title={$t("ap_term_times")}
      aria-label={$t("ap_term_times")}
      aria-pressed={zeiten}
      onclick={zeitenUmschalten}
    >
      <Icon name="clock" />
    </button>
    <button
      type="button"
      class="icon-btn"
      data-testid="term-style"
      title={$t(stil === "simple" ? "term_style_to_messenger" : "term_style_to_simple")}
      aria-label={$t(stil === "simple" ? "term_style_to_messenger" : "term_style_to_simple")}
      onclick={() => toggleTermStyle(session.id, stilGlobal)}
    >
      <Icon name={stil === "simple" ? "bubble" : "lines"} />
    </button>
    <button type="button" class="icon-btn" title={$t("term_info")} aria-label={$t("term_info")} aria-pressed={infoOpen} onclick={() => (infoOpen = !infoOpen)}>
      <Icon name="info" />
    </button>
  </div>

  {#if sucheOffen}
    <div class="searchbar" role="search">
      <Icon name="search" small />
      <input
        bind:this={suchFeld}
        id="term-search"
        type="text"
        autocomplete="off"
        spellcheck="false"
        placeholder={$t("term_search_ph")}
        aria-label={$t("term_search")}
        bind:value={suchText}
        onkeydown={suchTaste}
      />
      <span class="cnt" aria-live="polite"
        >{suchText ? (treffer.total ? fill($t("term_search_count"), { n: String(aktuellerTreffer + 1), total: String(treffer.total) }) : $t("term_search_none")) : ""}</span
      >
      <button type="button" class="icon-btn" title={$t("term_search_prev")} aria-label={$t("term_search_prev")} disabled={!treffer.total} onclick={() => springen(-1)}><Icon name="up" small /></button>
      <button type="button" class="icon-btn" title={$t("term_search_next")} aria-label={$t("term_search_next")} disabled={!treffer.total} onclick={() => springen(1)}><Icon name="down" small /></button>
      <button type="button" class="icon-btn" title={$t("close")} aria-label={$t("close")} onclick={sucheSchliessen}><Icon name="x" small /></button>
    </div>
  {/if}

  {#snippet mk(text: string, e: Entry, i: number, off: number)}{#each nachZeit(text, e, off) as s (s.off)}{#if s.time}<span class="line-time" data-time={s.time}></span>{/if}{@render ml(s.text, i, s.off)}{/each}{/snippet}
  {#snippet ml(text: string, i: number, off: number)}{#if marke && marke.i === i && marke.off >= off && marke.off < off + text.length}{@render mt(text.slice(0, marke.off - off), i, off)}<span class="read-mark" data-testid="read-mark" data-time={marke.an}></span>{@render mt(text.slice(marke.off - off), i, marke.off)}{:else}{@render mt(text, i, off)}{/if}{/snippet}
  {#snippet mt(text: string, i: number, off: number)}{#if text && treffer.je[i]?.ranges.length}{#each segments(text, off, treffer.je[i].ranges, treffer.je[i].base) as g, k (k)}{#if g.hit >= 0}<mark class="hit" class:cur={g.hit === aktuellerTreffer}>{g.text}</mark>{:else}{g.text}{/if}{/each}{:else}{text}{/if}{/snippet}

  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <div class="term-scroll" class:simple={stil === "simple"} class:no-times={!zeiten} class:ampm={zeitStil === "us"} bind:this={scroller} onscroll={gescrollt} onclick={ausgabeKlick} role="region" aria-label={$t("term_output")}>
    <!-- Bildkarten mit fester Kennung: beim vorne gekürzten Verlauf wandert die Karte mit
         (Index-Schlüssel würde sie neu aufbauen). Kennungen sind sitzungsübergreifend eindeutig. -->
    {#each anzeige as g (g[0].e.k === "img" ? `img${g[0].e.uid}` : g[0].i)}
      {@const e = g[0].e}
      {@const i = g[0].i}
      {#if e.k === "sys"}
        <div class="e-sys" class:warn={e.warn} data-i={i}>
          <Icon name="info" small /><span
            >{@render mk(sysText(e), e, i, 0)}{#if e.reveal}{@const pfad = e.reveal}
              <span class="lnk" role="link" tabindex="0" data-action="reveal" title={pfad} onclick={(ev) => { ev.stopPropagation(); ordnerOeffnen(pfad); }} onkeydown={(ev) => beiTaste(ev, () => ordnerOeffnen(pfad))}>{$t("xfer_open_folder")}</span>{/if}</span
          ><time>{zeit(e.time)}</time>
        </div>
      {:else if e.k === "img"}
        <ImageCard uid={e.uid} info={e.info} />
      {:else if e.k === "out"}
        <div class="e-out" data-i={i} style:--z={g.reduce((n, z) => n + zeilen(z.e), 0)} class:unverified={e.unverified} class:enc={!!e.enc} class:unenc={e.unenc}>{#each g as z, zi (z.i)}{@const x = z.e}{@const xi = z.i}{#if x.k === "out"}{@const teile = markRows(x.text, markEmoji(x.text, linkify(x.text)), z.rows)}{@const offs = offsets(teile)}<span class:blk={ganzeZeilen(g, zi)} style:--z={zeilen(x)}>{#each teile as p, j (j)}{#if p.kind === "url"}<span class="lnk" role="link" tabindex="0" title={p.value} onclick={() => linkOeffnen(p.value)} onkeydown={(ev) => beiTaste(ev, () => linkOeffnen(p.value))}>{@render mk(p.value, x, xi, offs[j])}</span>{:else if p.kind === "call"}<span class="cs" role="link" tabindex="0" onclick={(ev) => { ev.stopPropagation(); rufzeichen(p.value, ev); }} onkeydown={(ev) => beiTaste(ev, () => rufzeichen(p.value, ev))}>{@render mk(p.value, x, xi, offs[j])}</span>{:else if p.kind === "emoji"}<span class="emo" class:solo={p.allein}>{@render mk(p.value, x, xi, offs[j])}</span>{:else if p.kind === "msg"}<span class="msgno" class:sel={gewaehlt.has(p.row.cmd)} role="checkbox" aria-checked={gewaehlt.has(p.row.cmd)} tabindex="0" data-cmd={p.row.cmd} title={$t(p.row.binary ? "read_pick_bin" : "read_pick")} onclick={(ev) => { ev.stopPropagation(); toggleRead(session.id, p.row); }} onkeydown={(ev) => beiTaste(ev, () => toggleRead(session.id, p.row))}>{@render mk(p.value, x, xi, offs[j])}</span>{:else}{@render mk(p.value, x, xi, offs[j])}{/if}{/each}</span>{/if}{/each}{#if e.unverified}<span class="unv" data-testid="unverified-mark">{$t("term_unverified")}</span>{/if}{#if e.enc}<span class="encm" data-testid="enc-mark">{fill($t("enc_mark"), { key: encName($t, e.enc) })}</span>{/if}{#if e.unenc}<span class="unencm" data-testid="unenc-mark">{$t("enc_unencrypted")}</span>{/if}</div>
      {:else}
        {@const ok = e.acked ?? (e.send !== null && $delivered[`${session.id}:${e.send}`] === true)}
        {@const offen = !ok && !e.failed && e.acked === undefined}
        {@const wdh = offen && (session.stats?.tries ?? 0) > 0}
        {@const ackText = e.failed ? $t("ack_failed") : ok ? $t("ack_ok") : wdh ? fill($t("ack_retry"), { n: String(session.stats?.tries ?? 0) }) : offen ? $t("ack_pending") : $t("ack_unconfirmed")}
        <div class="e-cmd" data-i={i}>
          <span class="pr">›</span>{#if e.greeting || e.reply}<span class="grt">{$t(e.reply ? "term_auto_reply" : "term_greeting")}</span>{/if}{#if e.text === ""}<span class="txt leer" title={$t("cmd_empty_line")} aria-label={$t("cmd_empty_line")}>↵</span>{:else}{@const eigen = sichtbar(e.text)}{@const teile = markEmoji(eigen, [{ kind: "text", value: eigen }])}{@const offs = offsets(teile)}<span class="txt">{#each teile as p, j (j)}{#if p.kind === "emoji"}<span class="emo" class:solo={p.allein}>{@render mk(p.value, e, i, offs[j])}</span>{:else}{@render mk(p.value, e, i, offs[j])}{/if}{/each}</span>{/if}
          <span class="meta">
            <span class="ack" class:ok class:pend={offen} class:retry={wdh} class:bad={e.failed} data-testid="ack" title={ackText} aria-label={ackText}>
              {#if e.failed}!{:else if ok}<Icon name="check" small />{:else if offen}<Icon name="clock" small />{:else}–{/if}
            </span>
            <button
              type="button"
              class="rep"
              title={$t("term_repeat")}
              aria-label={$t("term_repeat")}
              onclick={(ev) => {
                ev.stopPropagation();
                recallCommand(session.id, e.text);
              }}><Icon name="repeat" small /></button>
            <time>{zeit(e.time)}</time>
          </span>
        </div>
      {/if}
    {/each}
    {#if getrennt}
      <div class="reconnect">
        <span>{$t("term_ended")}</span>
        <button type="button" class="btn primary sm" disabled={verbindet} onclick={neuVerbinden}><Icon name="plug" small />{$t("term_reconnect")}</button>
        <button type="button" class="btn sm" data-testid="reconnect-other" disabled={verbindet} onclick={andersVerbinden}>{$t("term_reconnect_other")}</button>
      </div>
    {/if}
  </div>

  <Composer {session} onsubmit={nachUnten} />
  {#if $keyPending.includes(session.id)}<KeyWarningDialog {session} onclose={() => closeKeyDialog(session.id)} />{/if}
  {#if $keyCheck === session.id && !$keyPending.includes(session.id)}<KeyCheckDialog {session} onclose={() => keyCheck.set(null)} />{/if}
  {#if sicherheit?.enc_request}<EncryptRequestDialog {session} request={sicherheit.enc_request} />{/if}
  {#if menue}<CallMenu call={menue.call} x={menue.x} y={menue.y} onclose={() => (menue = null)} />{/if}
</div>
