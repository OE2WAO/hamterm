<script lang="ts">
  // Optionen → Mail: Zugang zur Heimat-Box über TCP (Spec Abschnitt 7).
  import { errText } from "../../lib/engineText";
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import Icon from "../Icon.svelte";
  import { t, fill } from "../../lib/i18n";
  import {
    stationLogins,
    mailCheckLogin,
    onMailHints,
    resetVault,
    revealStationSecret,
    setStationSecret,
    vaultStatus,
    type LoginMethod,
    type MailCharset,
    type MailRadioSettings,
    type MailSettings,
    type Settings,
  } from "../../lib/api";
  import {
    BOARD_TITLES_MAX,
    BOARD_TITLES_MIN,
    clampBoardTitles,
    clampInterval,
    clampPort,
    deriveHomeBbs,
    effectiveMailUser,
    MAIL_INTERVAL_MAX,
    MAIL_INTERVAL_MIN,
    mailCall as mailViewCall,
    mailAnchor,
    mailSettings,
    mailSettingsCall,
    mailState,
    radioPortChoice,
    radioPortInvalid,
    radioPorts,
    refreshMailStatus,
  } from "../../lib/mail";
  import { isTransientVaultError } from "../../lib/vaultError";
  import { callEntry, defaultCall, ownCallList } from "../../lib/ownCalls";
  import { RadioRouteForm } from "../../lib/radioRoute.svelte";
  import { changeSettings, settings } from "../../lib/stores";

  // Gewähltes Rufzeichen: vorgewählt aus „Mail einrichten“ (einmal verbraucht), sonst das der Mail-Ansicht.
  let wahl = $state<string | null>(null);
  let rufzeichenListe = $derived(ownCallList($settings));
  let eigenesRufzeichen = $derived.by(() => {
    const w = (wahl ?? "").toUpperCase();
    if (w && rufzeichenListe.includes(w)) return w;
    const v = $mailViewCall.toUpperCase();
    return rufzeichenListe.includes(v) ? v : defaultCall($settings).toUpperCase();
  });
  $effect(() => {
    const w = $mailSettingsCall;
    if (!w) return;
    wahl = w;
    mailSettingsCall.set(null);
  });
  let mail = $derived(mailSettings($settings, eigenesRufzeichen));
  let benutzer = $derived(effectiveMailUser($settings, eigenesRufzeichen));
  let abgeleitet = $derived(deriveHomeBbs(mail.host));

  // Fehler des Speicherns (Backend prüft): TCP unter dem Schalter, Funk unter „Pfad“.
  let tcpFehler = $state("");
  let hinweise = $state<string[]>([]);

  /** Ändert die Mail-Einstellungen des gewählten Rufzeichens (die der anderen bleiben unberührt). */
  function mitMail(s: Settings, f: (m: MailSettings) => MailSettings): Settings {
    const ziel = callEntry(s, eigenesRufzeichen);
    if (!ziel) return s;
    return { ...s, calls: s.calls.map((c) => (c === ziel ? { ...c, mail: f(mailSettings(s, eigenesRufzeichen)) } : c)) };
  }

  function aendern(f: (m: MailSettings) => MailSettings): void {
    tcpFehler = "";
    void changeSettings((s) => mitMail(s, f), { onError: (e) => (tcpFehler = e) });
  }

  // ---- Funkweg ----
  let radio = $derived(mail.radio);
  // Nur Ports, die zu einer Unterkonfiguration des Rufzeichens gehören (ein- oder ausgeschaltet).
  let ports = $derived(radioPorts($settings, eigenesRufzeichen));
  /** Gespeicherter Port ist für das Rufzeichen nicht freigegeben: keine Auswahl vortäuschen, Hinweis zeigen. */
  let portUngueltig = $derived(radioPortInvalid(ports, radio.port));
  /** Ohne gültigen gespeicherten Port bleibt die Auswahl leer (nie still ports[0]). */
  let portWahl = $derived(radioPortChoice(ports, radio.port));
  /** Kontakt der Box im Stationsverzeichnis: Rufzeichen groß, `-0` entfällt. */
  let kontakt = $derived(radio.box_call.trim().toUpperCase().replace(/-0$/, ""));
  /** Eingabe, Fehler und Hinweise des Funkwegs (gemeinsam mit Winlink → Packet). */
  const funk = new RadioRouteForm<MailRadioSettings>({
    save: (f, onError) => changeSettings((s) => mitMail(s, (m) => ({ ...m, radio: f(m.radio) })), { onError }),
    onStart: () => (hinweise = []),
  });
  function funkAendern(f: (r: MailRadioSettings) => MailRadioSettings, opt: { revert?: () => void } = {}): void {
    funk.change(f, opt);
  }

  function funkTitel(el: HTMLInputElement): void {
    const v = clampBoardTitles(el.value);
    if (v === null) {
      el.value = String(radio.board_titles);
      return;
    }
    const alt = radio.board_titles;
    el.value = String(v);
    if (v !== alt) funkAendern((r) => ({ ...r, board_titles: v }), { revert: () => (el.value = String(alt)) });
  }

  // Anmeldung am Kontakt der Box für das Mail-Rufzeichen (Verfahren, Benutzer;
  // Passwort im Tresor unter Box-Rufzeichen und Mail-Rufzeichen).
  let loginMethod = $state<LoginMethod>("none");
  let loginUser = $state("");
  let loginPwGespeichert = $state(false);
  let loginPw = $state("");
  let loginPwFehler = $state("");

  async function ladeKontakt(call: string, own: string): Promise<void> {
    loginMethod = "none";
    loginUser = "";
    loginPwGespeichert = false;
    if (!call || !own) return;
    try {
      const l = (await stationLogins(call)).find((x) => x.own_call === own);
      if (call !== kontakt || own !== eigenesRufzeichen) return;
      if (l) {
        loginMethod = l.login_method;
        loginUser = l.login_user;
      }
    } catch {
      // Kontakt unlesbar: Felder bleiben leer
    }
    try {
      const v = await vaultStatus(call, own);
      if (call === kontakt && own === eigenesRufzeichen) loginPwGespeichert = v.login === true;
    } catch {
      // Passwortspeicher unlesbar: Anzeige bleibt „nicht gespeichert“
    }
  }
  $effect(() => {
    const k = kontakt;
    const own = eigenesRufzeichen;
    untrack(() => {
      // Nichts Getipptes vom alten Rufzeichen mitnehmen.
      loginPw = "";
      loginPwFehler = "";
      funk.pathInput = null;
      void ladeKontakt(k, own);
    });
  });

  function loginSpeichern(): void {
    funk.error = "";
    funk.pathError = "";
    void changeSettings((s) => s, {
      radioLogin: { login_method: loginMethod, login_user: loginUser, own_call: eigenesRufzeichen },
      onError: (e) => (funk.error = e),
    });
  }

  async function loginPwSetzen(wert: string | null): Promise<void> {
    if (!kontakt) return;
    loginPwFehler = "";
    try {
      await setStationSecret(kontakt, "login", wert, eigenesRufzeichen);
      loginPwGespeichert = wert !== null;
      loginPw = "";
    } catch (e) {
      loginPwFehler = errText(e);
    }
  }

  // Hinweise des Backends beim Speichern des Funkwegs (z. B. Knoten-Kontakt nicht Typ Digi).
  let abmelden: (() => void) | null = null;
  onMount(() => {
    let weg = false;
    try {
      void onMailHints((h) => (hinweise = h)).then((u) => (weg ? u() : (abmelden = u)));
    } catch {
      // ohne Brücke (Tests)
    }
    return () => {
      weg = true;
      abmelden?.();
    };
  });

  // Aus den Weg-Knöpfen: zum Abschnitt springen und ihn fokussieren, Wunsch danach löschen.
  $effect(() => {
    const a = $mailAnchor;
    if (!a || !$settings) return;
    void tick().then(() => {
      const el = document.getElementById(a);
      if (!el) return;
      el.scrollIntoView?.({ block: "start" });
      el.focus();
      mailAnchor.set(null);
    });
  });

  /** Textfeld übernehmen (getrimmt), nur bei Änderung speichern. */
  function text(key: "host" | "user" | "home_bbs", el: HTMLInputElement): void {
    const v = key === "host" ? el.value.trim() : el.value.trim().toUpperCase();
    el.value = v;
    if (v !== mail[key]) aendern((m) => ({ ...m, [key]: v }));
  }

  function port(key: "pop3_port" | "smtp_port" | "nntp_port", el: HTMLInputElement): void {
    const v = clampPort(el.value);
    if (v === null) {
      el.value = String(mail[key]);
      return;
    }
    el.value = String(v);
    if (v !== mail[key]) aendern((m) => ({ ...m, [key]: v }));
  }

  function intervall(el: HTMLInputElement): void {
    const v = clampInterval(el.value);
    if (v === null) {
      el.value = String(mail.interval_min);
      return;
    }
    el.value = String(v);
    if (v !== mail.interval_min) aendern((m) => ({ ...m, interval_min: v }));
  }

  const ZEICHENSAETZE: MailCharset[] = ["latin1", "utf8", "cp437"];

  // ---- Passwort (Tresor, Art "mail", Schlüssel = effektiver Benutzer) ----
  let gespeichert = $state(false);
  let eingabe = $state("");
  let sichtbar = $state(false);
  let klartext = $state<string | null>(null);
  let bearbeiten = $state(true);
  let vaultFehler = $state("");
  let pwFehler = $state("");
  let pwLaeuft = $state(false);
  let vaultVoruebergehend = $derived(isTransientVaultError(vaultFehler));
  /** Bisheriger Benutzer mit gespeichertem Passwort, wenn der neue keins hat
   *  (Schlüssel im Tresor ist der Benutzer: es zieht nicht mit um). */
  let altBenutzer = $state("");
  let zuletzt: { user: string; gespeichert: boolean } | null = null;

  async function ladeStatus(user: string): Promise<void> {
    if (!user) return;
    try {
      const v = await vaultStatus(user);
      if (user !== benutzer) return;
      vaultFehler = "";
      gespeichert = v.mail === true;
      bearbeiten = !gespeichert;
      klartext = null;
      if (gespeichert) altBenutzer = "";
      else if (zuletzt && zuletzt.gespeichert && zuletzt.user !== user) altBenutzer = zuletzt.user;
      zuletzt = { user, gespeichert };
    } catch (e) {
      if (user !== benutzer) return;
      vaultFehler = errText(e);
    }
  }
  /** Rufzeichen, zu dem `zuletzt` gehört: der Hinweis auf den bisherigen Benutzer gilt nur innerhalb eines Rufzeichens. */
  let zuletztRufzeichen = "";
  // Neu laden, sobald sich der Benutzer (Tresor-Schlüssel) ändert.
  $effect(() => {
    const u = benutzer;
    const rz = eigenesRufzeichen;
    untrack(() => {
      if (rz !== zuletztRufzeichen) {
        // Anderes Rufzeichen: nie das Passwort eines anderen Rufzeichens vorschlagen.
        zuletzt = null;
        altBenutzer = "";
        zuletztRufzeichen = rz;
      }
      eingabe = "";
      klartext = null;
      void ladeStatus(u);
    });
  });
  onDestroy(() => {
    klartext = null;
    eingabe = "";
  });

  async function pwSpeichern(): Promise<void> {
    if (!eingabe || !benutzer || pwLaeuft) return;
    pwLaeuft = true;
    pwFehler = "";
    try {
      await setStationSecret(benutzer, "mail", eingabe);
      refreshMailStatus(eigenesRufzeichen);
      eingabe = "";
      sichtbar = false;
      gespeichert = true;
      bearbeiten = false;
      altBenutzer = "";
      zuletzt = { user: benutzer, gespeichert: true };
    } catch (e) {
      pwFehler = errText(e);
    } finally {
      pwLaeuft = false;
    }
  }

  async function pwEntfernen(): Promise<void> {
    if (!benutzer) return;
    pwFehler = "";
    try {
      await setStationSecret(benutzer, "mail", null);
      refreshMailStatus(eigenesRufzeichen);
      zuletzt = { user: benutzer, gespeichert: false };
      gespeichert = false;
      bearbeiten = true;
      klartext = null;
    } catch (e) {
      pwFehler = errText(e);
    }
  }

  async function pwZeigen(): Promise<void> {
    if (gespeichert && !bearbeiten) {
      if (klartext !== null) {
        klartext = null;
        return;
      }
      try {
        klartext = (await revealStationSecret(benutzer, "mail")) ?? "";
      } catch (e) {
        pwFehler = errText(e);
      }
    } else {
      sichtbar = !sichtbar;
    }
  }

  async function zuruecksetzen(): Promise<void> {
    if (!window.confirm($t("lg_vault_confirm"))) return;
    try {
      await resetVault();
      await ladeStatus(benutzer);
    } catch (e) {
      vaultFehler = errText(e);
    }
  }

  // ---- Verbindung prüfen ----
  let pruefung = $state<{ ok: boolean; text: string } | null>(null);
  let prueft = $state(false);
  async function pruefen(): Promise<void> {
    if (prueft) return;
    prueft = true;
    pruefung = null;
    try {
      const n = await mailCheckLogin(eigenesRufzeichen);
      pruefung = { ok: true, text: fill($t("ml_check_ok"), { n: String(n) }) };
    } catch (e) {
      pruefung = { ok: false, text: errText(e) };
    } finally {
      prueft = false;
    }
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_nav_mailboxes")}</h2>
  <p>{$t("ml_desc")}</p>
  {#if $settings && eigenesRufzeichen}
    <div class="callsel">
      <span>{$t("ml_call_label")}</span>
      {#if rufzeichenListe.length > 1}
        <select data-mailset-call aria-label={$t("ml_call_label")} value={eigenesRufzeichen} onchange={(e) => (wahl = e.currentTarget.value)}>
          {#each rufzeichenListe as c (c)}<option value={c}>{c}</option>{/each}
        </select>
      {:else}
        <strong class="mono" data-mailset-call>{eigenesRufzeichen}</strong>
      {/if}
    </div>
  {/if}
</div>

{#if $settings}
  <section class="msec" id="common">
    <h3 class="sec-h">{$t("ml_common")}</h3>
    <div class="form-grid">
    <label class="field"
      ><span>{$t("ml_user")}</span><input
        id="ml-user"
        type="text"
        class="mono"
        style="text-transform:uppercase"
        spellcheck="false"
        autocomplete="off"
        placeholder={eigenesRufzeichen}
        value={mail.user}
        onchange={(e) => text("user", e.currentTarget)}
      /><small>{$t("ml_user_hint")}</small></label
    >
    <label class="field"
      ><span>{$t("ml_home_bbs")}</span><input
        id="ml-home"
        type="text"
        class="mono"
        style="text-transform:uppercase"
        spellcheck="false"
        autocomplete="off"
        placeholder={abgeleitet}
        value={mail.home_bbs}
        onchange={(e) => text("home_bbs", e.currentTarget)}
      /><small>{$t("ml_home_bbs_hint")}</small></label
    >
    <label class="field"
      ><span>{$t("ml_charset")}</span><select
        id="ml-charset"
        value={mail.charset}
        onchange={(e) => aendern((m) => ({ ...m, charset: e.currentTarget.value as MailCharset }))}
        >{#each ZEICHENSAETZE as c (c)}<option value={c}>{$t(`ml_cs_${c}`)}</option>{/each}</select
      ><small>{$t("ml_charset_hint")}</small></label
    >
    </div>
  </section>

  <section class="msec" id="tcp" tabindex="-1">
    <h3 class="sec-h">{$t("ml_tcp_title")}</h3>
    <SwitchRow
      id="ml-tcp-on"
      title={$t("ml_tcp_switch")}
      sub={$t("ml_tcp_switch_sub")}
      checked={mail.tcp_enabled}
      onchange={(v) => aendern((m) => ({ ...m, tcp_enabled: v }))}
    />
    {#if tcpFehler}<p class="form-error" role="alert" data-error="tcp">{tcpFehler}</p>{/if}
    <div class="form-grid">
    <label class="field full"
      ><span>{$t("ml_host")}</span><input
        id="ml-host"
        type="text"
        class="mono"
        spellcheck="false"
        autocomplete="off"
        value={mail.host}
        onchange={(e) => text("host", e.currentTarget)}
      /><small>{$t("ml_host_hint")}</small></label
    >
    <label class="field"
      ><span>{$t("ml_pop3")}</span><input id="ml-pop3" type="number" class="mono" min="1" max="65535" value={mail.pop3_port} onchange={(e) => port("pop3_port", e.currentTarget)} /></label
    >
    <label class="field"
      ><span>{$t("ml_smtp")}</span><input id="ml-smtp" type="number" class="mono" min="1" max="65535" value={mail.smtp_port} onchange={(e) => port("smtp_port", e.currentTarget)} /></label
    >
    <label class="field"
      ><span>{$t("ml_nntp")}</span><input id="ml-nntp" type="number" class="mono" min="1" max="65535" value={mail.nntp_port} onchange={(e) => port("nntp_port", e.currentTarget)} /></label
    >
    <label class="field"
      ><span>{$t("ml_interval")}</span><input
        id="ml-interval"
        type="number"
        class="mono"
        min="0"
        max={MAIL_INTERVAL_MAX}
        value={mail.interval_min}
        onchange={(e) => intervall(e.currentTarget)}
      /><small>{fill($t("ml_interval_hint"), { min: String(MAIL_INTERVAL_MIN), max: String(MAIL_INTERVAL_MAX) })}</small></label
    >

    <div class="field full">
      <span>{$t("ml_password")}</span>
      {#if vaultFehler}
        <div class="form-error" role="alert">
          <p>{$t("lg_vault_title")}: {vaultFehler}</p>
          {#if !vaultVoruebergehend}<button type="button" id="ml-vault-reset" class="btn ghost" onclick={zuruecksetzen}>{$t("lg_vault_reset")}</button>{/if}
        </div>
      {/if}
      {#if !benutzer}
        <small>{$t("ml_pw_need_user")}</small>
      {:else if gespeichert && !bearbeiten}
        <div class="pw-row">
          {#if klartext !== null}<code class="mono">{klartext}</code>{:else}<span class="pw-state">●●●●●● {$t("lg_stored")}</span>{/if}
          <button type="button" id="ml-pw-eye" class="btn ghost" title={$t(klartext !== null ? "lg_hide" : "lg_show")} aria-label={$t(klartext !== null ? "lg_hide" : "lg_show")} onclick={pwZeigen}><Icon name="eye" small /></button>
          <button type="button" id="ml-pw-edit" class="btn ghost" onclick={() => ((bearbeiten = true), (klartext = null))}>{$t("lg_change")}</button>
          <button type="button" id="ml-pw-remove" class="btn ghost" onclick={pwEntfernen}>{$t("lg_remove")}</button>
        </div>
      {:else}
        <div class="pw-row">
          <input
            id="ml-pw"
            type={sichtbar ? "text" : "password"}
            class="mono"
            autocomplete="off"
            spellcheck="false"
            aria-label={$t("ml_password")}
            bind:value={eingabe}
            onkeydown={(e) => e.key === "Enter" && (e.preventDefault(), void pwSpeichern())}
          />
          <button type="button" id="ml-pw-eye" class="btn ghost" title={$t(sichtbar ? "lg_hide" : "lg_show")} aria-label={$t(sichtbar ? "lg_hide" : "lg_show")} onclick={pwZeigen}><Icon name="eye" small /></button>
          <button type="button" id="ml-pw-save" class="btn" disabled={!eingabe || pwLaeuft} onclick={pwSpeichern}>{$t("ml_pw_save")}</button>
          {#if gespeichert}<button type="button" class="btn ghost" onclick={() => ((bearbeiten = false), (eingabe = ""))}>{$t("cancel")}</button>{/if}
        </div>
      {/if}
      {#if benutzer && altBenutzer && !gespeichert}<p class="mhint warn" data-hint="old-user">{fill($t("ml_pw_old_user"), { user: benutzer, old: altBenutzer })}</p>{/if}
      {#if benutzer}<small>{fill($t("ml_password_hint"), { user: benutzer })}</small>{/if}
      {#if pwFehler}<p class="form-error" role="alert">{pwFehler}</p>{/if}
    </div>
    </div>
  <div class="actions">
    <button type="button" id="ml-check" class="btn" disabled={prueft || !mail.host.trim() || $mailState?.running === true} onclick={pruefen}
      ><Icon name="plug" small />{$t(prueft ? "ml_checking" : "ml_check")}</button
    >
    {#if pruefung}<span id="ml-check-result" class={pruefung.ok ? "ml-ok" : "ml-err"} role="status">{pruefung.text}</span>{/if}
  </div>
  </section>

  <section class="msec" id="radio" tabindex="-1">
    <h3 class="sec-h">{$t("ml_radio_title")}</h3>
    <SwitchRow
      id="ml-radio-on"
      title={$t("ml_radio_switch")}
      sub={$t("ml_radio_switch_sub")}
      checked={radio.enabled}
      onchange={(v) => funkAendern((r) => ({ ...r, enabled: v }))}
    />
    {#if funk.error}<p class="form-error" role="alert" data-error="radio">{funk.error}</p>{/if}
    <div class="form-grid">
      <label class="field"
        ><span>{$t("ml_radio_port")}</span><select id="ml-radio-port" disabled={ports.length === 0} value={portWahl} onchange={(e) => funkAendern((r) => ({ ...r, port: Number(e.currentTarget.value) }))}
          >{#each ports as p (p.id)}<option value={p.id}>{p.name}</option>{:else}<option value="0">{$t("ml_radio_port_none")}</option>{/each}</select
        >{#if ports.length === 0}<small class="mhint warn" data-hint="no-port">{fill($t("ml_radio_no_port"), { call: eigenesRufzeichen })}</small>{:else if portUngueltig}<small class="mhint warn" data-hint="port-invalid">{fill($t("ml_radio_port_invalid"), { call: eigenesRufzeichen })}</small>{/if}</label
      >
      <label class="field"
        ><span>{$t("ml_radio_box")}</span><input
          id="ml-radio-box"
          type="text"
          class="mono"
          style="text-transform:uppercase"
          spellcheck="false"
          autocomplete="off"
          value={radio.box_call}
          onchange={(e) => funk.target("box_call", radio.box_call, e.currentTarget)}
        /><small>{$t("ml_radio_box_hint")}</small></label
      >
      <label class="field full"
        ><span>{$t("ml_radio_via")}</span><input
          id="ml-radio-via"
          type="text"
          class="mono"
          spellcheck="false"
          autocomplete="off"
          aria-invalid={funk.pathError ? "true" : undefined}
          value={funk.pathInput ?? radio.via}
          onchange={(e) => funk.via(radio.via, e.currentTarget)}
        /><small>{$t("ml_radio_via_hint")}</small>
        {#if funk.pathError}<small class="form-error" role="alert" data-error="via">{funk.pathError}</small>{/if}
        {#each hinweise as h (h)}<small class="mhint warn" data-hint="via">{h}</small>{/each}</label
      >
      <label class="field"
        ><span>{$t("ml_radio_type")}</span><select id="ml-radio-type" value={radio.box_type} onchange={(e) => funkAendern((r) => ({ ...r, box_type: e.currentTarget.value as MailRadioSettings["box_type"] }))}
          ><option value="auto">{$t("ml_type_auto")}</option><option value="openbcm">{$t("ml_type_openbcm")}</option><option value="bpq">{$t("ml_type_bpq")}</option><option value="fbb">{$t("ml_type_fbb")}</option></select
        ></label
      >
      <label class="field"
        ><span>{$t("ml_radio_interval")}</span><input
          id="ml-radio-interval"
          type="number"
          class="mono"
          min="0"
          max={MAIL_INTERVAL_MAX}
          value={radio.interval_min}
          onchange={(e) => funk.interval(radio.interval_min, e.currentTarget)}
        /><small>{$t("ml_radio_interval_hint")}</small>
        {#if funk.raised}<small class="mhint warn" data-hint="radio-interval">{$t("ml_radio_interval_raised")}</small>{/if}</label
      >
      <label class="field"
        ><span>{$t("ml_radio_titles")}</span><input
          id="ml-radio-titles"
          type="number"
          class="mono"
          min={BOARD_TITLES_MIN}
          max={BOARD_TITLES_MAX}
          value={radio.board_titles}
          onchange={(e) => funkTitel(e.currentTarget)}
        /><small>{$t("ml_radio_titles_hint")}</small></label
      >

      <div class="field full">
        <span>{$t("ml_radio_login")}</span>
        <div class="pw-row">
          <select
            id="ml-radio-method"
            aria-label={$t("lg_method")}
            disabled={!kontakt || funk.busy}
            value={loginMethod}
            onchange={(e) => ((loginMethod = e.currentTarget.value as LoginMethod), loginSpeichern())}
            ><option value="none">{$t("lg_m_none")}</option><option value="password">{$t("lg_m_password")}</option><option value="numbers">{$t("lg_m_numbers")}</option></select
          >
          <input
            id="ml-radio-user"
            type="text"
            class="mono"
            spellcheck="false"
            autocomplete="off"
            aria-label={$t("ml_radio_user")}
            placeholder={$t("ml_radio_user")}
            disabled={!kontakt || funk.busy}
            value={loginUser}
            onchange={(e) => ((loginUser = e.currentTarget.value.trim()), loginSpeichern())}
          />
        </div>
        <div class="pw-row">
          <input
            id="ml-radio-pw"
            type="password"
            class="mono"
            autocomplete="off"
            spellcheck="false"
            aria-label={$t("ml_radio_pw")}
            placeholder={loginPwGespeichert ? "●●●●●●" : $t("ml_radio_pw")}
            disabled={!kontakt || funk.busy}
            bind:value={loginPw}
            onkeydown={(e) => e.key === "Enter" && (e.preventDefault(), loginPw && void loginPwSetzen(loginPw))}
          />
          <button type="button" id="ml-radio-pw-save" class="btn" disabled={!kontakt || funk.busy || !loginPw} onclick={() => loginPwSetzen(loginPw)}>{$t("ml_radio_pw_save")}</button>
          {#if loginPwGespeichert}
            <span class="pw-state">{$t("ml_radio_pw_stored")}</span>
            <button type="button" id="ml-radio-pw-remove" class="btn ghost" onclick={() => loginPwSetzen(null)}>{$t("lg_remove")}</button>
          {/if}
        </div>
        <small>{kontakt ? $t("ml_radio_login_hint") : $t("ml_radio_login_need_box")}</small>
        {#if loginPwFehler}<p class="form-error" role="alert">{loginPwFehler}</p>{/if}
      </div>
    </div>
  </section>
{/if}

<style>
  .callsel{display:flex; gap:8px; align-items:center; margin-top:8px}
  .msec{margin-bottom:22px}
  .msec:focus{outline:none}
  .sec-h{margin:0 0 8px; font-size:15px}
  .pw-row{display:flex; gap:6px; align-items:center}
  .pw-row input{flex:1; min-width:0}
  .pw-state{color:var(--muted)}
  .pw-row code{flex:1; min-width:0; overflow-wrap:anywhere}
  .actions{align-items:center}
  .ml-ok{color:var(--ok); font-size:13px}
  .ml-err{color:var(--err); font-size:13px; overflow-wrap:anywhere}
</style>
