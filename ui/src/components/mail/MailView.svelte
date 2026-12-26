<script lang="ts">
  // Mail-Ansicht (Mockup v-mail): Ordner links, Liste mit Filter und
  // Abgleichzeile in der Mitte, Leser bzw. Schreiben rechts.
  import { engineText, errText } from "../../lib/engineText";
  import { untrack } from "svelte";
  import { get } from "svelte/store";
  import Icon from "../Icon.svelte";
  import MailList from "./MailList.svelte";
  import MailReader from "./MailReader.svelte";
  import MailCompose from "./MailCompose.svelte";
  import GroupsDialog from "./GroupsDialog.svelte";
  import SevenPlusDialog from "./SevenPlusDialog.svelte";
  import MailboxSelect from "./MailboxSelect.svelte";
  import DropMenu from "../DropMenu.svelte";
  import { t, fill, lang } from "../../lib/i18n";
  import {
    mailBoardFull,
    mailBoardFullStart,
    mailDelete,
    mailDraftDelete,
    mailDraftGet,
    mailGaps,
    mailGet,
    mailLastDist,
    mailList,
    mailLoadOlder,
    mailMarkAllRead,
    mailMarkRead,
    mailRequestGap,
    mailSyncNow,
    winlinkAbort,
    winlinkSyncNow,
    type FullEstimate,
    type MailAccount,
    type MailFolder,
    type MailGap,
    type MailMessage,
    type SevenPlusQueued,
  } from "../../lib/api";
  import { dateStyle, fmtDateTime, fmtTime } from "../../lib/datetime";
  import {
    boardDraft,
    boardReplyDraft,
    forwardDraft,
    boardShort,
    closeDraft,
    composeRequest,
    airtimeMinutes,
    DEFAULT_DIST,
    deriveHomeBbs,
    displayAddress,
    draftDirty,
    draftFromSaved,
    draftSavedNotice,
    draftSession,
    emptyDraft,
    mailCall,
    mailSettings,
    mailSettingsCall,
    mailState,
    mailViewMemory,
    refreshMailStatus,
    replyDraft,
    saveOpenDraft,
    splitBulletin,
    syncReportNotes,
    startDraft,
    tcpUsable,
    refreshWinlinkStatus,
    mailOverviewStore,
    mailStates,
    winlinkStates,
    type Draft,
  } from "../../lib/mail";
  import { callEntry, mailOf } from "../../lib/ownCalls";
  import { winlinkEnabled } from "../../lib/winlink";
  import { mailboxEntries, type MailboxEntry } from "../../lib/mailboxes";
  import RouteButtons from "./RouteButtons.svelte";
  import { changeSettings, settings, settingsPanel, showNotice, view } from "../../lib/stores";

  /** Ort in der Ordnerspalte: Konto (PR-Box oder Winlink), Ordner, Rubrik (nur PR-Box). */
  type Ort = { account: MailAccount; folder: MailFolder; board: string };

  // Zurück aus einer anderen Ansicht: wieder Ort, Filter und Mail von vorher.
  let ort = $state<Ort>({ account: mailViewMemory.account, folder: mailViewMemory.folder, board: mailViewMemory.board });
  let filter = $state(mailViewMemory.filter);
  let liste = $state<MailMessage[]>([]);
  let geladen = $state(false);
  let auswahl = $state<number | null>(mailViewMemory.selected);
  $effect(() => {
    mailViewMemory.account = ort.account;
    mailViewMemory.folder = ort.folder;
    mailViewMemory.board = ort.board;
    mailViewMemory.filter = filter;
    mailViewMemory.selected = auswahl;
  });
  /** Mail von vorher einmal wieder öffnen, sobald die Liste da ist (nicht über einen offenen Entwurf). */
  let wiederOeffnen = mailViewMemory.selected;
  /** Geöffnete Mail samt Text. */
  let offen = $state<MailMessage | null>(null);
  let laedtMail = $state(false);
  /** Offener Entwurf (übersteht den Wechsel in andere Ansichten). */
  let sitzung = $derived($draftSession);
  /** Wartet auf Bestätigung: geänderten Entwurf verwerfen und dann … */
  let rueckfrage = $state<(() => void) | null>(null);
  let fehler = $state("");
  let gruppenOffen = $state(false);
  let siebenPlusOffen = $state(false);
  let aeltereLaeuft = $state(false);
  /** Lücken der geöffneten Rubrik (nicht geholte Titel). */
  let luecken = $state<MailGap[]>([]);
  /** TCP nutzbar: Inhalte kommen über NNTP; sonst über Funk (vormerken). */
  let tcp = $derived(tcpUsable($mailState));
  /** Kontextmenü einer Rubrik und Dialog „Verzeichnis vollständig holen“. */
  let rubrikMenue = $state<{ board: string; anker: HTMLElement } | null>(null);
  let vollDialog = $state<{ board: string; est: FullEstimate } | null>(null);

  // ---- Spaltenbreiten: am Rand von Ordnern bzw. Liste ziehen (oder Pfeil links/rechts,
  // Doppelklick: Standard). Gespeichert in den Einstellungen wie die Monitorhöhe. ----
  type Spalte = "ordner" | "liste";
  const SPALTE = {
    ordner: { min: 140, max: 420, std: 220, key: "mail_folders_width" },
    liste: { min: 220, max: 900, std: 340, key: "mail_list_width" },
  } as const;
  const SPALTEN: Spalte[] = ["ordner", "liste"];
  const SPALTE_SCHRITT = 20;
  const klemm = (w: number, s: Spalte): number => Math.round(Math.min(SPALTE[s].max, Math.max(SPALTE[s].min, w)));
  /** Während des Ziehens bzw. Speicherns die neue Breite, sonst gespeicherter Wert. */
  let ziehBreite = $state<Partial<Record<Spalte, number>>>({});
  let breite = $derived({
    ordner: klemm(ziehBreite.ordner ?? $settings?.ui.mail_folders_width ?? SPALTE.ordner.std, "ordner"),
    liste: klemm(ziehBreite.liste ?? $settings?.ui.mail_list_width ?? SPALTE.liste.std, "liste"),
  });
  let spaltZieh: { s: Spalte; x: number; w: number } | null = null;

  function spaltBeginn(s: Spalte, e: PointerEvent): void {
    if (e.button !== 0) return;
    e.preventDefault();
    spaltZieh = { s, x: e.clientX, w: breite[s] };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  }

  function spaltBewegung(e: PointerEvent): void {
    if (!spaltZieh) return;
    const { s, x, w } = spaltZieh;
    ziehBreite = { ...ziehBreite, [s]: klemm(w + e.clientX - x, s) };
  }

  function spaltFertig(e: PointerEvent): void {
    if (!spaltZieh) return;
    const s = spaltZieh.s;
    spaltZieh = null;
    (e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId);
    spaltSpeichern(s, breite[s]);
  }

  function spaltTaste(s: Spalte, e: KeyboardEvent): void {
    const d = e.key === "ArrowRight" ? SPALTE_SCHRITT : e.key === "ArrowLeft" ? -SPALTE_SCHRITT : 0;
    if (!d) return;
    e.preventDefault();
    spaltSpeichern(s, klemm(breite[s] + d, s));
  }

  function spaltSpeichern(s: Spalte, w: number): void {
    ziehBreite = { ...ziehBreite, [s]: w };
    const key = SPALTE[s].key;
    void changeSettings((x) => ({ ...x, ui: { ...x.ui, [key]: w } })).finally(() => {
      ziehBreite = { ...ziehBreite, [s]: undefined };
    });
  }

  /** Postfächer (Auswahl „Postfach“); daraus PR-Box bzw. Winlink des gewählten Rufzeichens. */
  let postfaecher = $derived(mailboxEntries($settings, $mailOverviewStore, $mailStates, $winlinkStates));
  let rufGross = $derived($mailCall.trim().toUpperCase());
  /** PR-Box eingerichtet (TCP oder Funk). */
  let prBox = $derived(postfaecher.some((e) => e.call === rufGross && e.account === "prbox"));
  /** Winlink: eingeschaltet, Stand, Postfach da (eingeschaltet oder Winlink-Mails da, nur mit Freigabe). */
  let wlAn = $derived(winlinkEnabled($settings, $mailCall));
  let wlStatus = $derived($winlinkStates[rufGross] ?? null);
  let wlSichtbar = $derived(postfaecher.some((e) => e.call === rufGross && e.account === "winlink"));
  /** Gewählter Eintrag hat ein Konto (sonst Seite „nicht eingerichtet“). */
  let eingerichtet = $derived(prBox || wlSichtbar);
  /** Gewählter Ort gehört zum Winlink-Konto. */
  let wl = $derived(ort.account === "winlink");
  let status = $derived($mailState);
  // Nur Winlink da (PR-Box nicht eingerichtet): gleich ins Winlink-Konto; Winlink-Postfach weg: zurück zur PR-Box.
  $effect(() => {
    if (!prBox && wlSichtbar && ort.account === "prbox") untrack(() => (ort = { account: "winlink", folder: "inbox", board: "" }));
    else if (prBox && !wlSichtbar && ort.account === "winlink") untrack(() => (ort = { account: "prbox", folder: "inbox", board: "" }));
  });
  // Winlink-Stand beim Öffnen, bei anderem Rufzeichen und geänderten Winlink-Einstellungen holen.
  let wlKonfig = $derived(JSON.stringify(callEntry($settings, $mailCall)?.winlink ?? null));
  $effect(() => {
    wlKonfig;
    const c = $mailCall;
    untrack(() => {
      if (c) refreshWinlinkStatus(c);
    });
  });
  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  let heimatBox = $derived.by(() => {
    const m = mailSettings($settings, $mailCall);
    return m.home_bbs.trim().toUpperCase() || deriveHomeBbs(m.host);
  });
  let rubriken = $derived(status?.counts.boards ?? []);

  // Liste laden: bei Ordner-/Filterwechsel und nach jedem Ereignis `mail`.
  let ladeNr = 0;
  async function laden(): Promise<void> {
    const nr = ++ladeNr;
    const { account, folder, board } = ort;
    const call = $mailCall;
    try {
      // PR-Box wie bisher ohne Kontoangabe; Winlink mit `account`.
      const l = account === "winlink" ? await mailList(call, folder, board, filter.trim(), "winlink") : await mailList(call, folder, board, filter.trim());
      if (nr !== ladeNr) return;
      liste = l;
      // Offene Postausgangs-Mail ist weg (gesendet, auch über Funk): Formular schließen.
      const d = get(draftSession);
      if (folder === "outbox" && d && d.current.id !== null && !l.some((x) => x.id === d.current.id)) {
        if (auswahl === d.current.id) auswahl = null;
        closeDraft();
      }
      // Geöffneter Titel ohne Text: Vormerkung und Betreff (z. B. „(BIN)“) aus der Liste übernehmen.
      const o = offen;
      const neu = o && o.body === null ? l.find((x) => x.id === o.id) : undefined;
      // Neuer Betreff ohne Vormerkung: der Inhalt wurde (vermutlich) geholt – ganz nachladen,
      // sonst stünde kurz der alte Titel ohne „(BIN)“ und ohne Text da.
      if (o && neu && !neu.fetch_pending && neu.subject !== o.subject) inhaltNachladen(o.id, neu);
      else if (o && neu && neu.fetch_pending !== o.fetch_pending) offen = { ...o, fetch_pending: neu.fetch_pending };
      if (wiederOeffnen !== null) {
        const m = l.find((x) => x.id === wiederOeffnen);
        wiederOeffnen = null;
        if (!m) auswahl = null;
        else if (!get(draftSession)) void oeffnenJetzt(m);
      }
      luecken = folder === "board" ? await mailGaps(call, board).catch((e) => ((fehler = errText(e)), [])) : [];
      if (nr !== ladeNr) return;
    } catch (e) {
      if (nr === ladeNr) fehler = errText(e);
    } finally {
      if (nr === ladeNr) geladen = true;
    }
  }
  $effect(() => {
    if (!eingerichtet) return;
    ort.account;
    ort.folder;
    ort.board;
    filter;
    $mailCall;
    // Ereignisse des gezeigten Kontos laden neu.
    if (ort.account === "winlink") void wlStatus;
    else void $mailState;
    untrack(() => void laden());
  });

  /** Führt `f` aus; ist der offene Entwurf geändert, erst nach Rückfrage. */
  function mitRueckfrage(f: () => void): void {
    if (draftDirty(get(draftSession))) rueckfrage = f;
    else {
      rueckfrage = null;
      f();
    }
  }

  function rueckfrageJa(): void {
    const f = rueckfrage;
    rueckfrage = null;
    f?.();
  }

  /** Rückfrage: erst als Entwurf speichern (nur lokal), dann weiter. */
  async function rueckfrageSpeichern(): Promise<void> {
    const f = rueckfrage;
    rueckfrage = null;
    fehler = "";
    try {
      await saveOpenDraft();
      showNotice(draftSavedNotice(get(draftSession)?.current));
    } catch (e) {
      fehler = errText(e);
      return;
    }
    f?.();
    void laden();
  }

  /** Neue Mail (kein Postausgang): Rückfrage bietet „Als Entwurf speichern“. */
  let speichernMoeglich = $derived(!!sitzung && sitzung.current.id === null);

  // Wunsch aus dem Rufzeichen-Menü: neue Mail an dieses Rufzeichen.
  $effect(() => {
    const r = $composeRequest;
    if (!r || !eingerichtet) return;
    untrack(() => {
      composeRequest.set(null);
      mitRueckfrage(() => {
        oeffnenNr++;
        laedtMail = false;
        offen = null;
        auswahl = null;
        fehler = "";
        startDraft({ ...neuerEntwurf(), to: r.to });
      });
    });
  });

  // Anderes Rufzeichen: Ansicht von vorn (Posteingang, nichts geöffnet).
  let gezeigt = $mailCall;
  /** In der Auswahl „Postfach“ gewünschtes Konto des neuen Rufzeichens (statt der Vorgabe). */
  let gewuenschtesKonto: MailAccount | null = null;
  $effect(() => {
    const c = $mailCall;
    untrack(() => {
      if (c === gezeigt) return;
      gezeigt = c;
      ladeNr++;
      oeffnenNr++;
      wiederOeffnen = null;
      ort = { account: gewuenschtesKonto ?? (prBox ? "prbox" : "winlink"), folder: "inbox", board: "" };
      gewuenschtesKonto = null;
      filter = "";
      geladen = false;
      liste = [];
      luecken = [];
      auswahl = null;
      offen = null;
      laedtMail = false;
      closeDraft();
      fehler = "";
    });
  });

  /** Auswahl „Postfach“: mit Rückfrage, wenn ein geänderter Entwurf offen ist. */
  function postfachWaehlen(e: MailboxEntry): void {
    if (e.call === rufGross) {
      if (e.account && e.account !== ort.account) wechseln({ account: e.account, folder: "inbox", board: "" });
      return;
    }
    mitRueckfrage(() => {
      gewuenschtesKonto = e.account;
      mailCall.set(e.call);
      // Rufzeichen nicht übernommen (nicht mehr unter den eigenen): Wunsch verwerfen.
      if (get(mailCall) !== e.call) gewuenschtesKonto = null;
    });
  }

  function wechseln(o: Ort): void {
    mitRueckfrage(() => {
      oeffnenNr++;
      ort = o;
      filter = "";
      geladen = false;
      liste = [];
      auswahl = null;
      offen = null;
      closeDraft();
      fehler = "";
    });
  }

  function oeffnen(m: MailMessage): void {
    mitRueckfrage(() => void oeffnenJetzt(m));
  }

  let oeffnenNr = 0;
  async function oeffnenJetzt(m: MailMessage): Promise<void> {
    const nr = ++oeffnenNr;
    auswahl = m.id;
    fehler = "";
    closeDraft();
    offen = null;
    laedtMail = true;
    try {
      // Entwurf: im Schreibfenster fortsetzen.
      if (m.folder === "drafts") {
        const g = await mailDraftGet(m.id);
        if (nr !== oeffnenNr) return;
        startDraft(draftFromSaved(g));
        return;
      }
      // Rubrik ohne nutzbares TCP: nur aus der Datenbank (über Funk geholter Text), nichts über NNTP;
      // ohne Text bietet der Leser Funk an. Die Listenzeile selbst hat nie Text.
      const voll = ort.folder === "board" && !tcp ? await mailGet(m.id, false) : await mailGet(m.id);
      if (nr !== oeffnenNr) return;
      // Winlink-Postausgang: nicht bearbeitbar (nur lesen und löschen).
      if (voll.folder === "outbox" && !voll.has_raw && voll.account !== "winlink") {
        // Postausgang: im Formular bearbeiten (7plus-Teile nur ansehen/löschen).
        const to = displayAddress(voll.to_addr);
        startDraft({
          id: voll.id,
          call: voll.own_call,
          to,
          subject: voll.subject,
          body: voll.body ?? "",
          error: voll.error,
          held: voll.held,
          ...(voll.attachments?.length
            ? { kept: voll.attachments.map((a) => a.name), keptBytes: voll.attachments.reduce((n, a) => n + a.size, 0), radioRelease: voll.fetch_pending === true }
            : {}),
          ...(splitBulletin(to) ?? {}),
        });
        return;
      }
      offen = voll;
      if (voll.unread || m.unread) {
        await mailMarkRead(voll.id, true);
        if (nr !== oeffnenNr) return;
        liste = liste.map((x) => (x.id === voll.id ? { ...x, unread: false } : x));
        offen = { ...voll, unread: false };
      }
    } catch (e) {
      if (nr === oeffnenNr) fehler = errText(e);
    } finally {
      if (nr === oeffnenNr) laedtMail = false;
    }
  }

  async function loeschen(id: number): Promise<void> {
    fehler = "";
    try {
      await mailDelete(id);
      offen = null;
      closeDraft();
      auswahl = null;
      await laden();
    } catch (e) {
      // z. B. „Abgleich läuft – bitte gleich erneut versuchen“
      fehler = errText(e);
    }
  }

  function schreiben(): void {
    mitRueckfrage(() => {
      oeffnenNr++;
      laedtMail = false;
      fehler = "";
      startDraft(neuerEntwurf());
    });
  }

  /** Leerer Entwurf; „Senden über“ = gewähltes Konto. */
  function neuerEntwurf(): Draft {
    return ort.account === "winlink" ? { ...emptyDraft(), account: "winlink" } : emptyDraft();
  }

  function antworten(): void {
    oeffnenNr++;
    if (offen) startDraft(replyDraft(offen));
  }

  function weiterleiten(): void {
    const m = offen;
    if (!m) return;
    oeffnenNr++;
    const head = fill($t("mail_fwd_head"), {
      // Winlink-Adressen wie im Leser unverändert (Internet-Adressen nicht groß schreiben).
      from: m.account === "winlink" ? m.from_addr.trim() : displayAddress(m.from_addr),
      to: m.account === "winlink" ? m.to_addr.trim() : displayAddress(m.to_addr),
      date: m.date_ms === null ? "–" : fmtDateTime(m.date_ms, dateStyle($settings?.ui.date_format, $lang)),
      subject: m.subject,
    });
    // Weiterleiten: neue Nachricht über das gewählte Konto.
    const d = forwardDraft(m, head);
    startDraft(ort.account === "winlink" ? { ...d, account: "winlink" } : d);
  }

  /** Vorschlag für den Verteiler: zuletzt an diese Rubrik benutzter, sonst OE. */
  async function verteiler(board: string): Promise<string> {
    return (await mailLastDist($mailCall, board).catch(() => "")) || DEFAULT_DIST;
  }

  async function inRubrikAntworten(): Promise<void> {
    const m = offen;
    if (!m) return;
    const nr = ++oeffnenNr;
    const d = await verteiler(boardShort(m.board));
    if (nr === oeffnenNr && offen?.id === m.id) startDraft(boardReplyDraft(m, d));
  }

  function neuerBeitrag(): void {
    const board = boardShort(ort.board);
    mitRueckfrage(() => {
      const nr = ++oeffnenNr;
      laedtMail = false;
      offen = null;
      auswahl = null;
      fehler = "";
      void verteiler(board).then((d) => {
        if (nr === oeffnenNr) startDraft(boardDraft(board, d));
      });
    });
  }

  /** Gelesen-Zustand der offenen Mail setzen (nur lokal). */
  async function gelesenSetzen(read: boolean): Promise<void> {
    const m = offen;
    if (!m) return;
    fehler = "";
    try {
      await mailMarkRead(m.id, read);
      liste = liste.map((x) => (x.id === m.id ? { ...x, unread: !read } : x));
      if (offen?.id === m.id) offen = { ...offen, unread: !read };
    } catch (e) {
      fehler = errText(e);
    }
  }

  async function alleGelesen(): Promise<void> {
    fehler = "";
    try {
      const n = wl ? await mailMarkAllRead($mailCall, ort.folder, ort.board, "winlink") : await mailMarkAllRead($mailCall, ort.folder, ort.board);
      showNotice("mail_marked_all_read", { n: String(n) });
      if (offen) offen = { ...offen, unread: false };
      await laden();
    } catch (e) {
      fehler = errText(e);
    }
  }

  function eingereiht(account?: MailAccount): void {
    if (account === "winlink") {
      closeDraft();
      fehler = "";
      showNotice("mail_wl_queued");
      void laden();
      return;
    }
    const warAusgang = (sitzung?.current.id ?? null) !== null;
    const dieses = sitzung?.current.call || $mailCall;
    const m = mailOf($settings, dieses);
    const keinWeg = !!m && m.tcp_enabled === false && m.radio?.enabled === false;
    closeDraft();
    fehler = "";
    if (warAusgang) auswahl = null;
    if (keinWeg) showNotice("ml_queued_no_route", { call: dieses });
    else showNotice("mail_queued");
    void laden();
  }

  /** Senden über Funk freigegeben bzw. aufgehoben: Liste und Mail neu laden, Auswahl bleibt. */
  async function funkGeaendert(id: number): Promise<void> {
    fehler = "";
    await laden();
    const m = liste.find((x) => x.id === id);
    if (m) await oeffnenJetzt(m);
  }

  function verworfen(): void {
    const id = sitzung?.current.id ?? null;
    const entwurf = sitzung?.current.draftId ?? null;
    if (id !== null) void loeschen(id);
    else if (entwurf !== null) void entwurfLoeschen(entwurf);
    else closeDraft();
  }

  /** Gespeicherten Entwurf löschen und das Schreibfenster schließen. */
  async function entwurfLoeschen(id: number): Promise<void> {
    fehler = "";
    try {
      await mailDraftDelete(id);
      closeDraft();
      if (auswahl === id) auswahl = null;
      await laden();
    } catch (e) {
      fehler = errText(e);
    }
  }

  function siebenPlusEingereiht(r: SevenPlusQueued): void {
    showNotice("mail_7p_queued", { name: r.name, parts: String(r.parts) });
    void laden();
  }

  function abgleichen(): void {
    fehler = "";
    (wl ? winlinkSyncNow($mailCall) : mailSyncNow($mailCall)).catch((e) => (fehler = errText(e)));
  }

  /** Winlink-Konto gewählt und Abgleich über Funk läuft: „Abbrechen“ (trennt die Verbindung). */
  let wlFunkLauf = $derived(wl && wlStatus?.running === true && (wlStatus.routes?.packet.state === "running" || wlStatus.routes?.modem?.state === "running"));
  function wlAbbrechen(): void {
    winlinkAbort($mailCall).catch((e) => (fehler = errText(e)));
  }

  async function aeltereLaden(): Promise<void> {
    if (aeltereLaeuft) return;
    aeltereLaeuft = true;
    fehler = "";
    try {
      const n = await mailLoadOlder($mailCall, ort.board);
      showNotice("mail_loaded_older", { n: String(n) });
      await laden();
    } catch (e) {
      fehler = errText(e);
    } finally {
      aeltereLaeuft = false;
    }
  }

  /** Lücke anklicken: nächsten Block vormerken; mit TCP gleich über TCP abgleichen. */
  async function lueckeLaden(g: MailGap): Promise<void> {
    fehler = "";
    try {
      await mailRequestGap($mailCall, g.board, g.lo, false, false);
      if (tcp) await mailSyncNow($mailCall, "tcp");
      else showNotice("mail_gap_queued");
      await laden();
    } catch (e) {
      fehler = errText(e);
    }
  }

  function rubrikKontext(e: MouseEvent, board: string): void {
    e.preventDefault();
    rubrikMenue = { board, anker: e.currentTarget as HTMLElement };
  }

  /** „Verzeichnis vollständig holen“: über TCP gleich (ältere Beiträge), sonst erst Hinweis mit Schätzung. */
  async function vollHolen(board: string): Promise<void> {
    rubrikMenue = null;
    fehler = "";
    try {
      if (tcp) {
        // Block für Block, bis die Box nichts Älteres mehr liefert (Schutz: höchstens 200 Blöcke).
        let summe = 0;
        try {
          for (let i = 0; i < 200; i++) {
            const n = await mailLoadOlder($mailCall, board);
            if (n <= 0) break;
            summe += n;
          }
        } finally {
          if (summe > 0) showNotice("mail_loaded_older", { n: String(summe) });
          await laden();
        }
      } else vollDialog = { board, est: await mailBoardFull($mailCall, board) };
    } catch (e) {
      fehler = errText(e);
    }
  }

  async function vollStarten(): Promise<void> {
    const d = vollDialog;
    if (!d) return;
    vollDialog = null;
    try {
      await mailBoardFullStart($mailCall, d.board);
      showNotice("mail_full_started");
      await laden();
    } catch (e) {
      fehler = errText(e);
    }
  }

  // Funk-Abruf eines geöffneten Beitrags vorgemerkt: Liste neu laden und auf den Text warten.
  let wartetId = $state<number | null>(null);
  let sahVorgemerkt = false;
  function abrufVorgemerkt(): void {
    wartetId = offen?.id ?? null;
    sahVorgemerkt = false;
    void laden();
  }
  $effect(() => {
    const l = liste;
    const id = wartetId;
    if (id === null) return;
    untrack(() => {
      if (!offen || offen.id !== id || offen.body !== null) return;
      const m = l.find((x) => x.id === id);
      if (m?.fetch_pending) sahVorgemerkt = true;
      else if (sahVorgemerkt) textNachladen(id);
    });
  });
  /** Text eines vorgemerkten Beitrags nachladen; ohne Text bleibt die Mail wie sie ist. */
  function textNachladen(id: number): void {
    wartetId = null;
    mailGet(id)
      .then((v) => {
        if (v.body !== null && offen?.id === id) offen = { ...v, unread: false };
      })
      .catch((e) => (fehler = errText(e)));
  }
  /** Wie `textNachladen`; ohne Text Vormerkung und Betreff aus der Liste übernehmen. */
  function inhaltNachladen(id: number, neu: MailMessage): void {
    mailGet(id)
      .then((v) => {
        if (offen?.id !== id) return;
        offen = v.body !== null ? { ...v, unread: false } : { ...offen, fetch_pending: neu.fetch_pending, subject: neu.subject };
      })
      .catch((e) => (fehler = errText(e)));
  }
  // Ende eines Abgleichs: offene Mail ohne Text nachladen (Jetzt holen, Binärmail, auch wenn die Ansicht
  // zwischendurch gewechselt wurde). Posteingang liest nur die Datenbank; ein Rubrik-Beitrag nur, wenn er
  // angefordert war oder der Lauf ihn geholt hat (sonst versuchte das Nachladen NNTP).
  let warLaufend = false;
  let geholte = new Set<number>();
  $effect(() => {
    const s = $mailState;
    const laeuft = !!s && (s.running || s.radio?.state === "running");
    const geholt = s?.progress?.phase === "radio_fetch" ? (s.progress.mail_id ?? null) : null;
    untrack(() => {
      if (laeuft) {
        if (!warLaufend) geholte = new Set();
        warLaufend = true;
        if (geholt !== null) geholte.add(geholt);
        return;
      }
      if (!warLaufend) return;
      warLaufend = false;
      const d = get(draftSession);
      if (d && d.current.id !== null && d.current.radioRelease && !draftDirty(d)) {
        const id = d.current.id;
        void laden().then(() => {
          const m = liste.find((x) => x.id === id);
          if (m && get(draftSession)?.current.id === id) void oeffnenJetzt(m);
        });
      }
      const o = offen;
      if (o && o.body === null && (o.folder === "inbox" || o.id === wartetId || geholte.has(o.id))) textNachladen(o.id);
      geholte = new Set();
    });
  });

  function einrichten(): void {
    mailSettingsCall.set($mailCall);
    settingsPanel.set("mail");
    view.set("settings");
  }

  /** Zeitpunkt des letzten Abgleichs: heute nur die Uhrzeit. */
  function wann(ms: number): string {
    const d = new Date(ms);
    const h = new Date();
    const heute = d.toDateString() === h.toDateString();
    return heute ? fmtTime(ms, stil) : fmtDateTime(ms, stil);
  }

  // Nächster Abgleich als Uhrzeit (kein Takt, CPU-schonend); „in n Min.“ nur im
  // Tooltip, berechnet beim Darüberfahren.
  let jetzt = $state(Date.now());
  /** Stand des gewählten Kontos für die Abgleichzeile. */
  let abgleich = $derived(
    wl
      ? { running: wlStatus?.running ?? false, last_ok_ms: wlStatus?.last_ok_ms ?? null, next_ms: wlStatus?.next_ms ?? null, note: wlStatus?.note ?? null }
      : status
        ? { running: status.running, last_ok_ms: status.last_ok_ms, next_ms: status.next_ms ?? null, note: status.note }
        : null,
  );
  let naechster = $derived.by(() => {
    const n = abgleich?.next_ms;
    if (!n || abgleich?.running || abgleich?.note) return "";
    return fill($t("mail_next_at"), { time: wann(n) });
  });
  let naechsterIn = $derived.by(() => {
    const n = abgleich?.next_ms;
    if (!n) return "";
    const min = Math.ceil((n - jetzt) / 60_000);
    return min > 0 ? fill($t("mail_next_rel"), { n: String(min) }) : $t("mail_next_soon");
  });
  let fortschritt = $derived.by(() => {
    const p = !wl && status?.running ? status.progress : null;
    if (!p) return "";
    return fill($t(`mail_phase_${p.phase}`), { done: String(p.done), total: String(p.total) });
  });
  // Ungelesene im ganzen Ordner bzw. in der Rubrik (unabhängig vom Filter).
  let ungelesenDa = $derived(
    ort.folder === "inbox"
      ? ((wl ? wlStatus : status)?.counts.inbox_unread ?? 0) > 0 || liste.some((m) => m.unread)
      : ort.folder === "board"
        ? (rubriken.find(([n]) => n === ort.board)?.[1] ?? 0) > 0 || liste.some((m) => m.unread)
        : false,
  );

  // Beim Öffnen und bei geänderten Mail-Einstellungen (Intervall, Host; auch
  // in Optionen geändert): Stand samt Countdown neu holen.
  let mailKonfig = $derived(JSON.stringify(mailSettings($settings, $mailCall)));
  $effect(() => {
    mailKonfig;
    $mailCall;
    untrack(() => refreshMailStatus());
  });

  let syncFehler = $derived.by(() => {
    if (wl) {
      if (!wlStatus || wlStatus.running) return "";
      return engineText(wlStatus.note ?? wlStatus.last_report?.error ?? "", $t);
    }
    if (!status || status.running) return "";
    if (status.note) return engineText(status.note, $t);
    return (status.last_report?.errors ?? []).map((e) => engineText(e, $t)).join(" · ");
  });
  let syncHinweise = $derived(wl || !status || status.running || status.note ? [] : syncReportNotes(status.last_report, $t));

  let titel = $derived(
    ort.folder === "board" ? ort.board : wl ? `${$t("mail_account_winlink")} · ${$t(`mail_${ort.folder}`)}` : $t(`mail_${ort.folder}`),
  );
  const ORDNER: { id: Exclude<MailFolder, "board">; icon: string }[] = [
    { id: "inbox", icon: "inbox" },
    { id: "outbox", icon: "send" },
    { id: "sent", icon: "check" },
    { id: "drafts", icon: "doc" },
  ];
