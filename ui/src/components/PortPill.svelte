<script lang="ts">
  import { errText } from "../lib/engineText";
  import DropMenu from "./DropMenu.svelte";
  import Icon from "./Icon.svelte";
  import { fill, t } from "../lib/i18n";
  import {
    changeSettings,
    clock,
    lastError,
    lastRx,
    portAudio,
    portDevices,
    portExtModem,
    ports,
    sessions,
    settings,
    settingsPanel,
    view,
  } from "../lib/stores";
  import { retryPort, type PortSettings } from "../lib/api";
  import {
    agoText,
    channelPorts,
    deviceText,
    extModemText,
    modemOffReason,
    openSessionsOn,
    portAddress,
    portCallsText,
    portDetail as detailText,
    portFailed,
    portLabel as labelText,
    portOn,
    portReconnecting,
    rxQuiet,
    soundBase,
    tncText,
  } from "../lib/portStatus";

  // Ein Port in der Titelleiste; `adresse` zeigt Host:Port bzw. das Gerät neben dem Namen.
  // Klick öffnet ein Menü: Neu verbinden, Aus-/Einschalten, Port-Einstellungen.
  // Bei Soundkarte und weiterem Modem startet beides den ganzen Kanal neu: Sind dort
  // Verbindungen offen, fragt der erste Klick nach, erst der zweite führt es aus.
  // `row`: als Zeile in der Liste „+N“ der Titelleiste (Ports, die nicht mehr in die Leiste passen).
  let { port, adresse = false, row = false }: { port: PortSettings; adresse?: boolean; row?: boolean } = $props();

  let an = $derived(portOn(port));
  let status = $derived(an ? $ports[port.id] : "Off");
  let neu = $derived(portReconnecting(status));
  let failed = $derived(portFailed(status));
  let rx = $derived($lastRx[port.id]);
  // AXUDP ohne Empfang: hohler grüner Punkt (bereit, aber von der Gegenstelle kam nichts).
  let ruhig = $derived(rxQuiet(port.kind, status, rx, $clock));
  let klasse = $derived(
    !status || status === "Off" ? "off" : status === "Up" ? (ruhig ? "idle" : "") : neu ? "warn" : "err",
  );
  let rxText = $derived(
    status === "Up" ? (rx === undefined ? $t("port_no_rx") : fill($t("port_last_rx"), { ago: agoText($clock - rx) })) : "",
  );
  let ziel = $derived(portAddress(port.kind));
  // Gerätemeldung beim Einschalten (TH-D74/D75) und die TNC-Parameter, die hamterm sendet.
  let geraet = $derived(an ? deviceText($portDevices[port.id], $t) : "");
  let tnc = $derived(tncText(port.kind, $t));
  // Externes Modem: Gegenstelle, Bandbreite, Kanal, Sendepuffer.
  let modemZeile = $derived(
    an && status === "Up" && port.kind.type === "external_modem" && $portExtModem[port.id]
      ? extModemText($portExtModem[port.id], $t)
      : "",
  );
  // Soundkarte: Der Punkt ist rot, solange der Port sendet (kein Text: er verschöbe die Leiste).
  let sendet = $derived(an && status === "Up" && $portAudio[port.id]?.tx === true);
  let rufzeichen = $derived(portCallsText($settings, port.id, $t));
  let detail = $derived(status && status !== "Up" && status !== "Off" ? detailText(status, $t) : ziel);
  // Weiteres Modem an, aber der Kanal läuft nicht (Grundport aus oder fehlt): der Grund.
  let grundAus = $derived(modemOffReason(port, $settings?.ports ?? [], $t));
  let titel = $derived(
    `${port.name}: ${grundAus ? `${$t("port_off")} – ${grundAus}` : an ? detail : $t("port_off")}${sendet ? ` · ${$t("port_tx")}` : ""}${rxText ? ` · ${rxText}` : ""} – ${$t("port_menu_title")}`,
  );
  /**
   * Offene Verbindungen auf dem Soundkanal des Ports, wenn dort mehrere Modems laufen
   * (sonst 0: keine Rückfrage, wie bei anderen Port-Arten).
   */
  let kanalOffen = $derived.by(() => {
    if (soundBase(port) === null) return 0;
    const kanal = channelPorts(port, $settings?.ports ?? []);
    return kanal.length > 1 ? openSessionsOn(kanal, $sessions) : 0;
  });

  let knopf: HTMLButtonElement | undefined = $state();
  let offen = $state(false);
  /** Aktion, die nach der Rückfrage ein zweiter Klick ausführt. */
  let rueckfrage = $state<"reconnect" | "toggle" | null>(null);
  $effect(() => {
    if (!offen) rueckfrage = null;
  });
  let warnung = $derived(
    rueckfrage === null
      ? ""
      : fill($t(kanalOffen === 1 ? "po_warn_channel_one" : "po_warn_channel_many"), { n: String(kanalOffen) }),
  );

  /** `true`, wenn erst nachgefragt wird (Verbindungen auf dem Kanal offen, noch nicht bestätigt). */
  function erstFragen(aktion: "reconnect" | "toggle"): boolean {
    if (kanalOffen > 0 && rueckfrage !== aktion) {
      rueckfrage = aktion;
      return true;
    }
    return false;
  }

  function neuVerbinden(): void {
    if (erstFragen("reconnect")) return;
    offen = false;
    retryPort(port.id).catch((e) => lastError.set(errText(e)));
  }

  function umschalten(): void {
    if (erstFragen("toggle")) return;
    offen = false;
    const wert = !an;
    void changeSettings((s) => ({
      ...s,
      ports: s.ports.map((p) => (p.id === port.id ? { ...p, enabled: wert } : p)),
    }));
  }

  function einstellungen(): void {
    offen = false;
    settingsPanel.set("ports");
    view.set("settings");
  }
