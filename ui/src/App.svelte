<script lang="ts">
  import { errText } from "./lib/engineText";
  import { onMount } from "svelte";
  import { get } from "svelte/store";
  import Titlebar from "./components/Titlebar.svelte";
  import Rail from "./components/Rail.svelte";
  import UpdateBar from "./components/UpdateBar.svelte";
  import Statusbar from "./components/Statusbar.svelte";
  import Terminal from "./components/Terminal.svelte";
  import MonitorView from "./components/MonitorView.svelte";
  import StationsView from "./components/stations/StationsView.svelte";
  import LogView from "./components/log/LogView.svelte";
  import MailView from "./components/mail/MailView.svelte";
  import AprsView from "./components/aprs/AprsView.svelte";
  import { aprsMessages, aprsIgnored, aprsMuted, aprsPeer, isIgnored, isNewIncoming, loadAprs } from "./lib/aprs";
  import SettingsView from "./components/settings/SettingsView.svelte";
  import Icon from "./components/Icon.svelte";
  import "./assets/fonts.css";
  import "./lib/theme.css";
  import { t, setLang, fill, isLang } from "./lib/i18n";
  import {
    getSettings,
    mailStatus,
    onEngineEvent,
    onMailEvent,
    onSettingsChanged,
    onWinlinkEvent,
    startupNotes,
    type AprsEmergency,
    type EngineEvent,
    type MailStatus,
    type UnlistenFn,
    type WinlinkStatus,
  } from "./lib/api";
  import { mailStates, newPersonalToNotify, newWinlinkToNotify, refreshMailOverview, refreshMailOverviewFor, setMailState, setWinlinkState } from "./lib/mail";
  import { ownCallList } from "./lib/ownCalls";
  import { applyEmergency, dropEmergencies, emergencySound, endEmergency } from "./lib/aprsEmergency";
  import { AKTIONEN, anlass, ersteZeile, Melder, NOTFALL_TON_MS, notfallTon, ton, tonVorbereiten } from "./lib/notify";
  import { applyAppearance } from "./lib/appearance";
  import { preventReload } from "./lib/noReload";
  import { loadVersion } from "./lib/version";
  import { startTabPersistence } from "./lib/tabsPersist";
  import { startUpdates, updatesOn, updateStatus } from "./lib/update";
  import { startMailTabs } from "./lib/mailTabs";
  import { applyEvent, lastError, loadSettings, mailSessions, muted, notice, sessions, settings, settingsPanel, showNotice, target, view, windowActive } from "./lib/stores";

  // Darstellung (Farbschema, Akzent, Farben, Schrift, Dichte) und Sprache folgen den Einstellungen.
  $effect(() => {
    const root = document.documentElement;
    if ($settings) applyAppearance(root, $settings.ui);
    const l = $settings?.ui.lang;
    if (isLang(l)) {
      setLang(l);
      root.lang = l;
    }
  });

  // Hinweise auf neue Daten, solange das Fenster nicht aktiv ist (Optionen: Hinweise).
  const melder = new Melder(AKTIONEN, (e) => console.warn(e));
  /** Bekannte Start-Hinweise, wichtigster zuerst. */
  const STARTUP_NOTES = ["notice_restore_interrupted", "notice_crash_report"];

  function ereignis(e: EngineEvent): void {
    const neu = e.type === "SessionOpened" && !get(sessions).some((x) => x.id === e.id);
    const aprsNeu = e.type === "AprsMessage" && isNewIncoming(get(aprsMessages), e.msg);
    applyEvent(e);
    const tr = get(t);
    const notify = get(settings)?.notify;
    if (e.type === "SessionData") {
      // Mail-Automatik: Empfang der Box ist kein Hinweis wert.
      if (get(mailSessions).has(e.id)) return;
      const s = get(sessions).find((x) => x.id === e.id);
      const call = s ? target(s) : "";
      melder.melden(anlass.daten(e.id), fill(tr("notify_title"), { call }), ersteZeile(e.text), notify, get(muted)[e.id] === true);
    } else if (e.type === "AprsMessage" && aprsNeu) {
      melder.melden(anlass.aprs(e.msg.peer), fill(tr("notify_aprs_title"), { call: e.msg.peer }), e.msg.text, notify, get(aprsMuted));
    } else if (e.type === "AprsEmergency") {
      notfall(e.alert);
    } else if (e.type === "AprsEmergencyEnded") {
      endEmergency(e.key);
    } else if (e.type === "RemoteRing") {
      // //RING will den Funker erreichen: Ton und Fensterhinweis, auch bei aktivem Fenster.
      ton();
      AKTIONEN.flash().catch(() => {});
    } else if (e.type === "SessionOpened" && e.incoming && neu) {
      const port = get(settings)?.ports.find((p) => p.id === e.port)?.name ?? `#${e.port}`;
      melder.melden(
        anlass.eingehend(e.id),
        fill(tr("notify_incoming_title"), { call: e.remote }),
        fill(tr("notify_incoming_body"), { local: e.local, port }),
        notify,
      );
    }
  }

  /**
   * Ansicht mit Formularen, von der die Notfallwarnung weggeschaltet hat: bleibt im Hintergrund
   * stehen, damit begonnene Eingaben nicht verloren gehen. Entwürfe in TERMINAL und MAIL liegen
   * ohnehin außerhalb der Ansicht.
   */
  let behalten = $state<"stations" | "settings" | null>(null);
  $effect(() => {
    if ($view !== "aprs") behalten = null;
  });

  function notfall(a: AprsEmergency): void {
    if (get(settings)?.aprs?.emergency_alert === false || !applyEmergency(a)) return;
    const v = get(view);
    if (v !== "aprs") {
      behalten = v === "stations" || v === "settings" ? v : null;
      view.set("aprs");
    }
    const tr = get(t);
    AKTIONEN.flash().catch(() => {});
    melder.melden(
      anlass.notfall(a.key),
      fill(tr(a.kind === "Test" ? "notify_emg_test_title" : "notify_emg_title"), { call: a.name }),
      a.text,
      get(settings)?.notify,
    );
  }

  // Neu ignorierter Absender: offene Notfallmeldung und offenes Gespräch schließen.
  $effect(() => {
    const ignored = $aprsIgnored;
    if (!ignored.length) return;
    dropEmergencies((from) => isIgnored(ignored, from));
    aprsPeer.update((p) => (p !== null && isIgnored(ignored, p) ? null : p));
  });

  // Notfallton, bis quittiert oder „Ton aus“ gewählt ist (auch bei aktivem Fenster).
  $effect(() => {
    if (!$emergencySound) return;
    notfallTon();
    const h = setInterval(notfallTon, NOTFALL_TON_MS);
    return () => clearInterval(h);
  });

  // Mail: Ende des zuletzt gesehenen Abgleichs je Rufzeichen; nur danach abgeschlossene melden.
  const mailGesehenJe = new Map<string, number>();
  let mailGesehen: number | null = null;
  function mailEreignis(s: MailStatus): void {
    const key = (s.call ?? "").toUpperCase();
    const gesehen = key ? (mailGesehenJe.get(key) ?? mailGesehen) : mailGesehen;
    const n = newPersonalToNotify(gesehen, s);
    if (s.last_report) {
      const f = Math.max(gesehen ?? 0, s.last_report.finished_ms);
      if (key) mailGesehenJe.set(key, f);
      else mailGesehen = f;
    }
    setMailState(s);
    refreshMailOverviewFor(s);
    neueMailMelden(anlass.mail(), n);
  }

  function neueMailMelden(schluessel: string, n: number): void {
    if (n <= 0) return;
    const tr = get(t);
    melder.melden(schluessel, tr("notify_mail_title"), fill(tr("notify_mail_body"), { n: String(n) }), get(settings)?.notify);
  }

  // Winlink-Konto: eigener Stand je Rufzeichen, sonst wie bei der PR-Box.
  const winlinkGesehen = new Map<string, number>();
  function winlinkEreignis(s: WinlinkStatus): void {
    const key = s.call.toUpperCase();
    const gesehen = winlinkGesehen.get(key) ?? null;
    const n = newWinlinkToNotify(gesehen, s);
    if (s.last_report) winlinkGesehen.set(key, Math.max(gesehen ?? 0, s.last_report.finished_ms));
    setWinlinkState(s);
    if (!s.running) refreshMailOverview();
    neueMailMelden(anlass.winlink(), n);
  }

  // Vor der ersten Abfrage auf GitHub einmal fragen; ohne Antwort fragt hamterm nicht nach.
  let updateFrage = $derived($settings !== null && $updateStatus?.acknowledged === false && updatesOn($settings));

  onMount(() => {
    let un: UnlistenFn | undefined;
    let mailUn: UnlistenFn | undefined;
    let winlinkUn: UnlistenFn | undefined;
    let settingsUn: UnlistenFn | undefined;
    let weg = false;
    const fokus = () => {
      windowActive.set(true);
      melder.fokus();
    };
    const blur = () => {
      windowActive.set(false);
      melder.blur();
    };
    if (!document.hasFocus()) blur();
    window.addEventListener("focus", fokus);
    window.addEventListener("blur", blur);
    tonVorbereiten();
    const neuladenFrei = preventReload();
    // Einzige Ereignis-Subscription der Seite (frühe Ereignisse nur für den ersten Listener).
    onEngineEvent(ereignis)
      .then((f) => (weg ? f() : (un = f)))
      .catch((e) => lastError.set(errText(e)));
    void loadVersion();
    // Mail: Ereignis abonnieren, dann den aktuellen Stand holen (ohne Hinweis für alte Abgleiche).
    onMailEvent(mailEreignis)
      .then((f) => (weg ? f() : (mailUn = f)))
      .catch(() => {});
    // Winlink-Stände (Ordnergruppe „Winlink“ in MAIL); Ungelesen-Summe der Übersicht nach jedem Lauf neu.
    onWinlinkEvent(winlinkEreignis)
      .then((f) => (weg ? f() : (winlinkUn = f)))
      .catch(() => {});
    onSettingsChanged((s) => loadSettings(s))
      .then((f) => (weg ? f() : (settingsUn = f)))
      .catch(() => {});
    // Hinweise seit dem letzten Start (unterbrochenes Einspielen, Absturzbericht):
    // einmal den wichtigsten zeigen.
    startupNotes()
      .then((n) => {
        const k = STARTUP_NOTES.find((key) => n.includes(key));
        if (k) showNotice(k);
      })
      .catch(() => {});
    let tabsStop: (() => void) | undefined;
    const mailTabsStop = startMailTabs();
    const updatesStop = startUpdates();
    getSettings()
      .then((s) => {
        loadSettings(s);
        // Mail-Stand je eigenem Rufzeichen (nach den Einstellungen); Ereignisse sind schon neuer.
        for (const mc of ownCallList(s))
          mailStatus(mc)
            .then((st) => {
              if (st.last_report) mailGesehen = Math.max(mailGesehen ?? 0, st.last_report.finished_ms);
              if (!(mc in get(mailStates))) setMailState({ ...st, call: st.call ?? mc });
            })
            .catch(() => {});
        refreshMailOverview();
        // APRS-Stand (Stationen, Nachrichten für den Zähler im Hauptmenü).
        void loadAprs();
        // Offene Tabs vom letzten Lauf (nach den Einstellungen: Option „wiederherstellen“).
        void startTabPersistence().then((f) => (weg ? f() : (tabsStop = f)));
        // Erster Start ohne Rufzeichen: Optionen "Station" mit Hinweis öffnen.
        if ((s.calls ?? []).length === 0) {
          settingsPanel.set("station");
          view.set("settings");
        }
      })
      .catch((e) => lastError.set(errText(e)));
    return () => {
      window.removeEventListener("focus", fokus);
      window.removeEventListener("blur", blur);
      weg = true;
      neuladenFrei();
      un?.();
      mailUn?.();
      winlinkUn?.();
      settingsUn?.();
      tabsStop?.();
      mailTabsStop();
      updatesStop();
    };
  });
</script>

<div class="app" class:with-bar={updateFrage}>
  <Titlebar />
  {#if updateFrage}<UpdateBar />{/if}
  <Rail />
  <main class="views">
    {#if $view === "terminal"}
      <Terminal />
    {:else if $view === "monitor"}
      <MonitorView />
    {:else if $view === "mail"}
      <MailView />
    {:else if $view === "aprs"}
      <AprsView />
    {:else if $view === "log"}
      <LogView />
    {/if}
    {#if $view === "stations" || behalten === "stations"}
      <div class="view-keep" style:display={$view === "stations" ? "contents" : "none"}><StationsView /></div>
    {/if}
    {#if $view === "settings" || behalten === "settings"}
      <div class="view-keep" style:display={$view === "settings" ? "contents" : "none"}><SettingsView /></div>
    {/if}
  </main>
  <Statusbar />
</div>

{#if $notice}
  <div class="toast" role="status"><Icon name="info" /><span>{fill($t($notice.key), $notice.vars)}</span></div>
{/if}
