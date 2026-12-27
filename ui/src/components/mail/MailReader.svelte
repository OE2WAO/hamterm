<script lang="ts">
  // Leser (rechts): Kopf, Knöpfe, Löschen mit Bestätigung je Ordner, Text mit
  // Links und Rufzeichen wie im Terminal; Strg+F sucht im Text. Originale
  // Kopfzeilen auf Knopfdruck; gelesen/ungelesen umschaltbar. 7plus-Mails:
  // Stand und „zusammensetzen“, Binärtext eingeklappt; 7plus-Teile im
  // Postausgang sind nicht bearbeitbar. Verschlüsselte Mails: empfangene
  // werden bei jedem Öffnen aus der Rohfassung entschlüsselt und farbig
  // markiert (Absender-Status aus dem Vertrauensspeicher); eigene zeigen
  // den Klartext mit Hinweis. Mails mit Dateianhang (MIME): nur der Text,
  // darunter die Anhänge zum Speichern, Bilder mit Vorschau.
  import { engineText, errText } from "../../lib/engineText";
  import { tick, untrack } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import Icon from "../Icon.svelte";
  import CallMenu from "../CallMenu.svelte";
  import { t, fill, lang } from "../../lib/i18n";
  import {
    mailAttachmentPreview,
    mailAttachmentSave,
    mailDecrypt,
    mailHeaders,
    mailCancelFetch,
    mailRadioAbort,
    mailRequestFetch,
    openUrl,
    revealFile,
    sevenplusCheck,
    sevenplusCollect,
    type MailAttachment,
    type MailCryptHint,
    type MailDecryptResult,
    type MailMessage,
    type SevenPlusInfo,
  } from "../../lib/api";
  import { dateStyle, fmtDateTime } from "../../lib/datetime";
  import { formatBytes } from "../../lib/format";
  import { linkify } from "../../lib/linkify";
  import { findMatches, offsets, segments } from "../../lib/search";
  import { activeMailCall, deleteConfirmKey, displayAddress, has7plusMarker, isRaw7plus, looksLikeCall, mailStates, parseAddress, sevenplusLabel, stateOf, tcpUsable } from "../../lib/mail";
  import { lastError, settings, transferRates, transfers } from "../../lib/stores";
  import { durationParts, isActive, percent } from "../../lib/transfer";

  let {
    message,
    onreply,
    onreplyboard,
    onforward,
    ontoggleread,
    ondelete,
    onrequested,
  }: {
    message: MailMessage;
    /** Persönlich antworten (an den Absender). */
    onreply: () => void;
    /** Rubrik-Beitrag: öffentlich in derselben Rubrik antworten. */
    onreplyboard?: () => void;
    /** Weiterleiten (nicht bei verschlüsselten Mails). */
    onforward?: () => void;
    /** Gelesen-Zustand setzen (`true` = gelesen). */
    ontoggleread?: (read: boolean) => void;
    ondelete: () => void;
    /** Funk-Abruf vorgemerkt (Liste neu laden, auf den Text warten). */
    onrequested?: () => void;
  } = $props();

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  let bestaetigen = $state(false);
  // Antworten, Kopfzeilen und gelesen/ungelesen nur bei empfangenen Mails (Posteingang, Rubriken).
  /** Stand des Rufzeichens dieser Mail. */
  let mailState = $derived(stateOf($mailStates, message.own_call));
  let empfangen = $derived(message.folder === "inbox" || message.folder === "board");
  let rubrik = $derived(message.folder === "board");

  // Originale Kopfzeilen: beim ersten Öffnen laden (Rubrik-Artikel ggf. aus der Box).
  let kopfOffen = $state(false);
  let kopf = $state<string | null>(null);
  let kopfLaedt = $state(false);
  let kopfFehler = $state("");
  async function kopfUmschalten(): Promise<void> {
    kopfOffen = !kopfOffen;
    if (!kopfOffen || kopf !== null || kopfLaedt) return;
    kopfLaedt = true;
    kopfFehler = "";
    try {
      kopf = await mailHeaders(message.id);
    } catch (e) {
      kopfFehler = errText(e);
    } finally {
      kopfLaedt = false;
    }
  }

  /** Absender: Rufzeichen mit Menü wie im Text, dahinter `@ BOX`. */
  let absender = $derived(parseAddress(message.from_addr));
  /** Winlink-Mail: Adressen unverändert zeigen (Internet-Adressen nicht groß schreiben). */
  let wlMail = $derived(message.account === "winlink");
  let absenderRufzeichen = $derived(looksLikeCall(absender.call) && !(wlMail && absender.bbs));
  /** Adresse für die Anzeige: Winlink wie gespeichert, PR-Box `CALL @ BOX`. */
  const adresse = (raw: string): string => (message.account === "winlink" ? raw.trim() : displayAddress(raw));

  // ---- Verschlüsselung ----
  let verschluesselt = $derived(message.encrypted === true);
  /** Empfangene verschlüsselte Mail: Ergebnis des Entschlüsselns (`null` = läuft). */
  let entschl = $state<MailDecryptResult | null>(null);
  /** Fehler des Aufrufs selbst (z. B. Datenbank), sonst leer. */
  let entschlAbbruch = $state("");
  let entschlNr = 0;
  $effect(() => {
    const id = message.id;
    const nr = ++entschlNr;
    entschl = null;
    entschlAbbruch = "";
    if (!verschluesselt || !empfangen) return;
    untrack(() => {
      mailDecrypt(id)
        .then((r) => {
          if (nr === entschlNr) entschl = r;
        })
        .catch((e) => {
          if (nr === entschlNr) entschlAbbruch = errText(e);
        });
    });
  });
  let offen = $derived(entschl?.mail ?? null);
  let entschlFehler = $derived.by(() => {
    if (entschlAbbruch) return fill($t("mail_enc_failed"), { error: entschlAbbruch });
    if (!entschl || entschl.mail) return "";
    return fill($t("mail_enc_failed"), { error: entschl.error ? $t(`mail_enc_err_${entschl.error}`) : "" });
  });
  function hinweis(h: MailCryptHint): string {
    const call = offen?.sender_call ?? "";
    if (h.kind === "from_mismatch") return fill($t("mail_enc_hint_from"), { from: h.from, call });
    if (h.kind === "header_mismatch") return fill($t("mail_enc_hint_header"), { header: h.header, call });
    return fill($t("mail_enc_hint_address"), { address: offen?.address ?? "", actual: h.actual });
  }

  // ---- Inhalt über Funk holen ----
  // Beitrag ohne Text und TCP nicht nutzbar (sonst lädt das Programm über NNTP): Text liegt in der Box.
  let ohneText = $derived(empfangen && message.body === null && !verschluesselt && !tcpUsable(mailState));
  let vorgemerkt = $state(false);
  let holeFehler = $state("");
  let holt = $state(false);
  let vorgemerktJetzt = $derived(vorgemerkt || message.fetch_pending === true);
  // Neuer Stand aus der Liste (vorgemerkt, geholt, aufgehoben): der zählt.
  let pendingListe = $derived(message.fetch_pending === true);
  $effect(() => {
    void pendingListe;
    untrack(() => (vorgemerkt = false));
  });
  /** Binärmail (`(BIN)` im Titel): die Box schickt sie über Funk nur per DIDADIT. */
  let binaer = $derived(/^\s*\(BIN\)/i.test(message.subject));
  /** Binärmail hier angefordert (die Vormerkung endet mit Beginn der Übertragung). */
  let binAngefordert = $state(false);
  /** Rückfrage vor einer langen Übertragung. */
  let binFrage = $state(false);
  /** Der Lauf für die angeforderte Binärmail hat begonnen. */
  let binLaufGesehen = $state(false);
  // Nur die Nummer zählt: Die Liste ersetzt das Mail-Objekt (Vormerkung endet mit Beginn der Übertragung).
  let mailId = $derived(message.id);
  $effect(() => {
    void mailId;
    untrack(() => {
      binAngefordert = false;
      binFrage = false;
      binLaufGesehen = false;
    });
  });
  let funkLaeuft = $derived(mailState?.radio?.state === "running");
  /** Der Funk-Lauf holt gerade diese Mail (auch nach einem Wechsel in eine andere Ansicht bekannt). */
  let holtDiese = $derived(funkLaeuft && mailState?.progress?.phase === "radio_fetch" && mailState.progress.mail_id === message.id);
  // Binärmail: Fortschritt ab dem Klick bis zum Ende des Laufs, der sie holt. Die Vormerkung endet schon mit
  // Beginn der Übertragung, daher zählt ein Lauf, solange sie angefordert oder vorgemerkt ist.
  $effect(() => {
    const laeuft = funkLaeuft;
    const vorgemerktListe = pendingListe;
    const angefordert = binAngefordert;
    const diese = holtDiese;
    untrack(() => {
      if (laeuft && binaer && (angefordert || vorgemerktListe || diese)) {
        binAngefordert = true;
        binLaufGesehen = true;
      } else if (!laeuft && angefordert && binLaufGesehen) {
        binAngefordert = false;
        binLaufGesehen = false;
      }
    });
  });
  /** Vorgemerkt und ein Funk-Lauf läuft: diese Mail wird gerade (mit-)geholt. */
  let holtGerade = $derived((binaer && binAngefordert && (funkLaeuft || !binLaufGesehen)) || (vorgemerktJetzt && funkLaeuft) || holtDiese);
  /** Laufende DIDADIT-Übertragung der Mail-Sitzung: Bytes, Prozent, Restzeit. */
  let binFortschritt = $derived.by(() => {
    const sid = mailState?.radio_session;
    const x = sid != null ? $transfers[sid] : undefined;
    if (!binaer || !x || !isActive(x.state) || !(x.size > 0)) return "";
    const text = fill($t("mail_fetch_bin_progress"), { done: formatBytes(x.done), size: formatBytes(x.size), pct: String(percent(x)) });
    const r = sid != null ? $transferRates[sid] : null;
    if (!r) return text;
    const d = durationParts(Math.max(0, x.size - x.done), r);
    return `${text}, ${fill($t(d.unit === "s" ? "mail_fetch_eta_s" : "mail_fetch_eta_min"), { n: String(d.n) })}`;
  });
  async function binHolen(): Promise<void> {
    binFrage = false;
    binAngefordert = true;
    binLaufGesehen = false;
    if (!(await funkHolen(true))) binAngefordert = false;
  }
  let fortschritt = $derived.by(() => {
    const p = mailState?.progress;
    if (p?.phase === "radio_fetch" && p.total > 0)
      return fill($t("mail_fetch_running_n"), { n: String(Math.min(p.done + 1, p.total)), total: String(p.total) });
    return $t("mail_fetch_running");
  });
  async function holenAbbrechen(laufend: boolean): Promise<void> {
    holeFehler = "";
    try {
      await mailCancelFetch(message.id);
      vorgemerkt = false;
      binAngefordert = binLaufGesehen = false;
      if (laufend) await mailRadioAbort(message.own_call || activeMailCall());
      onrequested?.();
    } catch (e) {
      holeFehler = errText(e);
    }
  }
  async function funkHolen(jetzt: boolean): Promise<boolean> {
    if (holt) return false;
    holt = true;
    holeFehler = "";
    try {
      await mailRequestFetch(message.id, jetzt);
      vorgemerkt = true;
      onrequested?.();
      return true;
    } catch (e) {
      holeFehler = errText(e);
      return false;
    } finally {
      holt = false;
    }
  }

  let text = $derived(offen ? offen.text : (message.body ?? ""));
  let betreff = $derived(offen ? offen.subject : message.subject);

  // ---- 7plus ----
  let ist7plus = $derived(!verschluesselt && has7plusMarker(message.body));
  /** Nur empfangene Mails werden abgelegt/zusammengesetzt (nicht die eigenen im Postausgang). */
  let sammelbar = $derived(ist7plus && empfangen);
  let roh = $derived(isRaw7plus(message) && !verschluesselt && message.folder === "outbox");
  let stand = $state<SevenPlusInfo | null>(null);
  type Ergebnis = { kind: "done"; path: string } | { kind: "partial"; have: number; parts: number } | { kind: "error"; message: string };
  let ergebnis = $state<Ergebnis | null>(null);
  let sammeltGerade = $state(false);
  let aufgeklappt = $state(false);
  let zeilenAnzahl = $derived(text.replace(/\r\n?/g, "\n").replace(/\n$/, "").split("\n").length);

  $effect(() => {
    const id = message.id;
    if (!sammelbar) return;
    untrack(() => {
      sevenplusCheck(id)
        .then((i) => {
          if (message.id === id) stand = i;
        })
        .catch(() => {});
    });
  });

  async function zusammensetzen(): Promise<void> {
    if (sammeltGerade) return;
    sammeltGerade = true;
    try {
      const infos = await sevenplusCollect(message.id);
      const fertig = infos.find((i) => i.complete && i.path);
      const gut = infos.filter((i) => !i.message);
      if (fertig?.path) {
        stand = fertig;
        ergebnis = { kind: "done", path: fertig.path };
      } else if (gut.length) {
        const best = gut.reduce((a, b) => (b.have > a.have ? b : a));
        stand = best;
        ergebnis = { kind: "partial", have: best.have, parts: best.parts };
      } else ergebnis = { kind: "error", message: infos[0] ? sevenplusLabel(infos[0], $t) : $t("mail_7p_none") };
    } catch (e) {
      ergebnis = { kind: "error", message: fill($t("mail_7p_error"), { message: errText(e) }) };
    } finally {
      sammeltGerade = false;
    }
  }

  // ---- Anhänge ----
  let anhaenge = $derived<MailAttachment[]>(message.attachments ?? []);
  /** Gespeicherte Anhänge (Nummer → Pfad). */
  let gespeichert = $state<Record<number, string>>({});
  /** Angezeigte Bildvorschauen (Nummer → data-URL). */
  let vorschau = $state<Record<number, string>>({});
  let anhangFehler = $state("");
  let anhangNr = 0;
  $effect(() => {
    const id = message.id;
    const bilder = anhaenge.filter((a) => a.image);
    const nr = ++anhangNr;
    gespeichert = {};
    vorschau = {};
    anhangFehler = "";
    untrack(() => {
      // Bilder gleich zeigen.
      for (const a of bilder) {
        mailAttachmentPreview(id, a.index)
          .then((url) => {
            if (nr === anhangNr) vorschau = { ...vorschau, [a.index]: url };
          })
          .catch((e) => {
            if (nr === anhangNr) anhangFehler = fill($t("mail_att_error"), { message: errText(e) });
          });
      }
    });
  });

  async function anhangSpeichern(a: MailAttachment, unter: boolean): Promise<void> {
    const id = message.id;
    anhangFehler = "";
    try {
      let pfad: string | undefined;
      if (unter) {
        const p = await save({ defaultPath: a.name });
        if (!p) return;
        pfad = p;
      }
      const ziel = await mailAttachmentSave(id, a.index, pfad);
      if (message.id === id) gespeichert = { ...gespeichert, [a.index]: ziel };
    } catch (e) {
      anhangFehler = fill($t("mail_att_error"), { message: errText(e) });
    }
  }

  async function vorschauUmschalten(a: MailAttachment): Promise<void> {
    if (vorschau[a.index]) {
      const { [a.index]: _weg, ...rest } = vorschau;
      vorschau = rest;
      return;
    }
    const id = message.id;
    try {
      const url = await mailAttachmentPreview(id, a.index);
      if (message.id === id) vorschau = { ...vorschau, [a.index]: url };
    } catch (e) {
      anhangFehler = fill($t("mail_att_error"), { message: errText(e) });
    }
  }

  function ordnerOeffnen(path: string): void {
    revealFile(path).catch((err) => lastError.set(errText(err)));
  }
  let teile = $derived(linkify(text));
  let offs = $derived(offsets(teile));

  // Suche im Text (Strg+F), Bedienung wie im Terminal.
  let sucheOffen = $state(false);
  let suchText = $state("");
  let aktuell = $state(0);
  let suchFeld: HTMLInputElement | undefined = $state();
  let koerper: HTMLDivElement | undefined = $state();
  let treffer = $derived(sucheOffen && suchText ? findMatches(text, suchText) : []);

  $effect(() => {
    suchText;
    sucheOffen;
    aktuell = 0;
  });
  $effect(() => {
    aktuell;
    if (!treffer.length) return;
    tick().then(() => (koerper?.querySelector("mark.cur") as HTMLElement | null)?.scrollIntoView?.({ block: "center" }));
  });

  function sucheOeffnen(): void {
    sucheOffen = true;
    tick().then(() => {
      suchFeld?.focus();
      suchFeld?.select();
    });
  }

  function sucheSchliessen(): void {
    sucheOffen = false;
  }

  function springen(r: 1 | -1): void {
    const n = treffer.length;
    if (n) aktuell = (aktuell + r + n) % n;
  }

  function suchTaste(e: KeyboardEvent): void {
    if (e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      sucheSchliessen();
    } else if (e.key === "Enter" || e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      // Im Mailtext von oben nach unten: Enter und ↓ zum nächsten, Umschalt+Enter und ↑ zum vorigen Treffer.
      const zurueck = e.key === "ArrowUp" || (e.key === "Enter" && e.shiftKey);
      springen(zurueck ? -1 : 1);
    }
  }

  // Nur dieses Fenster-Kürzel; das Terminal ist in der Mail-Ansicht nicht eingehängt.
  function taste(e: KeyboardEvent): void {
    if (e.defaultPrevented) return;
    if (e.ctrlKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "f") {
      e.preventDefault();
      sucheOeffnen();
    }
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
</script>

<svelte:window onkeydown={taste} />

<div class="reader-wrap">
  {#if sucheOffen}
    <div class="searchbar" role="search">
      <Icon name="search" small />
      <input
        bind:this={suchFeld}
        id="mail-search"
        type="text"
        autocomplete="off"
        spellcheck="false"
        placeholder={$t("mail_search_ph")}
        aria-label={$t("mail_search")}
        bind:value={suchText}
        onkeydown={suchTaste}
      />
      <span class="cnt" aria-live="polite"
        >{suchText ? (treffer.length ? fill($t("term_search_count"), { n: String(aktuell + 1), total: String(treffer.length) }) : $t("term_search_none")) : ""}</span
      >
      <button type="button" class="icon-btn" title={$t("mail_search_prev")} aria-label={$t("mail_search_prev")} disabled={!treffer.length} onclick={() => springen(-1)}><Icon name="up" small /></button>
      <button type="button" class="icon-btn" title={$t("mail_search_next")} aria-label={$t("mail_search_next")} disabled={!treffer.length} onclick={() => springen(1)}><Icon name="down" small /></button>
      <button type="button" class="icon-btn" title={$t("close")} aria-label={$t("close")} onclick={sucheSchliessen}><Icon name="x" small /></button>
    </div>
  {:else}
    <div></div>
  {/if}
  <article class="reader">
    <h1>{betreff || $t("mail_no_subject")}</h1>
    <dl class="mhead">
      <dt>{$t("mail_from")}</dt>
      <dd data-field="from">{#if absenderRufzeichen}<span class="cs" role="link" tabindex="0" onclick={(ev) => rufzeichen(absender.call, ev)} onkeydown={(ev) => beiTaste(ev, () => rufzeichen(absender.call, ev))}>{absender.call}</span>{#if absender.bbs}{` @ ${absender.bbs}`}{/if}{:else}{adresse(message.from_addr)}{/if}</dd>
      <dt>{$t("mail_to")}</dt>
      <dd>{adresse(message.to_addr)}{#if message.board} · {message.board}{/if}</dd>
      <dt>{$t("mail_date")}</dt>
      <dd>{message.date_ms !== null ? fmtDateTime(message.date_ms, stil) : $t("mail_no_date")}</dd>
      {#if message.account}
        <dt>{$t("mail_account")}</dt>
        <dd data-field="account">{$t(`mail_account_${message.account}`)}</dd>
      {/if}
    </dl>
    {#if message.folder === "outbox" && message.error}<p class="form-error" role="alert" data-hint="send-error">{fill($t("mail_send_failed"), { error: engineText(message.error, $t) })}</p>{/if}
    {#if message.gone}<div class="mhint"><Icon name="info" small /><span>{$t("mail_gone")}</span></div>{/if}
    {#if roh}<div class="mhint" data-hint="raw"><Icon name="info" small /><span>{$t("mail_7p_raw_hint")}</span></div>{/if}
    {#if verschluesselt && !empfangen}<div class="mhint enc" data-hint="enc-sent"><Icon name="lock" small /><span>{$t("mail_enc_sent")}</span></div>{/if}
    {#if verschluesselt && empfangen}
      <div class="menc-box" class:ok={!!offen} class:err={!!entschlFehler} class:disputed={offen?.trust === "disputed"} data-testid="enc-box" role="status">
        {#if offen}
          <div class="menc-line">
            <Icon name="lock" small /><b>{fill($t("enc_mark"), { key: offen.kind === "group" ? fill($t("enc_group"), { name: offen.group_name ?? "" }) : $t("enc_station") })}</b>
            <span class="menc-from" data-trust={offen.trust}>{fill($t("mail_enc_from"), { call: offen.sender_call, status: $t(`mail_enc_trust_${offen.trust}`) })}</span>
          </div>
          <small class="menc-meta">{fill($t("mail_enc_signed"), { date: fmtDateTime(offen.timestamp_ms, stil), fp: offen.sender_fingerprint })}</small>
          {#if offen.trust === "disputed"}<div class="menc-warn" data-hint="enc-disputed">{fill($t("mail_enc_warn_disputed"), { call: offen.sender_call })}</div>
          {:else if offen.trust === "unknown"}<div class="menc-note" data-hint="enc-unknown">{fill($t("mail_enc_warn_unknown"), { call: offen.sender_call })}</div>{/if}
          {#each offen.hints as h, i (i)}<div class="menc-warn" data-hint="enc-mismatch">{hinweis(h)}</div>{/each}
        {:else if entschlFehler}
          <div class="menc-line"><Icon name="lock" small /><span>{entschlFehler}</span></div>
        {:else}
          <div class="menc-line"><Icon name="lock" small /><span>{$t("mail_enc_loading")}</span></div>
        {/if}
      </div>
    {/if}
    {#if sammelbar}
      <div class="sp-box">
        <div class="sp-row">
          <span data-testid="sp-status">{stand ? sevenplusLabel(stand, $t) : $t("mail_7p_tag")}</span>
          <button type="button" class="btn sm" data-action="sp-collect" title={$t("mail_7p_collect_title")} disabled={sammeltGerade} onclick={() => void zusammensetzen()}
            >{$t("mail_7p_collect")}</button
          >
        </div>
        {#if ergebnis}
          <div class="sp-row" data-testid="sp-result" role="status">
            {#if ergebnis.kind === "done"}
              <span class="sp-res">{fill($t("mail_7p_complete"), { path: ergebnis.path })}</span>
              <button type="button" class="btn sm ghost" data-action="sp-reveal" onclick={() => ergebnis?.kind === "done" && ordnerOeffnen(ergebnis.path)}>{$t("xfer_open_folder")}</button>
            {:else if ergebnis.kind === "partial"}
              <span class="sp-res">{fill($t("mail_7p_partial"), { have: String(ergebnis.have), parts: String(ergebnis.parts) })}</span>
            {:else}
              <span class="sp-res err">{ergebnis.message}</span>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
    {#if anhaenge.length}
      <div class="att-box" data-testid="att-box">
        <div class="att-head"><Icon name="clip" small /><b>{$t("mail_att_title")}</b></div>
        {#each anhaenge as a (a.index)}
          <div class="att-row" data-att={a.index}>
            <span class="att-name mono" title={a.mime}>{a.name}</span>
            <span class="att-size mono">{formatBytes(a.size)}</span>
            <button type="button" class="btn sm" data-action="att-save" title={$t("mail_att_save_title")} onclick={() => void anhangSpeichern(a, false)}>{$t("mail_att_save")}</button>
            <button type="button" class="btn sm ghost" data-action="att-save-as" onclick={() => void anhangSpeichern(a, true)}>{$t("mail_att_save_as")}</button>
            {#if a.image}<button type="button" class="btn sm ghost" data-action="att-preview" aria-pressed={!!vorschau[a.index]} onclick={() => void vorschauUmschalten(a)}
                >{vorschau[a.index] ? $t("mail_att_preview_hide") : $t("mail_att_preview")}</button
              >{/if}
          </div>
          {#if gespeichert[a.index]}
            <div class="att-row att-saved" role="status" data-testid="att-saved">
              <span>{fill($t("mail_att_saved"), { path: gespeichert[a.index] })}</span>
              <button type="button" class="btn sm ghost" data-action="att-reveal" onclick={() => ordnerOeffnen(gespeichert[a.index])}>{$t("xfer_open_folder")}</button>
            </div>
          {/if}
          {#if vorschau[a.index]}<img class="att-img" src={vorschau[a.index]} alt={a.name} data-testid="att-img" />{/if}
        {/each}
        {#if anhangFehler}<p class="form-error" role="alert">{anhangFehler}</p>{/if}
      </div>
    {/if}
    <div class="actions">
      {#if rubrik}
        <button type="button" class="btn" data-action="reply-board" onclick={() => onreplyboard?.()}><Icon name="reply" small />{$t("mail_reply_board")}</button>
        <button type="button" class="btn" data-action="reply" onclick={onreply}><Icon name="reply" small />{$t("mail_reply_personal")}</button>
      {:else if empfangen}
        <button type="button" class="btn" data-action="reply" onclick={onreply}><Icon name="reply" small />{$t("mail_reply")}</button>
      {/if}
      {#if onforward && message.folder !== "outbox" && !message.encrypted}
        <button type="button" class="btn" data-action="forward" onclick={onforward}><Icon name="forward" small />{$t("mail_forward")}</button>
      {/if}
      {#if empfangen}
        <button type="button" class="btn" data-action="headers" title={$t("mail_headers_title")} aria-pressed={kopfOffen} onclick={kopfUmschalten}>{$t("mail_headers")}</button>
        <button type="button" class="btn" data-action="toggle-read" onclick={() => ontoggleread?.(message.unread)}
          >{message.unread ? $t("mail_mark_read") : $t("mail_mark_unread")}</button
        >
      {/if}
      <button type="button" class="btn" data-action="search" title={$t("mail_search")} aria-label={$t("mail_search")} aria-pressed={sucheOffen} onclick={() => (sucheOffen ? sucheSchliessen() : sucheOeffnen())}><Icon name="search" small /></button>
      <button type="button" class="btn danger" data-action="delete" onclick={() => (bestaetigen = true)}><Icon name="trash" small />{$t("mail_delete")}</button>
    </div>
    {#if bestaetigen}
      <div class="confirm" role="alertdialog" aria-label={$t("mail_delete")}>
        <Icon name="info" small /><span>{$t(deleteConfirmKey(message.folder))}</span>
        <button type="button" class="btn sm ghost" data-action="delete-no" onclick={() => (bestaetigen = false)}>{$t("cancel")}</button>
        <button
          type="button"
          class="btn sm danger"
          data-action="delete-yes"
          onclick={() => {
            bestaetigen = false;
            ondelete();
          }}>{$t("mail_delete_ok")}</button
        >
      </div>
    {/if}
    {#if kopfOffen}
      {#if kopfLaedt}<p class="mraw" data-testid="headers">{$t("mail_loading")}</p>
      {:else if kopfFehler}<p class="form-error" role="alert">{kopfFehler}</p>
      {:else}<pre class="mraw" data-testid="headers">{kopf?.trimEnd() || $t("mail_headers_none")}</pre>{/if}
    {/if}
    {#snippet mk(s: string, off: number)}{#if treffer.length}{#each segments(s, off, treffer, 0) as g, k (k)}{#if g.hit >= 0}<mark class="hit" class:cur={g.hit === aktuell}>{g.text}</mark>{:else}{g.text}{/if}{/each}{:else}{s}{/if}{/snippet}
    {#if ohneText}
      <div class="inbox-hint" data-testid="in-box">
        <p><b>{$t("mail_in_box")}</b></p>
        {#if binaer}
          <p data-testid="fetch-binary">{$t("mail_radio_binary")}</p>
          {#if holtGerade}
            <p class="pending" data-testid="fetch-running"><Icon name="sync" small />{binFortschritt || fortschritt}</p>
            <div class="actions">
              <button type="button" class="btn" data-action="radio-fetch-abort" title={$t("mail_fetch_abort_title")} onclick={() => void holenAbbrechen(true)}><Icon name="x" small />{$t("mail_fetch_abort")}</button>
            </div>
          {:else if binFrage}
            <p class="pending" data-testid="fetch-bin-confirm">{$t("mail_radio_binary_confirm")}</p>
            <div class="actions">
              <button type="button" class="btn primary" data-action="radio-fetch-bin-ok" disabled={holt} onclick={() => void binHolen()}>{$t("mail_radio_fetch_now")}</button>
              <button type="button" class="btn ghost" data-action="radio-fetch-bin-no" onclick={() => (binFrage = false)}>{$t("mail_radio_binary_later")}</button>
            </div>
          {:else}
            <div class="actions">
              <button type="button" class="btn primary" data-action="radio-fetch-bin" onclick={() => (binFrage = true)}>{$t("mail_radio_fetch_bin")}</button>
            </div>
          {/if}
        {:else}
          <p>{$t("mail_in_box_hint")}</p>
          {#if holtGerade}
            <p class="pending" data-testid="fetch-running"><Icon name="sync" small />{fortschritt}</p>
            <div class="actions">
              <button type="button" class="btn" data-action="radio-fetch-abort" title={$t("mail_fetch_abort_title")} onclick={() => void holenAbbrechen(true)}><Icon name="x" small />{$t("mail_fetch_abort")}</button>
            </div>
          {:else}
            {#if vorgemerktJetzt}
              <p class="pending" data-testid="fetch-pending"><Icon name="check" small />{$t("mail_fetch_pending")}</p>
            {/if}
            <div class="actions">
              {#if !vorgemerktJetzt}
                <button type="button" class="btn" data-action="radio-fetch" title={$t("mail_radio_fetch_title")} disabled={holt} onclick={() => void funkHolen(false)}><Icon name="clock" small />{$t("mail_radio_fetch")}</button>
              {/if}
              <button type="button" class="btn primary" data-action="radio-fetch-now" title={$t("mail_radio_fetch_now_title")} disabled={holt} onclick={() => void funkHolen(true)}>{$t("mail_radio_fetch_now")}</button>
              {#if vorgemerktJetzt}
                <button type="button" class="btn ghost" data-action="radio-fetch-cancel" onclick={() => void holenAbbrechen(false)}>{$t("mail_fetch_cancel")}</button>
              {/if}
            </div>
          {/if}
        {/if}
        {#if holeFehler}<p class="form-error" role="alert">{holeFehler}</p>{/if}
      </div>
    {:else if ist7plus && !aufgeklappt && !sucheOffen}
      <button type="button" class="btn sm ghost sp-fold" data-action="sp-expand" onclick={() => (aufgeklappt = true)}
        ><Icon name="down" small />{fill($t("mail_7p_binary"), { n: String(zeilenAnzahl) })}</button
      >
    {:else}
      {#if ist7plus}<button type="button" class="btn sm ghost sp-fold" data-action="sp-collapse" onclick={() => (aufgeklappt = false)}><Icon name="up" small />{$t("mail_7p_collapse")}</button>{/if}
      <div class="mbody" class:enc={!!offen} bind:this={koerper}>{#each teile as p, j (j)}{#if p.kind === "url"}<span class="lnk" role="link" tabindex="0" title={p.value} onclick={() => linkOeffnen(p.value)} onkeydown={(ev) => beiTaste(ev, () => linkOeffnen(p.value))}>{@render mk(p.value, offs[j])}</span>{:else if p.kind === "call"}<span class="cs" role="link" tabindex="0" onclick={(ev) => rufzeichen(p.value, ev)} onkeydown={(ev) => beiTaste(ev, () => rufzeichen(p.value, ev))}>{@render mk(p.value, offs[j])}</span>{:else}{@render mk(p.value, offs[j])}{/if}{/each}</div>
    {/if}
  </article>
  {#if menue}<CallMenu call={menue.call} x={menue.x} y={menue.y} onclose={() => (menue = null)} />{/if}
</div>
