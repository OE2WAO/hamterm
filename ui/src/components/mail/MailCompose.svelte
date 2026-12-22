<script lang="ts">
  import { engineText, errText } from "../../lib/engineText";
  import { renderTextPreview } from "../../lib/api";
  import { textOf } from "../../lib/placeholders";
  // Schreiben im Leserbereich: neue Mail, Antwort, Rubrik-Beitrag (Felder
  // Rubrik und Verteiler statt „An“) oder Mail im Postausgang bearbeiten.
  // Mit Notfallfunktionen: Schalter „Verschlüsseln“ (an eine Person nur mit
  // bekanntem, nicht strittigem Schlüssel; an eine Rubrik nur mit gewähltem
  // Gruppenschlüssel; sonst gesperrt mit Grund).
  // „Senden über“ PR-Box oder Winlink: bei Winlink ohne Verschlüsseln-Schalter
  // (Text-Signatur wie bei der PR-Box), mit Adressprüfung wie im Backend, Betreff bis 128
  // Zeichen und Größenhinweis bei großen Anhängen.
  import { untrack } from "svelte";
  import { get } from "svelte/store";
  import Icon from "../Icon.svelte";
  import { t, fill } from "../../lib/i18n";
  import { open as dateiWaehlen } from "@tauri-apps/plugin-dialog";
  import { formatBytes } from "../../lib/format";
  import {
    groupKeys,
    mailEncryptTarget,
    mailFilesInfo,
    mailQueue,
    mailQueueEncrypted,
    mailCancelFetch,
    mailDraftDelete,
    mailRadioAbort,
    mailRequestFetch,
    mailSyncNow,
    mailUpdateOutbox,
    winlinkQueue,
    type GroupKeyEntry,
    type MailAccount,
    type MailEncryptTarget,
    type MailAttachment,
    type MailFileInfo,
  } from "../../lib/api";
  import { settings, showNotice, transferRates, transfers } from "../../lib/stores";
  import { durationParts, isActive, percent } from "../../lib/transfer";
  import {
    activeMailCall,
    stateOf,
    airtimeMinutes,
    bulletinTo,
    hasLongLines,
    isBulletinRecipient,
    mailStates,
    RADIO_RATE_1200,
    draftSavedNotice,
    draftSession,
    saveOpenDraft,
    SUBJECT_MAX,
    tcpUsable,
    updateDraft,
    type Draft,
  } from "../../lib/mail";
  import { mailConfigured } from "../../lib/ownCalls";
  import { splitWinlinkAddrs, winlinkAddressValid, winlinkAllowed, winlinkEnabled, WINLINK_ATTACH_WARN, WINLINK_SUBJECT_MAX } from "../../lib/winlink";

  let {
    draft,
    seq,
    homeBbs,
    onqueued,
    ondiscard,
    onradio,
    onclose,
    onsaved,
  }: {
    draft: Draft;
    /** Nummer des offenen Entwurfs (Eingaben werden dorthin übernommen). */
    seq: number;
    /** Heimat-Box für den Hinweis bei Empfängern ohne „@ BOX“. */
    homeBbs: string;
    /** Eingereiht; `account` = Konto, über das gesendet wird (fehlt = PR-Box). */
    onqueued: (account?: MailAccount) => void;
    /** Nach der Bestätigung: Entwurf verwerfen (Postausgang: löschen). */
    ondiscard: () => void;
    /** Senden über Funk freigegeben bzw. aufgehoben: Mail neu laden, Auswahl bleibt. */
    onradio?: (id: number) => void;
    /** Schließen ohne Löschen (nach „Als Entwurf speichern“ in der Rückfrage). */
    onclose?: () => void;
    /** Entwurf gespeichert (Liste neu laden). */
    onsaved?: () => void;
  } = $props();

  const d0 = untrack(() => draft);
  /** Rufzeichen, von dem die Mail ausgeht: fest, auch beim Antworten auf die Mail eines anderen Rufzeichens. */
  const call = (d0.call || activeMailCall()).trim().toUpperCase();
  let mailState = $derived(stateOf($mailStates, call));
  /** Rubrik-Beitrag: eigene Felder für Rubrik und Verteiler. */
  const beitrag = d0.board !== undefined;
  let board = $state(d0.board ?? "");
  let dist = $state(d0.dist ?? "");
  let toFeld = $state(d0.to);
  let to = $derived(beitrag ? (board.trim() && dist.trim() ? bulletinTo(board, dist) : "") : toFeld);
  let subject = $state(d0.subject);
  let body = $state(d0.body);
  let fehler = $state("");
  let laeuft = $state(false);
  let bestaetigen = $state(false);
  let bearbeiten = d0.id !== null;
  /** Gespeicherter Entwurf, den dieses Fenster fortsetzt (nach dem ersten Speichern gesetzt). */
  let entwurfId = $state<number | null>(d0.draftId ?? null);
  /** Entwurf geöffnet: Anhänge, deren Datei fehlt. */
  const fehlend = d0.missing ?? [];

  // ---- Senden über: PR-Box oder Winlink (nur neue persönliche Mails) ----
  let wlAn = $derived(winlinkEnabled($settings, call));
  // Ist die Optionsseite Winlink ausgeblendet, nicht auf sie verweisen.
  let wlAusText = $derived(winlinkAllowed($settings) ? "mail_wl_off" : "mail_wl_unavailable");
  let prOk = $derived(mailConfigured($settings, call));
  /** Wahl „Senden über“ zeigen: Winlink eingeschaltet oder gewünscht (Antwort auf eine Winlink-Mail). */
  let kontoWahl = $derived(!beitrag && !bearbeiten && (wlAn || d0.account === "winlink"));
  /** Vorgabe: Konto des Entwurfs; Winlink aus → PR-Box, sofern eingerichtet. */
  const startKonto: MailAccount = untrack(() =>
    d0.account === "winlink" && !beitrag && !bearbeiten && (winlinkEnabled($settings, call) || !mailConfigured($settings, call)) ? "winlink" : "prbox",
  );
  let konto = $state<MailAccount>(startKonto);
  let wl = $derived(konto === "winlink");
  let wlAdressen = $derived(wl ? splitWinlinkAddrs(toFeld) : []);
  let wlUngueltig = $derived(wlAdressen.filter((a) => !winlinkAddressValid(a)));
  // Betrefflänge wie im Backend: Zeichen (Codepunkte) nach dem Trimmen; Zähler und Grenze gleich gezählt.
  let betreffMax = $derived(wl ? WINLINK_SUBJECT_MAX : SUBJECT_MAX);
  let betreffLaenge = $derived([...subject.trim()].length);
  let betreffLang = $derived(betreffLaenge > betreffMax);
  let wlBetreffLang = $derived(wl && betreffLang);

  // ---- Anhänge: nur neue persönliche Mails ohne Verschlüsselung ----
  /** Ab dieser Gesamtgröße Hinweis aufs Packet-Netz; Grenze wie in Rust (1 MB). */
  const ANHANG_WARN = 50 * 1024;
  const ANHANG_MAX = 1024 * 1024;
  let dateien = $state<MailFileInfo[]>(d0.files ?? []);
  /** Weiterleiten: mitgehende Anhänge der Ursprungsmail. */
  const fwdId = d0.fwd?.id ?? null;
  let weiter = $state<MailAttachment[]>(d0.fwd?.atts ?? []);
  let anhangZahl = $derived(dateien.length + weiter.length);
  /** Postausgang: bleibende Anhänge (nur anzeigen). */
  const behalten = d0.kept ?? [];
  let anhangSumme = $derived(dateien.reduce((n, f) => n + f.size, 0) + weiter.reduce((n, a) => n + a.size, 0));
  /** Über Funk nimmt die Box nur eine Datei je Mail: Hinweis auf die ZIP-Datei vor dem Senden. */
  let alsZip = $derived(anhangZahl + behalten.length > 1);

  // ---- Postausgang: Mail mit Anhang auf Wunsch über Funk senden ----
  let funkMoeglich = $derived(bearbeiten && behalten.length > 0 && !tcpUsable(mailState) && mailState?.radio?.configured === true);
  let funkFrage = $state(false);
  let funkMinuten = $derived(airtimeMinutes((d0.keptBytes ?? 0) / RADIO_RATE_1200));
  /** Der Funk-Lauf sendet gerade diese Mail. */
  let sendetDiese = $derived(
    mailState?.radio?.state === "running" && mailState.progress?.phase === "radio_send" && mailState.progress.mail_id === d0.id,
  );
  /** Laufende DIDADIT-Übertragung: Bytes, Prozent, Restzeit. */
  let funkFortschritt = $derived.by(() => {
    const sid = mailState?.radio_session;
    const x = sid != null ? $transfers[sid] : undefined;
    if (!x || !isActive(x.state) || !(x.size > 0)) return $t("mail_radio_sending");
    const text = fill($t("mail_radio_sending_progress"), { done: formatBytes(x.done), size: formatBytes(x.size), pct: String(percent(x)) });
    const r = sid != null ? $transferRates[sid] : null;
    if (!r) return text;
    const d = durationParts(Math.max(0, x.size - x.done), r);
    return `${text}, ${fill($t(d.unit === "s" ? "mail_fetch_eta_s" : "mail_fetch_eta_min"), { n: String(d.n) })}`;
  });
  /** Freigabe aufheben; mit `laufend` auch den Funk-Lauf abbrechen. */
  async function funkAufheben(laufend: boolean): Promise<void> {
    if (d0.id === null) return;
    fehler = "";
    try {
      await mailCancelFetch(d0.id);
      if (laufend) await mailRadioAbort(call);
      onradio?.(d0.id);
    } catch (err) {
      fehler = errText(err);
    }
  }
  async function funkSenden(): Promise<void> {
    if (laeuft || d0.id === null) return;
    const an = to.trim();
    const betreff = subject.trim();
    if (!an) {
      fehler = $t("mail_err_to");
      return;
    }
    if (!betreff) {
      fehler = $t("mail_err_subject");
      return;
    }
    fehler = "";
    laeuft = true;
    try {
      // Geänderter Text geht mit; dann freigeben und gleich über Funk senden.
      await mailUpdateOutbox(d0.id, an, betreff, body.trimEnd());
      await mailRequestFetch(d0.id, true);
      // Mail bleibt offen und zeigt den Fortschritt.
      if (onradio) onradio(d0.id);
      else onqueued();
    } catch (err) {
      fehler = errText(err);
    } finally {
      laeuft = false;
      funkFrage = false;
    }
  }

  async function anhaengen(): Promise<void> {
    let wahl: string | string[] | null;
    try {
      wahl = await dateiWaehlen({ multiple: true, directory: false });
    } catch (err) {
      fehler = errText(err);
      return;
    }
    const pfade = (Array.isArray(wahl) ? wahl : wahl ? [wahl] : []).filter((p) => !dateien.some((f) => f.path === p));
    if (!pfade.length) return;
    try {
      dateien = [...dateien, ...(await mailFilesInfo(pfade))];
      fehler = "";
    } catch (err) {
      fehler = fill($t("mail_att_add_error"), { message: errText(err) });
    }
  }

  let langeZeilen = $derived(hasLongLines(body));
  let rubrik = $derived(!beitrag && !wl && isBulletinRecipient(to));
  let ohneBox = $derived(!beitrag && !wl && to.trim() !== "" && !to.includes("@"));

  // ---- Verschlüsseln (nur neue Mails; Postausgangs-Mails bleiben, wie sie sind) ----
  let kannVerschl = $derived($settings?.advanced?.emergency?.enabled === true && !bearbeiten && !wl);
  /** An eine Rubrik: nur mit Gruppenschlüssel. */
  let gruppeNoetig = $derived(beitrag || rubrik);
  /** Haken bleibt gesetzt, bis der Nutzer ihn entfernt (nie still Klartext). */
  let verschl = $state(d0.encrypt === true);
  /** Winlink: Senden gesperrt (aus, ungültige Adresse, Betreff zu lang, weitergeleitete Anhänge, „Inhalt schützen“ gesetzt). */
  let wlSperre = $derived(wl && (!wlAn || wlUngueltig.length > 0 || wlBetreffLang || weiter.length > 0 || verschl));
  // Signatur: nur bei neuen Mails (im Postausgang steht sie schon im Text).
  let sigVorlage = $derived($settings ? textOf($settings.texts, "mail_signature") : null);
  let sigMoeglich = $derived(!bearbeiten && !!sigVorlage?.enabled && sigVorlage.text.trim() !== "");
  let signatur = $state(d0.signature !== false);
  /** Trennzeile vor der Signatur (Usenet-Brauch: zwei Striche, Leerzeichen). */
  const SIG_SEP = "-- \n";
  /** Fertig ersetzte Signatur für die Vorschau unter dem Text (und zum Anhängen). */
  let sigText = $state("");
  $effect(() => {
    const vorlage = sigMoeglich && sigVorlage ? sigVorlage.text : "";
    if (!vorlage) {
      sigText = "";
      return;
    }
    let aktuell = true;
    renderTextPreview(vorlage, false, call).then(
      (r) => {
        if (aktuell) sigText = r.text.trimEnd();
      },
      () => {
        if (aktuell) sigText = vorlage.trimEnd();
      },
    );
    return () => {
      aktuell = false;
    };
  });
  /** Text enthält schon eine Signatur (Zeile „-- “): nichts anhängen. */
  let hatSignatur = $derived(/(^|\n)-- \n/.test(body + "\n"));
  let sigZeigen = $derived(sigMoeglich && signatur && !hatSignatur && sigText !== "");
  let gruppen = $state<GroupKeyEntry[] | null>(null);
  let lesbar = $derived((gruppen ?? []).filter((g) => g.readable !== false));
  let gruppe = $state("");
  let ziel = $state<MailEncryptTarget | null>(null);
  let zielNr = 0;

  $effect(() => {
    if (!kannVerschl || !gruppeNoetig || gruppen !== null) return;
    untrack(() => {
      groupKeys()
        .then((g) => (gruppen = g))
        .catch(() => (gruppen = []));
    });
  });

  $effect(() => {
    const an = to.trim();
    const nr = ++zielNr;
    // Neuer Empfänger: nie den Schlüssel des vorigen stehen lassen.
    ziel = null;
    if (!kannVerschl || gruppeNoetig || !an) return;
    untrack(() => {
      mailEncryptTarget(call, an)
        .then((z) => {
          if (nr === zielNr) ziel = z;
        })
        .catch(() => {
          if (nr === zielNr) ziel = null;
        });
    });
  });

  /** i18n-Schlüssel des Sperrgrunds; leer = frei. */
  let sperre = $derived.by(() => {
    if (gruppeNoetig) return gruppen !== null && !lesbar.length ? "mail_enc_blocked_no_groups" : "";
    if (!to.trim()) return "mail_enc_blocked_no_to";
    return ziel?.blocked ? `mail_enc_blocked_${ziel.blocked}` : "";
  });
  let frei = $derived(!sperre && (gruppeNoetig ? lesbar.length > 0 : !!ziel?.target));

  /** i18n-Schlüssel des Grunds, warum gerade nicht verschlüsselt werden kann. */
  function grundOhneVerschl(): string {
    if (!kannVerschl) return "mail_enc_blocked_emergency_off";
    if (sperre) return sperre;
    return gruppeNoetig ? "mail_enc_blocked_no_groups" : "mail_enc_blocked_pending";
  }

  // Eingaben laufend in den offenen Entwurf übernehmen (überlebt das Verlassen der Ansicht).
  let felder = $derived.by(() => {
    // Konto unverändert: wie im Entwurf (sonst gälte eine Antwort mit ausgeschaltetem Winlink sofort als geändert).
    const account = konto === startKonto ? d0.account : konto;
    // „Senden über“ wie angezeigt: dorthin speichern Knopf und Rückfrage den Entwurf.
    return beitrag
      ? { to, subject, body, board, dist, encrypt: verschl, signature: signatur, sendAccount: "prbox" as MailAccount }
      : { to, subject, body, encrypt: verschl, signature: signatur, files: dateien, fwd: fwdId === null ? undefined : { id: fwdId, atts: weiter }, account, sendAccount: konto };
  });
  $effect(() => {
    const f = felder;
    untrack(() => updateDraft(seq, f));
  });

  /** „Als Entwurf speichern“ (nur lokal); mit „Senden über“ als Konto (ein anderes verschiebt den Entwurf). */
  async function entwurfSpeichern(): Promise<boolean> {
    if (laeuft) return false;
    fehler = "";
    laeuft = true;
    try {
      updateDraft(seq, felder);
      const id = await saveOpenDraft();
      if (id !== null) entwurfId = id;
      showNotice(draftSavedNotice(get(draftSession)?.current));
      onsaved?.();
      return true;
    } catch (err) {
      fehler = errText(err);
      return false;
    } finally {
      laeuft = false;
    }
  }

  /** Nach dem Einreihen: der Entwurf ist erledigt (Fehler beim Löschen stören das Senden nicht). */
  async function entwurfErledigt(): Promise<void> {
    if (entwurfId === null) return;
    await mailDraftDelete(entwurfId).catch(() => {});
  }

  async function senden(e: Event): Promise<void> {
    e.preventDefault();
    if (laeuft) return;
    const an = to.trim();
    const betreff = subject.trim();
    if (beitrag && !board.trim()) {
      fehler = $t("mail_err_board");
      return;
    }
    if (beitrag && !dist.trim()) {
      fehler = $t("mail_err_dist");
      return;
    }
    if (!an) {
      fehler = $t("mail_err_to");
      return;
    }
    if (!betreff) {
      fehler = $t("mail_err_subject");
      return;
    }
    if (wl) {
      await winlinkSenden(an, betreff);
      return;
    }
    if (betreffLang) {
      fehler = fill($t("mail_subject_long"), { max: String(SUBJECT_MAX) });
      return;
    }
    let text = body.trimEnd();
    if (sigMoeglich && signatur && sigVorlage) {
      text = await mitSignatur(text, sigVorlage.text);
    }
    // Haken gesetzt, aber gerade nicht verschlüsselbar: abbrechen, nie im Klartext senden.
    if (verschl && !(kannVerschl && frei)) {
      fehler = fill($t("mail_enc_err_impossible"), { reason: $t(grundOhneVerschl()) });
      return;
    }
    const mitVerschl = verschl;
    if (anhangZahl && (rubrik || beitrag)) {
      fehler = $t("mail_att_personal_only");
      return;
    }
    if (anhangZahl && mitVerschl) {
      fehler = $t("mail_att_no_encrypt");
      return;
    }
    if (anhangSumme > ANHANG_MAX) {
      fehler = fill($t("mail_att_too_big"), { size: formatBytes(anhangSumme), max: formatBytes(ANHANG_MAX) });
      return;
    }
    if (mitVerschl && gruppeNoetig && !gruppe) {
      fehler = $t("mail_enc_err_group");
      return;
    }
    fehler = "";
    laeuft = true;
    try {
      if (mitVerschl) {
        await mailQueueEncrypted(call, an, betreff, text, gruppeNoetig ? gruppe : null);
      } else if (d0.id === null) {
        if (fwdId !== null && weiter.length)
          await mailQueue(
            call,
            an,
            betreff,
            text,
            dateien.map((f) => f.path),
            { id: fwdId, indices: weiter.map((a) => a.index) },
          );
        else if (dateien.length)
          await mailQueue(
            call,
            an,
            betreff,
            text,
            dateien.map((f) => f.path),
          );
        else await mailQueue(call, an, betreff, text);
      } else {
        await mailUpdateOutbox(d0.id, an, betreff, text);
        // Ändern stößt keinen Abgleich an; „Senden“ soll sofort senden.
        await mailSyncNow(call).catch(() => {});
      }
      await entwurfErledigt();
      onqueued();
    } catch (err) {
      fehler = errText(err);
    } finally {
      laeuft = false;
    }
  }

  /** Neue Nachricht in den Winlink-Postausgang (mit Text-Signatur, ohne Verschlüsseln). */
  async function winlinkSenden(an: string, betreff: string): Promise<void> {
    // „Verschlüsseln“ gesetzt: nie still im Klartext über Winlink senden.
    if (verschl) {
      fehler = $t("mail_wl_enc");
      return;
    }
    if (!wlAn) {
      fehler = fill($t(wlAusText), { call });
      return;
    }
    if (wlUngueltig.length) {
      fehler = fill($t("mail_wl_addr_invalid"), { addr: wlUngueltig.join(", ") });
      return;
    }
    if (wlBetreffLang) {
      fehler = fill($t("mail_wl_subject_long"), { max: String(WINLINK_SUBJECT_MAX) });
      return;
    }
    if (weiter.length) {
      fehler = $t("mail_wl_fwd_att");
      return;
    }
    // Text-Signatur (Optionen → Texte) wie bei der PR-Box.
    const text = sigMoeglich && signatur && sigVorlage ? await mitSignatur(body.trimEnd(), sigVorlage.text) : body.trimEnd();
    fehler = "";
    laeuft = true;
    try {
      await winlinkQueue(
        call,
        splitWinlinkAddrs(an),
        [],
        betreff,
        text,
        dateien.map((f) => f.path),
      );
      await entwurfErledigt();
      onqueued("winlink");
    } catch (err) {
      fehler = errText(err);
    } finally {
      laeuft = false;
    }
  }

  /** Hängt die Signatur mit der Trennzeile „-- “ an; steht schon eine Signatur im Text, bleibt er. */
  async function mitSignatur(text: string, vorlage: string): Promise<string> {
    if (/(^|\n)-- \n/.test(text + "\n")) return text;
    let sig = vorlage;
    try {
      sig = (await renderTextPreview(vorlage, false, call)).text;
    } catch {
      // Vorschau nicht verfügbar: Vorlage unverändert.
    }
    sig = sig.trimEnd();
    return sig ? `${text}\n\n-- \n${sig}` : text;
  }

  function verwerfen(): void {
    // Leerer neuer Entwurf: ohne Rückfrage.
    const leer = beitrag ? !subject.trim() && !body.trim() : !to.trim() && !subject.trim() && !body.trim();
    if (!bearbeiten && entwurfId === null && leer) ondiscard();
    else bestaetigen = true;
  }
