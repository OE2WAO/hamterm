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

  // Reihenfolge wie im Mockup; Mail (Phase 3) nach den eingehenden Verbindungen.
  const PANELS: { id: SettingsPanel; icon: string; label: string }[] = [
    { id: "station", icon: "user", label: "set_station" },
    { id: "ports", icon: "net", label: "set_ports" },
    { id: "appearance", icon: "palette", label: "set_appearance" },
    { id: "terminal", icon: "term", label: "set_terminal" },
    { id: "monitor", icon: "wave", label: "set_monitor" },
    { id: "notify", icon: "bell", label: "set_notify" },
    { id: "texts", icon: "doc", label: "set_texts" },
    { id: "incoming", icon: "inbox", label: "set_incoming" },
    { id: "mail", icon: "mail", label: "set_mail" },
    { id: "winlink", icon: "mail", label: "set_winlink" },
    { id: "aprs", icon: "map", label: "set_aprs" },
    { id: "map", icon: "map", label: "set_map" },
    { id: "transfer", icon: "clip", label: "set_transfer" },
    { id: "language", icon: "lang", label: "set_language" },
    { id: "advanced", icon: "gear", label: "set_advanced" },
    { id: "backup", icon: "doc", label: "set_backup" },
    { id: "diagnostics", icon: "wave", label: "set_diagnostics" },
    { id: "about", icon: "logo", label: "set_about" },
  ];
  // Winlink erscheint nur, wenn die Freigabe (Notfallfunktionen) an ist.
  let panels = $derived(PANELS.filter((p) => p.id !== "winlink" || winlinkAllowed($settings)));
  // Schließt die Freigabe, während Winlink offen ist: zurück zu Station.
  $effect(() => {
    if ($settings && $settingsPanel === "winlink" && !winlinkAllowed($settings)) settingsPanel.set("station");
  });
</script>

<section class="view settings-view" data-view="settings">
  <nav class="subnav" aria-label={$t("nav_settings")}>
    <div class="eyebrow">{$t("nav_settings")}</div>
    {#each panels as p (p.id)}
      <button
        type="button"
        class="fbtn"
        data-panel={p.id}
        aria-current={$settingsPanel === p.id}
        onclick={() => settingsPanel.set(p.id)}><Icon name={p.icon} small /><span>{$t(p.label)}</span></button
      >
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
