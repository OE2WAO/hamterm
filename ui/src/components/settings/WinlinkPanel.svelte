<script lang="ts">
  // Optionen → Winlink: Konto je eigenem Rufzeichen (Telnet zum Winlink-Server, Packet oder Funkmodem über ein Gateway).
  import { errText } from "../../lib/engineText";
  import { onDestroy, tick, untrack } from "svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import Icon from "../Icon.svelte";
  import { engineText } from "../../lib/engineText";
  import { t, fill } from "../../lib/i18n";
  import {
    winlinkAbort,
    winlinkCheck,
    winlinkHasPassword,
    winlinkSetPassword,
    type Settings,
    type WinlinkModem,
    type WinlinkPacket,
    type WinlinkRoute,
    type WinlinkSettings,
  } from "../../lib/api";
  import {
    clampPort,
    mailAnchor,
    mailSettingsCall,
    radioPortChoice,
    radioPortInvalid,
    radioPorts,
  } from "../../lib/mail";
  import { callEntry, defaultCall, ownCallList } from "../../lib/ownCalls";
  import { RadioRouteForm } from "../../lib/radioRoute.svelte";
  import { EXT_MODEM_NAMES } from "../../lib/portStatus";
  import { routeNameKey, WINLINK_TEST_HOST, WINLINK_TEST_PORT, winlinkModemGatewayValid, winlinkTestMode } from "../../lib/winlink";
  import { changeSettings, settings } from "../../lib/stores";

  const PACKET_DEFAULTS: WinlinkPacket = { enabled: false, port: 0, gateway: "", via: "", interval_min: 0 };
  const MODEM_DEFAULTS: WinlinkModem = { enabled: false, port: 0, gateway: "", interval_min: 0 };
  const WL_DEFAULTS: WinlinkSettings = {
    enabled: false,
    call: "",
    host: "cms.winlink.org",
    port: 8772,
    interval_min: 0,
    prefer: "telnet",
    telnet_enabled: true,
    packet: PACKET_DEFAULTS,
    modem: MODEM_DEFAULTS,
  };
  const INTERVAL_MIN = 5;
  const INTERVAL_MAX = 1440;
  const WEGE: WinlinkRoute[] = ["telnet", "packet", "modem"];

  /** Gespeicherte Winlink-Werte mit Vorgaben ergänzt (auch die Abschnitte der Funkwege). */
  function mitVorgaben(w: Partial<WinlinkSettings> | undefined): WinlinkSettings {
    return { ...WL_DEFAULTS, ...(w ?? {}), packet: { ...PACKET_DEFAULTS, ...(w?.packet ?? {}) }, modem: { ...MODEM_DEFAULTS, ...(w?.modem ?? {}) } };
  }

  /** Testbetrieb: Host und Port fest (nur Anzeige, Gespeichertes bleibt), kein Funkweg. */
  const testbetrieb = winlinkTestMode();

  // Gewähltes Rufzeichen: vorgewählt aus den Weg-Knöpfen in MAIL (einmal verbraucht).
  let wahl = $state<string | null>(null);
  $effect(() => {
    const w = $mailSettingsCall;
    if (!w) return;
    wahl = w;
    mailSettingsCall.set(null);
  });
  let rufzeichenListe = $derived(ownCallList($settings));
  let eigenesRufzeichen = $derived.by(() => {
    const w = (wahl ?? "").toUpperCase();
    return w && rufzeichenListe.includes(w) ? w : defaultCall($settings).toUpperCase();
  });
  let wl = $derived<WinlinkSettings>(mitVorgaben(callEntry($settings, eigenesRufzeichen)?.winlink));
  /** Eigenes Rufzeichen ohne SSID (Platzhalter des Winlink-Rufzeichens). */
  let ohneSsid = $derived(eigenesRufzeichen.replace(/-\d+$/, ""));

  let fehler = $state("");

  /** Ändert die Winlink-Einstellungen des gewählten Rufzeichens (die der anderen bleiben unberührt); `true` = gespeichert. */
  function speichern(f: (w: WinlinkSettings) => WinlinkSettings, onError: (e: string) => void): Promise<boolean> {
    const ziel = eigenesRufzeichen;
    return changeSettings(
      (s: Settings) => {
        const e = callEntry(s, ziel);
        if (!e) return s;
        return { ...s, calls: s.calls.map((c) => (c === e ? { ...c, winlink: f(mitVorgaben(c.winlink)) } : c)) };
      },
      { onError },
    );
  }

  function aendern(f: (w: WinlinkSettings) => WinlinkSettings): void {
    fehler = "";
    void speichern(f, (e) => (fehler = e));
  }

  // ---- Packet (Weg über ein Gateway; Port, Weg und Intervall wie MAIL → Funk) ----
  let pk = $derived(wl.packet);
  /** Telnet-Weg an (fehlender Wert zählt als an). */
  let telnetAn = $derived(wl.telnet_enabled !== false);
  let freiePorts = $derived(radioPorts($settings, eigenesRufzeichen));
  /** Packet: ohne externe Modems (die gehören zum Weg „Funkmodem“). */
  let ports = $derived(freiePorts.filter((p) => p.kind?.type !== "external_modem"));
  let portUngueltig = $derived(radioPortInvalid(ports, pk.port));
  let portWahl = $derived(radioPortChoice(ports, pk.port));
  /** Eingabe und Fehler des Packet-Wegs (gemeinsam mit MAIL → Funk); alle Fehler übersetzt. */
  const packet = new RadioRouteForm<WinlinkPacket>({
    save: (f, onError) => {
      fehler = "";
      return speichern((w) => ({ ...w, packet: f(w.packet) }), onError);
    },
    switchText: engineText,
  });

  // ---- Funkmodem (externer Modem-Port; ohne Pfad) ----
  let md = $derived(wl.modem);
  let modemPorts = $derived(freiePorts.filter((p) => p.kind?.type === "external_modem"));
  let modemPortUngueltig = $derived(radioPortInvalid(modemPorts, md.port));
  let modemPortWahl = $derived(radioPortChoice(modemPorts, md.port));
  const modem = new RadioRouteForm<WinlinkModem>({
    save: (f, onError) => {
      fehler = "";
      return speichern((w) => ({ ...w, modem: f(w.modem) }), onError);
    },
    switchText: engineText,
  });
  /** Gateway prüft die Oberfläche selbst: das Backend entfernt Ungültiges beim Übernehmen nur still. */
  function modemGateway(el: HTMLInputElement): void {
    const v = el.value.trim().toUpperCase();
    if (v && !winlinkModemGatewayValid(v)) {
      el.value = md.gateway;
      modem.error = "";
      modem.pathError = engineText(`Ungültiges Rufzeichen „${v}“`, $t);
      return;
    }
    modem.pathError = "";
    modem.target("gateway", md.gateway, el);
  }

  /** Eingeschaltete Wege; „Bevorzugter Weg“ erst ab zweien. */
  let wegeAn = $derived([telnetAn, pk.enabled, md.enabled].filter(Boolean).length);

  // Aus den Weg-Knöpfen in MAIL: zum Abschnitt springen und ihn fokussieren, Wunsch danach löschen.
  $effect(() => {
    const a = $mailAnchor;
    if (!a || !a.startsWith("wl-") || !$settings) return;
    void tick().then(() => {
      const el = document.getElementById(a);
      if (!el) return;
      el.scrollIntoView?.({ block: "start" });
      el.focus();
      mailAnchor.set(null);
    });
  });

  function text(key: "call" | "host", el: HTMLInputElement): void {
    const v = key === "call" ? el.value.trim().toUpperCase() : el.value.trim();
    el.value = v;
    if (v !== wl[key]) aendern((w) => ({ ...w, [key]: v }));
  }

  function port(el: HTMLInputElement): void {
    const v = clampPort(el.value);
    if (v === null) {
      el.value = String(wl.port);
      return;
    }
    el.value = String(v);
    if (v !== wl.port) aendern((w) => ({ ...w, port: v }));
  }

  function intervall(el: HTMLInputElement): void {
    const n = Math.round(Number(el.value));
    if (!el.value.trim() || !Number.isFinite(n) || n < 0) {
      el.value = String(wl.interval_min);
      return;
    }
    const v = n === 0 ? 0 : Math.min(INTERVAL_MAX, Math.max(INTERVAL_MIN, n));
    el.value = String(v);
    if (v !== wl.interval_min) aendern((w) => ({ ...w, interval_min: v }));
  }

  // ---- Passwort (Tresor über das Backend) ----
  let gespeichert = $state(false);
  let eingabe = $state("");
  let vaultFehler = $state("");
  let pwFehler = $state("");
  let pwLaeuft = $state(false);

  async function ladeStatus(call: string): Promise<void> {
    try {
      const v = await winlinkHasPassword(call);
      if (call !== eigenesRufzeichen) return;
      vaultFehler = "";
      gespeichert = v;
    } catch (e) {
      if (call !== eigenesRufzeichen) return;
      // Tresor gesperrt/unlesbar: nicht als „kein Passwort“ ausgeben.
      gespeichert = false;
      vaultFehler = errText(e);
    }
  }
  $effect(() => {
    const c = eigenesRufzeichen;
    untrack(() => {
      eingabe = "";
      pwFehler = "";
      pruefung = { telnet: null, packet: null, modem: null };
      packet.reset();
      modem.reset();
      void ladeStatus(c);
    });
  });
  onDestroy(() => (eingabe = ""));

  async function pwSpeichern(): Promise<void> {
    if (!eingabe || pwLaeuft) return;
    pwLaeuft = true;
    pwFehler = "";
    try {
      await winlinkSetPassword(eigenesRufzeichen, eingabe);
      eingabe = "";
      gespeichert = true;
      vaultFehler = "";
    } catch (e) {
      pwFehler = errText(e);
    } finally {
      pwLaeuft = false;
    }
  }

  async function pwEntfernen(): Promise<void> {
    pwFehler = "";
    try {
      await winlinkSetPassword(eigenesRufzeichen, null);
      gespeichert = false;
    } catch (e) {
      pwFehler = errText(e);
    }
  }

  // ---- Konto prüfen (je Weg) ----
  let pruefung = $state<Record<WinlinkRoute, { ok: boolean; text: string } | null>>({ telnet: null, packet: null, modem: null });
  let prueft = $state<WinlinkRoute | null>(null);
  async function pruefen(weg: WinlinkRoute): Promise<void> {
    if (prueft) return;
    const call = eigenesRufzeichen;
    prueft = weg;
    pruefung[weg] = null;
    try {
      await winlinkCheck(call, weg);
      pruefung[weg] = { ok: true, text: $t("wl_check_ok") };
    } catch (e) {
      pruefung[weg] = { ok: false, text: errText(e) };
    } finally {
      prueft = null;
    }
  }

  function abbrechen(): void {
    const weg = prueft ?? "packet";
    winlinkAbort(eigenesRufzeichen).catch((e) => (pruefung[weg] = { ok: false, text: errText(e) }));
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_winlink")}</h2>
  <p>{$t(testbetrieb ? "wl_desc_test" : "wl_desc")}</p>
  <p class="mhint" data-hint="account">{$t("wl_need_account")}</p>
  {#if testbetrieb}<p class="mhint warn" data-hint="wl-test-mode">{$t("wl_test_mode_hint")}</p>{/if}
  {#if $settings && eigenesRufzeichen}
    <div class="callsel">
      <span>{$t("ml_call_label")}</span>
      {#if rufzeichenListe.length > 1}
        <select data-winlink-call aria-label={$t("ml_call_label")} value={eigenesRufzeichen} onchange={(e) => (wahl = e.currentTarget.value)}>
          {#each rufzeichenListe as c (c)}<option value={c}>{c}</option>{/each}
        </select>
      {:else}
        <strong class="mono" data-winlink-call>{eigenesRufzeichen}</strong>
      {/if}
    </div>
  {/if}
</div>

{#if $settings}
  <section class="msec">
    <SwitchRow id="wl-on" title={$t("wl_switch")} sub={$t("wl_switch_sub")} checked={wl.enabled} onchange={(v) => aendern((w) => ({ ...w, enabled: v }))} />
    {#if fehler}<p class="form-error" role="alert" data-error="winlink">{fehler}</p>{/if}
    <div class="form-grid">
      <label class="field"
        ><span>{$t("wl_call")}</span><input
          id="wl-call"
          type="text"
          class="mono"
          style="text-transform:uppercase"
          spellcheck="false"
          autocomplete="off"
          placeholder={ohneSsid}
          value={wl.call}
          onchange={(e) => text("call", e.currentTarget)}
        /><small>{$t("wl_call_hint")}</small></label
      >

      <div class="field full">
        <span>{$t("wl_password")}</span>
        {#if vaultFehler}<p class="form-error" role="alert" data-error="vault">{$t("lg_vault_title")}: {vaultFehler}</p>{/if}
        {#if gespeichert}
          <div class="pw-row">
            <span class="pw-state">●●●●●● {$t("lg_stored")}</span>
            <button type="button" id="wl-pw-remove" class="btn ghost" onclick={pwEntfernen}>{$t("lg_remove")}</button>
          </div>
        {:else}
          <div class="pw-row">
            <input
              id="wl-pw"
              type="password"
              class="mono"
              autocomplete="off"
              spellcheck="false"
              aria-label={$t("wl_password")}
              bind:value={eingabe}
              onkeydown={(e) => e.key === "Enter" && (e.preventDefault(), void pwSpeichern())}
            />
            <button type="button" id="wl-pw-save" class="btn" disabled={!eingabe || pwLaeuft} onclick={pwSpeichern}>{$t("ml_pw_save")}</button>
          </div>
        {/if}
        <small>{fill($t("wl_password_hint"), { call: wl.call || ohneSsid })}</small>
        {#if pwFehler}<p class="form-error" role="alert">{pwFehler}</p>{/if}
      </div>
      {#if !testbetrieb && wl.enabled && wegeAn >= 2}
        <label class="field"
          ><span>{$t("wl_prefer")}</span><select id="wl-prefer" value={wl.prefer} onchange={(e) => aendern((w) => ({ ...w, prefer: e.currentTarget.value as WinlinkRoute }))}
            >{#each WEGE as r (r)}<option value={r}>{$t(routeNameKey(r))}</option>{/each}</select
          ><small>{$t("wl_prefer_hint")}</small></label
        >
      {/if}
    </div>
  </section>

  {#if !wl.enabled}<p class="mhint" data-hint="wl-locked">{$t(testbetrieb ? "wl_locked_test" : "wl_locked")}</p>{/if}

  <section class="msec" id="wl-telnet" tabindex="-1">
    <h3 class="sec-h">{$t("wl_telnet_title")}</h3>
    <fieldset id="wl-telnet-fields" class="wl-fields" class:dim={!wl.enabled} disabled={!wl.enabled}>
    <SwitchRow id="wl-telnet-on" title={$t("wl_telnet_switch")} sub={$t("wl_telnet_switch_sub")} checked={telnetAn} onchange={(v) => aendern((w) => ({ ...w, telnet_enabled: v }))} />
    <div class="form-grid">
      <label class="field full"
        ><span>{$t("wl_host")}</span><input id="wl-host" type="text" class="mono" spellcheck="false" autocomplete="off" value={testbetrieb ? WINLINK_TEST_HOST : wl.host} disabled={testbetrieb} onchange={(e) => text("host", e.currentTarget)} />{#if !testbetrieb}<small>{$t("wl_host_hint")}</small>{/if}</label
      >
      <label class="field"
        ><span>{$t("wl_port")}</span><input id="wl-port" type="number" class="mono" min="1" max="65535" value={testbetrieb ? WINLINK_TEST_PORT : wl.port} disabled={testbetrieb} onchange={(e) => port(e.currentTarget)} /></label
      >
      <label class="field"
        ><span>{$t("wl_interval")}</span><input id="wl-interval" type="number" class="mono" min="0" max={INTERVAL_MAX} value={wl.interval_min} onchange={(e) => intervall(e.currentTarget)} /><small
          >{fill($t("wl_interval_hint"), { min: String(INTERVAL_MIN), max: String(INTERVAL_MAX) })}</small
        ></label
      >
    </div>
    <div class="actions">
      <button type="button" id="wl-check" class="btn" disabled={prueft !== null || !telnetAn} onclick={() => pruefen("telnet")}
        ><Icon name="plug" small />{$t(prueft === "telnet" ? "ml_checking" : "wl_check")}</button
      >
      {#if pruefung.telnet}<span id="wl-check-result" class={pruefung.telnet.ok ? "wl-ok" : "wl-err"} role="status">{pruefung.telnet.text}</span>{/if}
    </div>
    </fieldset>
  </section>

  {#if !testbetrieb}
  <section class="msec" id="wl-packet" tabindex="-1">
    <h3 class="sec-h">{$t("wl_packet_title")}</h3>
    <fieldset id="wl-packet-fields" class="wl-fields" class:dim={!wl.enabled} disabled={!wl.enabled}>
    <SwitchRow id="wl-packet-on" title={$t("wl_packet_switch")} sub={$t("wl_packet_switch_sub")} checked={pk.enabled} onchange={(v) => packet.change((p) => ({ ...p, enabled: v }))} />
    {#if packet.error}<p class="form-error" role="alert" data-error="wl-packet">{packet.error}</p>{/if}
    <div class="form-grid">
      <label class="field"
        ><span>{$t("ml_radio_port")}</span><select id="wl-packet-port" disabled={ports.length === 0} value={portWahl} onchange={(e) => packet.change((p) => ({ ...p, port: Number(e.currentTarget.value) }))}
          >{#each ports as p (p.id)}<option value={p.id}>{p.name}</option>{:else}<option value="0">{$t("ml_radio_port_none")}</option>{/each}</select
        >{#if ports.length === 0}<small class="mhint warn" data-hint="wl-no-port">{fill($t(modemPorts.length > 0 ? "wl_packet_only_modem" : "ml_radio_no_port"), { call: eigenesRufzeichen })}</small>{:else if portUngueltig}<small
            class="mhint warn"
            data-hint="wl-port-invalid">{fill($t("ml_radio_port_invalid"), { call: eigenesRufzeichen })}</small
          >{/if}</label
      >
      <label class="field"
        ><span>{$t("wl_packet_gateway")}</span><input
          id="wl-packet-gateway"
          type="text"
          class="mono"
          style="text-transform:uppercase"
          spellcheck="false"
          autocomplete="off"
          value={pk.gateway}
          onchange={(e) => packet.target("gateway", pk.gateway, e.currentTarget)}
        /><small>{$t("wl_packet_gateway_hint")}</small></label
      >
      <label class="field full"
        ><span>{$t("ml_radio_via")}</span><input
          id="wl-packet-via"
          type="text"
          class="mono"
          spellcheck="false"
          autocomplete="off"
          aria-invalid={packet.pathError ? "true" : undefined}
          value={packet.pathInput ?? pk.via}
          onchange={(e) => packet.via(pk.via, e.currentTarget)}
        /><small>{$t("wl_packet_via_hint")}</small>
        {#if packet.pathError}<small class="form-error" role="alert" data-error="wl-via">{packet.pathError}</small>{/if}</label
      >
      <label class="field"
        ><span>{$t("wl_interval")}</span><input
          id="wl-packet-interval"
          type="number"
          class="mono"
          min="0"
          max={INTERVAL_MAX}
          value={pk.interval_min}
          onchange={(e) => packet.interval(pk.interval_min, e.currentTarget)}
        /><small>{$t("wl_packet_interval_hint")}</small>
        {#if packet.raised}<small class="mhint warn" data-hint="wl-packet-interval">{$t("ml_radio_interval_raised")}</small>{/if}</label
      >
    </div>
    <div class="actions">
      <button type="button" id="wl-packet-check" class="btn" disabled={prueft !== null || !pk.enabled} onclick={() => pruefen("packet")}
        ><Icon name="plug" small />{$t(prueft === "packet" ? "ml_checking" : "wl_check")}</button
      >
      {#if prueft === "packet"}<button type="button" id="wl-packet-abort" class="btn ghost" onclick={abbrechen}>{$t("mail_radio_abort")}</button>{/if}
      {#if pruefung.packet}<span id="wl-packet-check-result" class={pruefung.packet.ok ? "wl-ok" : "wl-err"} role="status">{pruefung.packet.text}</span>{/if}
    </div>
    </fieldset>
  </section>
  <section class="msec" id="wl-modem" tabindex="-1">
    <h3 class="sec-h">{$t("wl_modem_title")}</h3>
    <fieldset id="wl-modem-fields" class="wl-fields" class:dim={!wl.enabled} disabled={!wl.enabled}>
    <SwitchRow id="wl-modem-on" title={$t("wl_modem_use")} sub={$t("wl_modem_use_sub")} checked={md.enabled} onchange={(v) => modem.change((m) => ({ ...m, enabled: v }))} />
    {#if modem.error}<p class="form-error" role="alert" data-error="wl-modem">{modem.error}</p>{/if}
    <div class="form-grid">
      <label class="field"
        ><span>{$t("wl_modem_port")}</span><select id="wl-modem-port" disabled={modemPorts.length === 0} value={modemPortWahl} onchange={(e) => modem.change((m) => ({ ...m, port: Number(e.currentTarget.value) }))}
          >{#each modemPorts as p (p.id)}<option value={p.id}>{p.name}{p.kind?.type === "external_modem" ? ` (${EXT_MODEM_NAMES[p.kind.modem]})` : ""}</option>{:else}<option value="0">{$t("ml_radio_port_none")}</option>{/each}</select
        >{#if modemPorts.length === 0}<small class="mhint warn" data-hint="wl-modem-no-port">{$t("wl_modem_no_port")}</small>{:else if modemPortUngueltig}<small
            class="mhint warn"
            data-hint="wl-modem-port-invalid">{fill($t("ml_radio_port_invalid"), { call: eigenesRufzeichen })}</small
          >{/if}</label
      >
      <label class="field"
        ><span>{$t("wl_modem_gateway")}</span><input
          id="wl-modem-gateway"
          type="text"
          class="mono"
          style="text-transform:uppercase"
          spellcheck="false"
          autocomplete="off"
          aria-invalid={modem.pathError ? "true" : undefined}
          value={md.gateway}
          onchange={(e) => modemGateway(e.currentTarget)}
        /><small>{$t("wl_modem_gateway_hint")}</small>
        {#if modem.pathError}<small class="form-error" role="alert" data-error="wl-modem-gateway">{modem.pathError}</small>{/if}</label
      >
      <label class="field"
        ><span>{$t("wl_interval")}</span><input
          id="wl-modem-interval"
          type="number"
          class="mono"
          min="0"
          max={INTERVAL_MAX}
          value={md.interval_min}
          onchange={(e) => modem.interval(md.interval_min, e.currentTarget)}
        /><small>{$t("wl_packet_interval_hint")}</small>
        {#if modem.raised}<small class="mhint warn" data-hint="wl-modem-interval">{$t("ml_radio_interval_raised")}</small>{/if}</label
      >
    </div>
    <div class="actions">
      <button type="button" id="wl-modem-check" class="btn" disabled={prueft !== null || !md.enabled} onclick={() => pruefen("modem")}
        ><Icon name="plug" small />{$t(prueft === "modem" ? "ml_checking" : "wl_check")}</button
      >
      {#if prueft === "modem"}<button type="button" id="wl-modem-abort" class="btn ghost" onclick={abbrechen}>{$t("mail_radio_abort")}</button>{/if}
      <small class="mhint" data-hint="wl-modem-check">{$t("wl_modem_check_hint")}</small>
      {#if pruefung.modem}<span id="wl-modem-check-result" class={pruefung.modem.ok ? "wl-ok" : "wl-err"} role="status">{pruefung.modem.text}</span>{/if}
    </div>
    </fieldset>
  </section>
  {/if}
{/if}

<style>
  .callsel{display:flex; gap:8px; align-items:center; margin-top:8px}
  .msec{margin-bottom:22px}
  .msec:focus{outline:none}
  .sec-h{margin:0 0 8px; font-size:15px}
  .pw-row{display:flex; gap:6px; align-items:center}
  .pw-row input{flex:1; min-width:0}
  .pw-state{color:var(--muted)}
  .wl-fields{border:0; padding:0; margin:0; min-width:0}
  .wl-fields.dim{opacity:.5}
  .actions{align-items:center}
  .wl-ok{color:var(--ok); font-size:13px}
  .wl-err{color:var(--err); font-size:13px; overflow-wrap:anywhere}
</style>