</script>

{#if !eingerichtet}
  <section class="view" data-view="mail" data-mail-not-setup>
    <div class="empty">
      <div>
        <MailboxSelect current={{ call: $mailCall, account: null }} onselect={postfachWaehlen} />
        <p><b>{$mailCall ? fill($t("mail_not_setup_title"), { call: $mailCall }) : $t("mail_disabled_title")}</b></p>
        <p>{$t("mail_disabled_text")}</p>
        <button type="button" class="btn primary" data-action="setup" onclick={einrichten}><Icon name="gear" small />{$t("ml_setup")}</button>
      </div>
    </div>
  </section>
{:else}
  <section class="view v-mail" data-view="mail" style:--mail-f={`${breite.ordner}px`} style:--mail-l={`${breite.liste}px`}>
    {#each SPALTEN as s (s)}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
      <div
        class="col-grip"
        data-col={s}
        role="separator"
        aria-orientation="vertical"
        aria-label={$t("mail_col_resize")}
        aria-valuenow={breite[s]}
        aria-valuemin={SPALTE[s].min}
        aria-valuemax={SPALTE[s].max}
        title={$t("mail_col_resize")}
        tabindex="0"
        style:left={`${(s === "ordner" ? breite.ordner : breite.ordner + breite.liste) - 4}px`}
        onpointerdown={(e) => spaltBeginn(s, e)}
        onpointermove={spaltBewegung}
        onpointerup={spaltFertig}
        onpointercancel={spaltFertig}
        ondblclick={() => spaltSpeichern(s, SPALTE[s].std)}
        onkeydown={(e) => spaltTaste(s, e)}
      ></div>
    {/each}
    <nav class="folders" aria-label={$t("mail_folders")}>
      <MailboxSelect current={{ call: $mailCall, account: ort.account }} onselect={postfachWaehlen} />
      <!-- Nur das gewählte Postfach: PR-Box mit Rubriken bzw. Winlink. -->
      {#if !wl}
        <RouteButtons />
        {#each ORDNER as f (f.id)}
          {@const n = f.id === "inbox" ? (status?.counts.inbox_unread ?? 0) : f.id === "outbox" ? (status?.counts.outbox ?? 0) : f.id === "drafts" ? (status?.counts.drafts ?? 0) : 0}
          <button type="button" class="fbtn" data-folder={f.id} aria-current={ort.folder === f.id} onclick={() => wechseln({ account: "prbox", folder: f.id, board: "" })}>
            <Icon name={f.icon} small /><span>{$t(`mail_${f.id}`)}</span>
            {#if f.id === "inbox" && n}<span class="badge">{n}</span>{:else if n}<span class="n">{n}</span>{/if}
          </button>
        {/each}
        <div class="eyebrow">{$t("mail_boards")}</div>
        {#each rubriken as [name, ungelesen] (name)}
          <button
            type="button"
            class="fbtn"
            data-board={name}
            aria-current={ort.folder === "board" && ort.board === name}
            onclick={() => wechseln({ account: "prbox", folder: "board", board: name })}
            oncontextmenu={(e) => rubrikKontext(e, name)}
          >
            <span class="hash">#</span><span>{name}</span>
            {#if ungelesen}<span class="n">{ungelesen}</span>{/if}
          </button>
        {/each}
        <button type="button" class="fbtn add" data-action="groups" onclick={() => (gruppenOffen = true)}><Icon name="plus" small /><span>{$t("mail_manage_boards")}</span></button>
      {:else}
        <RouteButtons account="winlink" />
        {#each ORDNER as f (f.id)}
          {@const n = f.id === "inbox" ? (wlStatus?.counts.inbox_unread ?? 0) : f.id === "outbox" ? (wlStatus?.counts.outbox ?? 0) : f.id === "drafts" ? (wlStatus?.counts.drafts ?? 0) : 0}
          <button type="button" class="fbtn" data-wl-folder={f.id} aria-current={ort.folder === f.id} onclick={() => wechseln({ account: "winlink", folder: f.id, board: "" })}>
            <Icon name={f.icon} small /><span>{$t(`mail_${f.id}`)}</span>
            {#if f.id === "inbox" && n}<span class="badge">{n}</span>{:else if n}<span class="n">{n}</span>{/if}
          </button>
        {/each}
      {/if}
    </nav>

    <div class="mlist">
      <div class="mlist-head">
        <h2>{titel}</h2>
        {#if ort.folder === "inbox" || ort.folder === "board"}
          <button type="button" class="btn sm ghost" data-action="all-read" title={$t("mail_mark_all_read_title")} disabled={!ungelesenDa} onclick={alleGelesen}
            ><Icon name="check" small />{$t("mail_mark_all_read")}</button
          >
        {/if}
        {#if ort.folder === "board"}
          <button type="button" class="btn sm" data-action="older" disabled={aeltereLaeuft} onclick={aeltereLaden}><Icon name="down" small />{$t("mail_load_older")}</button>
          <button type="button" class="btn sm primary" data-action="new-post" onclick={neuerBeitrag}><Icon name="plus" small />{$t("mail_new_post")}</button>
        {:else}
          <button type="button" class="btn sm primary" data-action="compose" onclick={schreiben}><Icon name="plus" small />{$t("mail_compose")}</button>
        {/if}
        {#if !wl}<button type="button" class="btn sm" data-action="send-7plus" onclick={() => (siebenPlusOffen = true)}><Icon name="clip" small />{$t("mail_7p_send")}</button>{/if}
      </div>
      <div class="mfilter">
        <input type="search" id="mail-filter" autocomplete="off" spellcheck="false" placeholder={$t("mail_filter_ph")} aria-label={$t("mail_filter")} bind:value={filter} />
      </div>
      <div class="syncbar" class:busy={abgleich?.running}>
        <Icon name="sync" small />
        <span class="txt" aria-live="polite">
          <span>{abgleich?.running ? $t("mail_syncing") : abgleich?.last_ok_ms ? fill($t("mail_synced_at"), { time: wann(abgleich.last_ok_ms) }) : $t("mail_never_synced")}</span>
          <!-- svelte-ignore a11y_no_static_element_interactions (nur Tooltip aktualisieren) -->
          {#if fortschritt}<span class="prog" data-testid="sync-progress">{fortschritt}</span>{:else if naechster}<span class="next" data-testid="sync-next" title={naechsterIn} onpointerenter={() => (jetzt = Date.now())}>{naechster}</span>{/if}
          {#if syncFehler}<span class="err" data-testid="sync-error">{syncFehler}</span>{/if}
          {#each syncHinweise as h, i (i)}<span class="note" data-testid="sync-note">{h}</span>{/each}
        </span>
        {#if wlFunkLauf}<button type="button" class="btn ghost sm" data-action="wl-abort" onclick={wlAbbrechen}>{$t("mail_radio_abort")}</button>{/if}
        <button type="button" class="btn ghost sm" data-action="sync" disabled={abgleich?.running} onclick={abgleichen}>{$t("mail_sync_now")}</button>
      </div>
      <MailList items={liste} folder={ort.folder} selected={auswahl} loaded={geladen} onopen={oeffnen} gaps={luecken} ongap={(g) => void lueckeLaden(g)} />
    </div>

    <div class="reader-wrap">
      {#if rueckfrage}
        <div class="confirm" role="alertdialog" aria-label={$t("mail_discard")} style="margin:12px 26px 0">
          <Icon name="info" small /><span>{$t("mail_confirm_unsaved")}</span>
          <button type="button" class="btn sm ghost" data-action="unsaved-no" onclick={() => (rueckfrage = null)}>{$t("cancel")}</button>
          {#if speichernMoeglich}<button type="button" class="btn sm" data-action="unsaved-save" onclick={() => void rueckfrageSpeichern()}>{$t("mail_draft_save")}</button>{/if}
          <button type="button" class="btn sm danger" data-action="unsaved-yes" onclick={rueckfrageJa}>{$t("mail_discard_ok")}</button>
        </div>
      {:else if fehler}<p class="form-error" role="alert" style="margin:12px 26px 0">{fehler}</p>{:else}<div></div>{/if}
      {#if sitzung}
        {#key sitzung.seq}
          <MailCompose draft={sitzung.current} seq={sitzung.seq} homeBbs={heimatBox} onqueued={eingereiht}
            ondiscard={verworfen}
            onradio={(id) => void funkGeaendert(id)}
            onclose={() => {
              closeDraft();
              void laden();
            }}
            onsaved={() => void laden()}
          />
        {/key}
      {:else if offen}
        {#key offen.id}
          <MailReader
            message={offen}
            onreply={antworten}
            onreplyboard={() => void inRubrikAntworten()}
            onforward={weiterleiten}
            ontoggleread={(read) => void gelesenSetzen(read)}
            ondelete={() => offen && void loeschen(offen.id)}
            onrequested={abrufVorgemerkt}
          />
        {/key}
      {:else}
        <div class="empty">{laedtMail ? $t("mail_loading") : $t("mail_none_selected")}</div>
      {/if}
    </div>
  </section>
  {#if rubrikMenue}
    {@const rm = rubrikMenue}
    <DropMenu anchor={rm.anker} label={rm.board} onclose={() => (rubrikMenue = null)}>
      <button type="button" role="menuitem" data-action="board-full" onclick={() => void vollHolen(rm.board)}><Icon name="down" small />{$t("mail_board_full")}</button>
    </DropMenu>
  {/if}
  {#if vollDialog}
    {@const vd = vollDialog}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="modal" role="dialog" aria-modal="true" aria-labelledby="mf-titel" tabindex="-1" data-testid="full-dialog" onkeydown={(e) => e.key === "Escape" && (e.stopPropagation(), (vollDialog = null))} onmousedown={(e) => e.target === e.currentTarget && (vollDialog = null)}>
      <div class="dialog">
        <header><h2 id="mf-titel">{$t("mail_full_title")}</h2></header>
        <p>{fill($t("mail_full_text"), { n: String(vd.est.titles), min: String(airtimeMinutes(vd.est.seconds)) })}</p>
        <div class="actions">
          <button type="button" class="btn ghost" data-action="full-cancel" onclick={() => (vollDialog = null)}>{$t("cancel")}</button>
          <button type="button" class="btn primary" data-action="full-go" onclick={() => void vollStarten()}>{$t("mail_full_go")}</button>
        </div>
      </div>
    </div>
  {/if}
  {#if gruppenOffen}<GroupsDialog onclose={() => (gruppenOffen = false)} />{/if}
  {#if siebenPlusOffen}<SevenPlusDialog onclose={() => (siebenPlusOffen = false)} onqueued={siebenPlusEingereiht} />{/if}
{/if}
