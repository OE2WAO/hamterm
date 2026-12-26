<script lang="ts">
  // Weg-Knöpfe über der Ordnerliste der Mail-Ansicht (wie die Port-Knöpfe der Titelleiste:
  // Klick öffnet ein Menü). PR-Box: TCP/Funk; Winlink: Telnet/Packet/Funkmodem, gleiche Bedienung.
  // Der Punkt ist fest, ohne Animation: Zustand steht in Klasse und Tooltip.
  import { engineText, errText } from "../../lib/engineText";
  import DropMenu from "../DropMenu.svelte";
  import Icon from "../Icon.svelte";
  import { t } from "../../lib/i18n";
  import {
    mailRouteSetEnabled,
    mailSyncNow,
    winlinkAbort,
    winlinkSyncNow,
    type MailAccount,
    type MailRoute,
    type RouteStatus,
    type WinlinkRoute,
  } from "../../lib/api";
  import { mailAnchor, mailCall, mailSettings, mailSettingsCall, mailState, refreshWinlinkStatus, winlinkStates } from "../../lib/mail";
  import { routeNameKey, winlinkModemOn, winlinkPacketOn, winlinkTelnetOn, winlinkTestMode } from "../../lib/winlink";
  import { callEntry } from "../../lib/ownCalls";
  import { EXT_MODEM_NAMES } from "../../lib/portStatus";
  import { changeSettings, lastError, loadSettings, portExtModem, settings, settingsPanel, view } from "../../lib/stores";

  type Weg = MailRoute | WinlinkRoute;

  let { account = "prbox" }: { account?: MailAccount } = $props();
  let winlink = $derived(account === "winlink");

  let wege = $derived<Weg[]>(winlink ? (winlinkTestMode() ? ["telnet"] : ["telnet", "packet", "modem"]) : ["tcp", "radio"]);

  let m = $derived(mailSettings($settings, $mailCall));
  let wl = $derived(callEntry($settings, $mailCall)?.winlink);
  let wlStand = $derived($winlinkStates[$mailCall.trim().toUpperCase()] ?? null);
  // Ohne Statusereignis (noch nicht geladen) aus den Einstellungen ableiten.
  let stand = $derived<Record<Weg, RouteStatus>>({
    tcp: $mailState?.tcp ?? { configured: m.host.trim() !== "", enabled: m.tcp_enabled, state: "idle", detail: null },
    radio: $mailState?.radio ?? { configured: m.radio.box_call.trim() !== "", enabled: m.radio.enabled, state: "idle", detail: null },
    // Ein/Aus der Winlink-Wege immer aus den Einstellungen: ein Klick im Menü wirkt sofort,
    // nicht erst mit dem nächsten Stand vom Backend.
    telnet: {
      ...(wlStand?.routes.telnet ?? {
        // Testbetrieb: Server fest vorgegeben, also immer eingerichtet.
        configured: winlinkTestMode() || ((wl?.host ?? "").trim() !== "" && (wl?.port ?? 0) !== 0),
        state: "idle" as const,
        detail: null,
      }),
      enabled: winlinkTelnetOn($settings, $mailCall),
    },
    packet: {
      ...(wlStand?.routes.packet ?? {
        configured: (wl?.packet?.gateway ?? "").trim() !== "",
        state: "idle" as const,
        detail: null,
      }),
      enabled: winlinkPacketOn($settings, $mailCall),
    },
    modem: {
      ...(wlStand?.routes.modem ?? {
        configured: (wl?.modem?.port ?? 0) !== 0 && (wl?.modem?.gateway ?? "").trim() !== "",
        state: "idle" as const,
        detail: null,
      }),
      enabled: winlinkModemOn($settings, $mailCall),
    },
  });
  /** Funkmodem verbunden: Modemart und Bandbreite (`PortExtModem`) neben dem Weg; sonst leer. */
  let modemInfo = $derived.by(() => {
    if (!winlink || stand.modem.state !== "running") return "";
    const port = $settings?.ports.find((p) => p.id === wl?.modem?.port);
    if (port?.kind?.type !== "external_modem") return "";
    const live = $portExtModem[port.id];
    if (!live?.remote) return "";
    const name = EXT_MODEM_NAMES[port.kind.modem];
    return live.bandwidth ? `${name} · ${live.bandwidth} Hz` : name;
  });
  /** Winlink: ein Abgleich läuft (gleich über welchen Weg): kein zweiter. */
  let wlLaeuft = $derived(winlink && wlStand?.running === true);

  let offen = $state<Weg | null>(null);
  let knoepfe = $state<Partial<Record<Weg, HTMLButtonElement>>>({});

  /** Anzeigeklasse: aus/nicht eingerichtet → `route-off`, sonst nach Zustand. */
  function klasse(r: RouteStatus): string {
    return !r.configured || !r.enabled ? "route-off" : `route-${r.state}`;
  }

  function titel(w: Weg, r: RouteStatus): string {
    const name = $t(routeNameKey(w));
    let z: string;
    if (!r.configured) z = $t("mail_route_unset");
    else if (!r.enabled) z = $t("mail_route_off");
    else if (r.state === "running") z = $t("mail_route_running");
    else if (r.state === "failed") z = r.detail ? engineText(r.detail, $t) : $t("mail_route_failed");
    else z = $t(`mail_route_${r.state}`);
    return `${name}: ${z}`;
  }

  /** Eingeschaltet laut Schalter (Winlink: „… nutzen“, auch wenn Winlink aus ist). */
  function an(w: Weg): boolean {
    if (w === "telnet") return wl?.telnet_enabled !== false;
    if (w === "modem") return wl?.modem?.enabled === true;
    return w === "packet" ? wl?.packet?.enabled === true : stand[w].enabled;
  }

  /** Winlink-Weg im Eintrag des Rufzeichens ein- oder ausschalten (wie in OPTIONEN → Winlink). */
  function wlWegSetzen(w: WinlinkRoute, on: boolean): void {
    const call = $mailCall;
    void changeSettings(
      (s) => {
        const e = callEntry(s, call);
        if (!e?.winlink) return s;
        const neu = w === "telnet" ? { ...e.winlink, telnet_enabled: on } : { ...e.winlink, [w]: { ...e.winlink[w], enabled: on } };
        return { ...s, calls: s.calls.map((c) => (c === e ? { ...c, winlink: neu } : c)) };
      },
      { onError: (e) => lastError.set(e) },
    ).then((ok) => {
      // Zustand und Meldung des Wegs (z. B. „aus“) neu vom Backend.
      if (ok) refreshWinlinkStatus(call);
    });
  }

  function umschalten(w: Weg): void {
    offen = null;
    const on = !an(w);
    if (w === "telnet" || w === "packet" || w === "modem") {
      wlWegSetzen(w, on);
      return;
    }
    mailRouteSetEnabled($mailCall, w as MailRoute, on)
      .then((s) => loadSettings(s))
      .catch((e) => lastError.set(errText(e)));
  }

  function abgleichen(w: Weg): void {
    offen = null;
    const lauf = winlink ? winlinkSyncNow($mailCall, w as WinlinkRoute) : mailSyncNow($mailCall, w as MailRoute);
    lauf.catch((e) => lastError.set(errText(e)));
  }

  function abbrechen(): void {
    offen = null;
    winlinkAbort($mailCall).catch((e) => lastError.set(errText(e)));
  }

  function einstellungen(w: Weg): void {
    offen = null;
    mailAnchor.set(w === "telnet" || w === "packet" || w === "modem" ? `wl-${w}` : w);
    mailSettingsCall.set($mailCall);
    settingsPanel.set(winlink ? "winlink" : "mail");
    view.set("settings");
  }