</script>

{#if row}
  <button
    type="button"
    role="menuitem"
    class="tb-port-row"
    class:is-off={!an}
    title={titel}
    aria-haspopup="menu"
    aria-expanded={offen}
    data-port={port.id}
    bind:this={knopf}
    onclick={() => (offen = !offen)}
  >
    <span class="live {klasse}" class:tx={sendet}></span><span>{port.name}</span><span class="tb-row-st">{status ? labelText(status, $t) : ""}</span>
  </button>
{:else}
<button
  type="button"
  class="pill tb-port btn-pill"
  class:retry={failed}
  class:is-off={!an}
  title={titel}
  aria-haspopup="menu"
  aria-expanded={offen}
  data-port={port.id}
  bind:this={knopf}
  onclick={() => (offen = !offen)}
>
  <span class="live {klasse}" class:tx={sendet} data-tx={sendet ? "" : undefined}></span>
  <span>{port.name}</span>
  {#if adresse && !failed}<span class="mono" style="font-weight:400;color:var(--muted)">{ziel}</span>{/if}
  <!-- Ausgeschaltet: nur der graue Punkt (Text im Tooltip). -->
  {#if an && (failed || neu) && status}<span>{labelText(status, $t)}</span>{/if}
  {#if failed}<span class="retry-txt">{$t("port_retry")}</span>{/if}
</button>
{/if}

{#if offen && knopf}
  <DropMenu anchor={knopf} label={port.name} onclose={() => (offen = false)}>
    <div class="cm-call">{port.name} · {ziel}</div>
    <div class="cm-info" data-info="calls">{rufzeichen}</div>
    {#if geraet}<div class="cm-info" data-info="device" title={$t("port_dev_title")}>{geraet}</div>{/if}
    {#if modemZeile}<div class="cm-info" data-info="modem">{modemZeile}</div>{/if}
    {#if tnc}<div class="cm-info" data-info="tnc">{tnc}</div>{/if}
    {#if warnung}<div class="cm-info" style="color:var(--err)" role="alert" data-warn>{warnung}</div>{/if}
    <button type="button" role="menuitem" data-action="port-reconnect" disabled={!an} onclick={neuVerbinden}
      ><Icon name="repeat" small />{rueckfrage === "reconnect" ? $t("po_warn_confirm") : $t("port_reconnect")}</button
    >
    <button type="button" role="menuitem" data-action="port-toggle" onclick={umschalten}
      ><Icon name="power" small />{rueckfrage === "toggle"
        ? $t("po_warn_confirm")
        : an
          ? $t("port_disable")
          : $t("port_enable")}</button
    >
    <div class="cm-sep" role="separator"></div>
    <button type="button" role="menuitem" data-action="port-settings" onclick={einstellungen}
      ><Icon name="gear" small />{$t("port_settings")}</button
    >
  </DropMenu>
{/if}
