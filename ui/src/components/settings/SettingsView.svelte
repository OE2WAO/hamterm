<script lang="ts">
  import Icon from "../Icon.svelte";
  import StationPanel from "./StationPanel.svelte";
  import PortsPanel from "./PortsPanel.svelte";
  import AppearancePanel from "./AppearancePanel.svelte";
  import TerminalPanel from "./TerminalPanel.svelte";
  import MonitorPanel from "./MonitorPanel.svelte";
  import NotifyPanel from "./NotifyPanel.svelte";
  import TextsPanel from "./TextsPanel.svelte";
  import IncomingPanel from "./IncomingPanel.svelte";
  import MailPanel from "./MailPanel.svelte";
  import WinlinkPanel from "./WinlinkPanel.svelte";
  import AprsPanel from "./AprsPanel.svelte";
  import AprsConnPanel from "./AprsConnPanel.svelte";
  import AprsFilterPanel from "./AprsFilterPanel.svelte";
  import MapPanel from "./MapPanel.svelte";
  import TransferPanel from "./TransferPanel.svelte";
  import AdvancedPanel from "./AdvancedPanel.svelte";
  import LanguagePanel from "./LanguagePanel.svelte";
  import BackupPanel from "./BackupPanel.svelte";
  import DiagnosticsPanel from "./DiagnosticsPanel.svelte";
  import AboutPanel from "./AboutPanel.svelte";
  import { t } from "../../lib/i18n";
  import { settings, settingsPanel, type SettingsPanel } from "../../lib/stores";
  import { winlinkAllowed } from "../../lib/winlink";

  type Item = { id: SettingsPanel; icon: string; label: string };
  type Group = { id: string; label: string; items: Item[] };
  // Hauptmenüs in der Reihenfolge der Seitenleiste; ein Hauptmenü mit nur
  // einem Bereich (Monitor, Über hamterm) ist selbst anklickbar.
  const GROUPS: Group[] = [
    {
      id: "station",
      label: "set_station",
      items: [
        { id: "station", icon: "user", label: "set_nav_callsign" },
        { id: "ports", icon: "net", label: "set_ports" },
        { id: "incoming", icon: "inbox", label: "set_incoming" },
      ],
    },
    {
      id: "terminal",
      label: "set_terminal",
      items: [
        { id: "terminal", icon: "term", label: "set_nav_display" },
        { id: "texts", icon: "doc", label: "set_texts" },
        { id: "transfer", icon: "clip", label: "set_transfer" },
      ],
    },
    { id: "monitor", label: "set_monitor", items: [{ id: "monitor", icon: "wave", label: "set_monitor" }] },
    {
      id: "mail",
      label: "set_mail",
      items: [
        { id: "mail", icon: "mail", label: "set_nav_mailboxes" },
        { id: "winlink", icon: "mail", label: "set_winlink" },
      ],
    },
    {
      id: "aprs",
      label: "set_aprs",
      items: [
        { id: "aprs", icon: "map", label: "set_nav_general" },
        { id: "aprs_conn", icon: "plug", label: "set_aprs_conn" },
        { id: "aprs_filter", icon: "filter", label: "set_aprs_filter" },
        { id: "map", icon: "map", label: "set_map" },
      ],
    },
    {
      id: "program",
      label: "set_program",
      items: [
        { id: "appearance", icon: "palette", label: "set_appearance" },
        { id: "language", icon: "lang", label: "set_language" },
        { id: "notify", icon: "bell", label: "set_notify" },
        { id: "advanced", icon: "gear", label: "set_advanced" },
        { id: "backup", icon: "doc", label: "set_backup" },
        { id: "diagnostics", icon: "wave", label: "set_diagnostics" },
      ],
    },
    { id: "about", label: "set_about", items: [{ id: "about", icon: "logo", label: "set_about" }] },
  ];
  // Winlink erscheint nur, wenn die Freigabe (Notfallfunktionen) an ist.
  let groups = $derived(
    GROUPS.map((g) => ({ ...g, items: g.items.filter((p) => p.id !== "winlink" || winlinkAllowed($settings)) })),
  );
  // Schließt die Freigabe, während Winlink offen ist: zurück zu Station.
  $effect(() => {
    if ($settings && $settingsPanel === "winlink" && !winlinkAllowed($settings)) settingsPanel.set("station");
  });
</script>

<section class="view settings-view" data-view="settings">
  <nav class="subnav" aria-label={$t("nav_settings")}>
    <div class="eyebrow">{$t("nav_settings")}</div>
    {#each groups as g (g.id)}
      {#if g.items.length === 1 && g.items[0].label === g.label}
        {@const p = g.items[0]}
        <button
          type="button"
          class="fbtn sn-hbtn"
          data-panel={p.id}
          aria-current={$settingsPanel === p.id}
          onclick={() => settingsPanel.set(p.id)}><span>{$t(g.label)}</span></button
        >
      {:else}
        <div class="sn-h" data-group={g.id}>{$t(g.label)}</div>
        {#each g.items as p (p.id)}
          <button
            type="button"
            class="fbtn sn-sub"
            data-panel={p.id}
            aria-current={$settingsPanel === p.id}
            onclick={() => settingsPanel.set(p.id)}><Icon name={p.icon} small /><span>{$t(p.label)}</span></button
          >
        {/each}
      {/if}
    {/each}
  </nav>
  <div class="panel">
    {#if $settingsPanel === "about"}
      <AboutPanel />
    {:else if $settings}
      {#if $settingsPanel === "station"}
        <StationPanel />
      {:else if $settingsPanel === "ports"}
        <PortsPanel />
      {:else if $settingsPanel === "appearance"}
        <AppearancePanel />
      {:else if $settingsPanel === "terminal"}
        <TerminalPanel />
      {:else if $settingsPanel === "monitor"}
        <MonitorPanel />
      {:else if $settingsPanel === "notify"}
        <NotifyPanel />
      {:else if $settingsPanel === "texts"}
        <TextsPanel />
      {:else if $settingsPanel === "incoming"}
        <IncomingPanel />
      {:else if $settingsPanel === "mail"}
        <MailPanel />
      {:else if $settingsPanel === "winlink" && winlinkAllowed($settings)}
        <WinlinkPanel />
      {:else if $settingsPanel === "aprs"}
        <AprsPanel />
      {:else if $settingsPanel === "aprs_conn"}
        <AprsConnPanel />
      {:else if $settingsPanel === "aprs_filter"}
        <AprsFilterPanel />
      {:else if $settingsPanel === "map"}
        <MapPanel />
      {:else if $settingsPanel === "transfer"}
        <TransferPanel />
      {:else if $settingsPanel === "advanced"}
        <AdvancedPanel />
      {:else if $settingsPanel === "language"}
        <LanguagePanel />
      {:else if $settingsPanel === "backup"}
        <BackupPanel />
      {:else if $settingsPanel === "diagnostics"}
        <DiagnosticsPanel />
      {/if}
    {/if}
  </div>
</section>