</script>

<form class="reader compose" onsubmit={senden} novalidate autocomplete="off">
  <h1>{$t(bearbeiten ? "mail_edit_title" : beitrag ? "mail_post_title" : "mail_compose_title")}</h1>
  <p class="mhint" data-mail-from>{fill($t("ml_from"), { call })}</p>
  {#if d0.held}<p class="form-error" role="alert" data-hint="held">{$t("mail_held_hint")}</p>
  {:else if d0.error}<p class="form-error" role="alert">{fill($t("mail_send_failed"), { error: engineText(d0.error, $t) })}</p>{/if}
  {#if kontoWahl}
    <label class="field"
      ><span>{$t("mail_send_via")}</span><select id="mc-account" bind:value={konto}
        ><option value="prbox" disabled={!prOk}>{$t("mail_account_prbox")}</option><option value="winlink" disabled={!wlAn || verschl}>{$t("mail_account_winlink")}</option></select
      >{#if !wlAn}<small class="mhint warn" data-hint="wl-off">{fill($t(wlAusText), { call })}</small>
      {:else if verschl}<small class="mhint warn" data-hint="wl-enc">{$t("mail_wl_enc")}</small>{/if}</label
    >
  {/if}
  {#if beitrag}
    <div class="row2">
      <label class="field"
        ><span>{$t("mail_board")}</span><input id="mc-board" type="text" class="mono" spellcheck="false" maxlength="30" bind:value={board} /></label
      >
      <label class="field"
        ><span>{$t("mail_dist")}</span><input
          id="mc-dist"
          type="text"
          class="mono"
          spellcheck="false"
          maxlength="30"
          placeholder={$t("mail_dist_ph")}
          bind:value={dist}
        /></label
      >
    </div>
    {#if to}<small class="mhint warn" data-hint="public">{fill($t("mail_bulletin_public"), { to })}</small>{/if}
  {:else}
    <label class="field"
      ><span>{$t("mail_to")}</span><input
        id="mc-to"
        type="text"
        class="mono"
        spellcheck="false"
        placeholder={$t(wl ? "mail_wl_to_ph" : "mail_to_ph")}
        bind:value={toFeld}
      />{#if wl && wlUngueltig.length}<small class="mhint warn" data-hint="wl-addr">{fill($t("mail_wl_addr_invalid"), { addr: wlUngueltig.join(", ") })}</small
        >{:else if rubrik}<small class="mhint warn">{$t("mail_bulletin_hint")}</small>{:else if ohneBox && homeBbs}<small>{fill($t("mail_home_hint"), { bbs: homeBbs })}</small>{/if}</label
    >
  {/if}
  <label class="field"
    ><span>{$t("mail_subject")}</span><input id="mc-subject" type="text" bind:value={subject} /></label
  >
  <span class="cnt" aria-hidden="true">{betreffLaenge}/{betreffMax}</span>
  {#if wlBetreffLang}<small class="mhint warn" data-hint="wl-subject">{fill($t("mail_wl_subject_long"), { max: String(WINLINK_SUBJECT_MAX) })}</small>
  {:else if betreffLang}<small class="mhint warn" data-hint="subject-long">{fill($t("mail_subject_long"), { max: String(SUBJECT_MAX) })}</small>{/if}
  <!-- Bei Winlink kein Schalter; ist „Verschlüsseln“ noch gesetzt, bleibt er zum Ausschalten sichtbar. -->
  {#if (!wl && kannVerschl) || verschl}
    <div class="menc-row" class:on={verschl}>
      <label class="menc-switch"
        ><input id="mc-encrypt" type="checkbox" bind:checked={verschl} disabled={!frei && !verschl} /><Icon name="lock" small /><span>{$t("mail_enc_toggle")}</span></label
      >
      {#if sperre}<small class="mhint" data-hint="enc-blocked">{$t(sperre)}</small>
      {:else if gruppeNoetig && lesbar.length}
        <label class="menc-group"
          ><span>{$t("mail_enc_group_label")}</span><select id="mc-group" bind:value={gruppe}
            ><option value="">{$t("mail_enc_group_choose")}</option>{#each lesbar as g (g.id)}<option value={g.id}>{g.name}</option>{/each}</select
          ></label
        >
      {:else if ziel?.target}<small class="mhint" data-hint="enc-key"
          >{fill($t("mail_enc_person_key"), { call: ziel.target.call, fp: ziel.target.fingerprint, status: $t(`mail_enc_trust_${ziel.target.status}`) })}</small
        >{/if}
      {#if verschl}<small class="mhint enc" data-hint="enc-info">{$t("mail_enc_info")}</small>{/if}
    </div>
  {/if}
  {#if sigMoeglich}
    <label class="msig" title={$t("mail_signature_title")}
      ><input id="mc-signature" type="checkbox" bind:checked={signatur} /><span>{$t("mail_signature")}</span></label
    >
  {/if}
  <label class="field"><span>{$t("mail_text")}</span><textarea id="mc-body" spellcheck="false" class:enc={verschl} bind:value={body}></textarea></label>
  {#if sigZeigen}
    <div class="msig-preview" data-testid="mc-signature-preview" aria-label={$t("mail_signature_preview")} title={$t("mail_signature_preview_title")}>
      <pre>{SIG_SEP + sigText}</pre>
    </div>
  {/if}
  {#if !beitrag && (!bearbeiten || behalten.length)}
    <div class="att-box att-compose" data-testid="mc-attachments">
      <div class="att-head">
        <Icon name="clip" small /><b>{$t("mail_att_title")}</b>
        {#if !bearbeiten}
          <button type="button" class="btn sm" data-action="attach" disabled={(!wl && verschl) || rubrik} onclick={() => void anhaengen()}
            ><Icon name="plus" small />{$t("mail_att_add")}</button
          >
        {/if}
      </div>
      {#each behalten as name (name)}
        <div class="att-row" data-kept><span class="att-name">{name}</span><small class="att-size">{$t("mail_att_kept")}</small></div>
      {/each}
      {#each weiter as a (a.index)}
        <div class="att-row" data-fwd={a.name}>
          <span class="att-name">{a.name}</span><span class="att-size">{formatBytes(a.size)}</span>
          <button
            type="button"
            class="btn sm ghost"
            data-action="att-remove"
            title={$t("mail_att_remove")}
            aria-label={$t("mail_att_remove")}
            onclick={() => (weiter = weiter.filter((x) => x.index !== a.index))}><Icon name="x" small /></button
          >
        </div>
      {/each}
      {#each dateien as f (f.path)}
        <div class="att-row" data-file={f.name}>
          <span class="att-name">{f.name}</span><span class="att-size">{formatBytes(f.size)}</span>
          <button
            type="button"
            class="btn sm ghost"
            data-action="att-remove"
            title={$t("mail_att_remove")}
            aria-label={$t("mail_att_remove")}
            onclick={() => (dateien = dateien.filter((x) => x.path !== f.path))}><Icon name="x" small /></button
          >
        </div>
      {/each}
      {#if wl}
        {#if anhangSumme > WINLINK_ATTACH_WARN}<small class="mhint warn" data-hint="wl-att-large"
            >{fill($t("mail_wl_att_large"), { size: formatBytes(anhangSumme), max: formatBytes(WINLINK_ATTACH_WARN) })}</small
          >{/if}
        {#if weiter.length}<small class="mhint warn" data-hint="wl-fwd-att">{$t("mail_wl_fwd_att")}</small>{/if}
      {:else if verschl}<small class="mhint" data-hint="att-encrypt">{$t("mail_att_no_encrypt")}</small>
      {:else if rubrik}<small class="mhint warn" data-hint="att-personal">{$t("mail_att_personal_only")}</small>
      {:else if anhangSumme > ANHANG_MAX}<small class="mhint warn" data-hint="att-too-big"
          >{fill($t("mail_att_too_big"), { size: formatBytes(anhangSumme), max: formatBytes(ANHANG_MAX) })}</small
        >
      {:else if anhangSumme > ANHANG_WARN}<small class="mhint warn" data-hint="att-large">{fill($t("mail_att_large"), { size: formatBytes(anhangSumme) })}</small>{/if}
      {#if alsZip && !wl && !verschl && !rubrik}<small class="mhint" data-hint="att-zip">{$t("mail_att_zip_hint")}</small>{/if}
    </div>
  {/if}
  {#if fehlend.length}<p class="mhint warn" data-hint="draft-missing"><Icon name="info" small /><span>{fill($t("mail_draft_missing"), { files: fehlend.join(", ") })}</span></p>{/if}
  {#if langeZeilen}<p class="mhint warn" data-hint="long-lines"><Icon name="info" small /><span>{$t("mail_long_lines")}</span></p>{/if}
  {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
  {#if funkMoeglich && (d0.radioRelease || funkFrage)}
    <div class="att-radio" data-testid="radio-send">
      {#if d0.radioRelease && sendetDiese}
        <p class="pending" data-testid="radio-sending"><Icon name="sync" small />{funkFortschritt}</p>
        <div class="actions">
          <button type="button" class="btn" data-action="radio-send-abort" onclick={() => void funkAufheben(true)}><Icon name="x" small />{$t("mail_fetch_abort")}</button>
        </div>
      {:else if d0.radioRelease}
        <p class="pending" data-hint="radio-released"><Icon name="check" small />{$t("mail_radio_send_released")}</p>
        <div class="actions">
          <button type="button" class="btn ghost" data-action="radio-send-cancel" onclick={() => void funkAufheben(false)}>{$t("mail_radio_send_cancel")}</button>
        </div>
      {:else}
        <p class="mhint warn" data-testid="radio-send-confirm">
          {fill($t("mail_radio_send_confirm"), { min: String(funkMinuten), size: formatBytes(d0.keptBytes ?? 0) })}
          {#if alsZip}{fill($t("mail_radio_send_zip"), { n: String(behalten.length) })}{/if}
        </p>
        <div class="actions">
          <button type="button" class="btn primary" data-action="radio-send-ok" disabled={laeuft} onclick={() => void funkSenden()}
            ><Icon name="send" small />{$t("mail_radio_send_now")}</button
          >
          <button type="button" class="btn ghost" data-action="radio-send-no" onclick={() => (funkFrage = false)}>{$t("cancel")}</button>
        </div>
      {/if}
    </div>
  {/if}
  {#if bestaetigen}
    <div class="confirm" role="alertdialog" aria-label={$t("mail_discard")}>
      <Icon name="info" small /><span>{$t(entwurfId !== null ? "mail_confirm_drafts" : "mail_confirm_outbox")}</span>
      <button type="button" class="btn sm ghost" data-action="discard-no" onclick={() => (bestaetigen = false)}>{$t("cancel")}</button>
      {#if !bearbeiten && entwurfId === null}
        <button
          type="button"
          class="btn sm"
          data-action="discard-save"
          disabled={laeuft}
          onclick={async () => {
            if (await entwurfSpeichern()) {
              bestaetigen = false;
              onclose?.();
            }
          }}>{$t("mail_draft_save")}</button
        >
      {/if}
      <button
        type="button"
        class="btn sm danger"
        data-action="discard-yes"
        onclick={() => {
          bestaetigen = false;
          ondiscard();
        }}>{$t(entwurfId !== null ? "mail_draft_delete_ok" : "mail_discard_ok")}</button
      >
    </div>
  {/if}
  <div class="actions">
    <button type="submit" class="btn primary" disabled={laeuft || wlSperre || betreffLang}><Icon name="send" small /><span>{$t(d0.held ? "mail_send_anyway" : "mail_send")}</span></button>
    {#if funkMoeglich && !d0.radioRelease && !funkFrage}
      <button type="button" class="btn" data-action="radio-send" title={$t("mail_radio_send_hint")} onclick={() => (funkFrage = true)}
        ><Icon name="send" small /><span>{$t("mail_radio_send")}</span></button
      >
    {/if}
    {#if !bearbeiten}
      <button type="button" class="btn" data-action="save-draft" disabled={laeuft} onclick={() => void entwurfSpeichern()}><Icon name="doc" small /><span>{$t("mail_draft_save")}</span></button>
    {/if}
    <button type="button" class="btn ghost" data-action="discard" onclick={verwerfen}>{$t("mail_discard")}</button>
  </div>
</form>