</script>

<div class="routes" role="group" aria-label={$t(winlink ? "mail_route_aria_winlink" : "mail_route_aria")}>
  {#each wege as w (w)}
    {@const r = stand[w]}
    <button
      type="button"
      class="route-btn {klasse(r)}"
      data-route={w}
      title={titel(w, r)}
      aria-haspopup="menu"
      aria-expanded={offen === w}
      bind:this={knoepfe[w]}
      onclick={() => (offen = offen === w ? null : w)}
    >
      {#if klasse(r) !== "route-off"}<span class="route-dot"></span>{/if}<span>{$t(routeNameKey(w))}</span>
    </button>
  {/each}
  {#if modemInfo}<span class="route-info" data-route-info="modem">{modemInfo}</span>{/if}
</div>

{#if offen && knoepfe[offen]}
  {@const w = offen}
  {@const r = stand[w]}
  <DropMenu anchor={knoepfe[w]!} label={$t(routeNameKey(w))} onclose={() => (offen = null)}>
    {#if r.configured}
      <button type="button" role="menuitem" data-action="toggle" onclick={() => umschalten(w)}
        ><Icon name="power" small />{an(w) ? $t("mail_route_disable") : $t("mail_route_enable")}</button
      >
      {#if (w === "packet" || w === "modem") && r.state === "running"}
        <button type="button" role="menuitem" data-action="abort" onclick={abbrechen}><Icon name="x" small />{$t("mail_radio_abort")}</button>
      {:else}
        <button type="button" role="menuitem" data-action="sync" disabled={!r.enabled || wlLaeuft} onclick={() => abgleichen(w)}
          ><Icon name="repeat" small />{$t(`mail_route_sync_${w}`)}</button
        >
      {/if}
      <div class="cm-sep" role="separator"></div>
    {/if}
    <button type="button" role="menuitem" data-action="settings" onclick={() => einstellungen(w)}
      ><Icon name="gear" small />{$t("mail_route_settings")}</button
    >
  </DropMenu>
{/if}

<style>
  /* Modemart/Bandbreite als eigene Zeile unter den Knöpfen: die Ordnerspalte ist schmal. */
  .routes{flex-wrap:wrap}
  .route-info{flex-basis:100%; text-align:right; color:var(--muted); font-size:12px}
</style>
