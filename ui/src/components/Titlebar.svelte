<script lang="ts">
  import DropMenu from "./DropMenu.svelte";
  import HelpButton from "./HelpButton.svelte";
  import Icon from "./Icon.svelte";
  import PortPill from "./PortPill.svelte";
  import { fill, t, lang, LANGS, type Lang } from "../lib/i18n";
  import { changeSettings, normalizeTheme, ports, settings, settingsPanel, view } from "../lib/stores";
  import type { AcceptMode, PortSettings } from "../lib/api";
  import { appVersion, NO_VERSION } from "../lib/version";
  import { updateStatus } from "../lib/update";
  import { emergencyOn } from "../lib/emergency";
  import { portOn, portReconnecting } from "../lib/portStatus";
  import { portsFit } from "../lib/portsFit";
  import { viewPage } from "../lib/help";
  import { monitorTab } from "../lib/trace";
  import { tick } from "svelte";

  const themes = ["system", "light", "dark"] as const;

  let theme = $derived(normalizeTheme($settings?.ui.theme ?? "system"));
  let themeTitel = $derived(`${$t("theme_title")}: ${$t("theme_" + theme)}`);

  // Speichern, Reihenfolge und Zurücksetzen bei Fehler: zentral in `changeSettings`.
  let sprachKnopf: HTMLButtonElement | undefined = $state();
  let sprachOffen = $state(false);
  let aktuell = $derived(LANGS.find((x) => x.id === $lang) ?? LANGS[0]);

  function sprache(l: Lang): void {
    sprachOffen = false;
    void changeSettings((s) => ({ ...s, ui: { ...s.ui, lang: l } }));
  }

  // Verfügbarkeit = Einstellung „Eingehende Verbindungen“.
  const VERFUEGBAR: { v: AcceptMode; key: string; icon: string; cls: string }[] = [
    { v: "all", key: "avail_online", icon: "avail-online", cls: "av-online" },
    { v: "known", key: "avail_private", icon: "avail-private", cls: "av-private" },
    { v: "none", key: "avail_dnd", icon: "avail-dnd", cls: "av-dnd" },
  ];
  let modus = $derived(VERFUEGBAR.find((a) => a.v === ($settings?.incoming.accept ?? "all")) ?? VERFUEGBAR[0]);
  let rufKnopf: HTMLButtonElement | undefined = $state();
  let rufOffen = $state(false);

  function verfuegbar(v: AcceptMode): void {
    rufOffen = false;
    void changeSettings((s) => ({ ...s, incoming: { ...s.incoming, accept: v } }));
  }

  function einstellungen(): void {
    rufOffen = false;
    settingsPanel.set("station");
    view.set("settings");
  }

  // Notfallfunktionen an: Hinweis „EMCOM Modus“ neben dem Namen; Klick führt zum Schalter.
  let notfall = $derived(emergencyOn($settings));
  function notfallOeffnen(): void {
    settingsPanel.set("advanced");
    view.set("settings");
  }

  // Neue Version: ruhiger Hinweis neben dem Namen; Neuerungen und Knöpfe stehen in „Über hamterm“.
  let neueVersion = $derived($updateStatus?.newer && !$updateStatus.skipped ? $updateStatus.newer.version : null);
  function updateOeffnen(): void {
    settingsPanel.set("about");
    view.set("settings");
  }

  // Ports: so viele, wie in die Leiste passen; der Rest unter „+N“ (Breiten der Ports gemerkt,
  // solange sie sichtbar waren, damit ein ausgeblendeter Port beim Verbreitern zurückkommt).
  const GAP = 12;
  const PLUS_W = 64;
  let portListe = $derived($settings?.ports ?? []);
  let box: HTMLDivElement | undefined = $state();
  let anzahl = $state(Number.MAX_SAFE_INTEGER);
  const breiten = new Map<number, number>();
  let sichtbar = $derived(portListe.slice(0, anzahl));
  let versteckt = $derived(portListe.slice(anzahl));
  let mehrKnopf: HTMLButtonElement | undefined = $state();
  let mehrOffen = $state(false);

  function messen(): void {
    if (!box) return;
    for (const el of box.querySelectorAll<HTMLElement>("[data-port-w]")) {
      if (el.offsetWidth > 0) breiten.set(Number(el.dataset.portW), el.offsetWidth);
    }
    const plus = mehrKnopf?.offsetWidth || PLUS_W;
    // Unbekannte Breite (nie sichtbar gewesen): grob nach dem Namen.
    const w = portListe.map((p) => breiten.get(p.id) ?? 40 + p.name.length * 7);
    const neu = portsFit(w, box.clientWidth, plus, GAP);
    if (neu !== anzahl) anzahl = neu;
    if (!versteckt.length) mehrOffen = false;
  }
  $effect(() => {
    void portListe;
    void $ports;
    void tick().then(messen);
  });
  $effect(() => {
    if (!box || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => messen());
    ro.observe(box);
    return () => ro.disconnect();
  });

  /** Schlechtester Zustand der Ports unter „+N“ (Punkt am Knopf). */
  function zustand(p: PortSettings): number {
    if (!portOn(p)) return 0;
    const st = $ports[p.id];
    if (st === "Up") return 1;
    return st && portReconnecting(st) ? 2 : 3;
  }
  let mehrKlasse = $derived(["off", "", "warn", "err"][Math.max(0, ...versteckt.map(zustand))] ?? "off");

  function portsEinrichten(): void {
    mehrOffen = false;
    settingsPanel.set("ports");
    view.set("settings");
  }

  function naechstesTheme(): void {
    const n = themes[(themes.indexOf(theme) + 1) % themes.length];
    void changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: n } }));
  }
</script>

<header class="titlebar">
  <div class="brand"><Icon name="logo" />{$t("app_name")}<small>{$appVersion === NO_VERSION ? NO_VERSION : `v${$appVersion}`}</small></div>
  {#if notfall}
    <button type="button" class="emcom" data-testid="emcom" title="{$t('emcom_title')}: {$t('emcom_sub')}" onclick={notfallOeffnen}>
      <span class="emcom-1"><Icon name="shield-alert" small />{$t("emcom_title")}</span>
      <span class="emcom-2">{$t("emcom_sub")}</span>
    </button>
  {/if}
  {#if neueVersion}
    {@const titel = fill($t("upd_available"), { version: neueVersion })}
    <button type="button" class="pill btn-pill tb-update" data-testid="update-pill" title={titel} aria-label={titel} onclick={updateOeffnen}
      ><Icon name="sync" small />{fill($t("upd_pill"), { version: neueVersion })}</button
    >
  {/if}
  <div class="tb-ports" bind:this={box}>
    {#if $settings && portListe.length}
      <!-- Ein Eintrag je Port; die Adresse nur, solange es genau einen gibt. -->
      {#each sichtbar as p (p.id)}
        <div class="tb-port-w" data-port-w={p.id}><PortPill port={p} adresse={portListe.length === 1} /></div>
      {/each}
      {#if versteckt.length}
        <button
          type="button"
          class="pill tb-port btn-pill tb-more"
          data-testid="tb-more"
          title={$t("tb_more_ports")}
          aria-haspopup="menu"
          aria-expanded={mehrOffen}
          bind:this={mehrKnopf}
          onclick={() => (mehrOffen = !mehrOffen)}><span class="live {mehrKlasse}"></span>+{versteckt.length}<Icon name="chevron-down" small /></button
        >
      {/if}
    {:else}
      <span class="pill tb-port" title={$t("port_title")}><span class="live off"></span><span>{$t("port_none")}</span></span>
    {/if}
  </div>
  {#if mehrOffen && mehrKnopf && versteckt.length}
    <DropMenu anchor={mehrKnopf} label={$t("tb_more_ports")} onclose={() => (mehrOffen = false)}>
      <div class="cm-sec">{$t("tb_more_ports")}</div>
      {#each versteckt as p (p.id)}
        <PortPill port={p} row />
      {/each}
      <div class="cm-sep" role="separator"></div>
      <button type="button" role="menuitem" data-action="ports-setup" onclick={portsEinrichten}><Icon name="gear" small />{$t("tb_ports_setup")}</button>
    </DropMenu>
  {/if}
  <button
    type="button"
    class="pill tb-call btn-pill"
    title={`${$t("avail_title")}: ${$t(modus.key)}`}
    aria-haspopup="menu"
    aria-expanded={rufOffen}
    data-avail={modus.v}
    disabled={!$settings}
    bind:this={rufKnopf}
    onclick={() => (rufOffen = !rufOffen)}
  >
    <span class="{modus.cls} av-icon" data-avail-icon={modus.v}><Icon name={modus.icon} small /></span><span data-avail-word>{$t(modus.key)}</span><Icon
      name="chevron-down"
      small
    />
  </button>
  {#if rufOffen && rufKnopf}
    <DropMenu anchor={rufKnopf} label={$t("avail_title")} onclose={() => (rufOffen = false)}>
      <div class="cm-sec">{$t("avail_title")}</div>
      {#each VERFUEGBAR as a (a.v)}
        <button
          type="button"
          role="menuitemradio"
          aria-checked={modus.v === a.v}
          data-avail-item={a.v}
          onclick={() => verfuegbar(a.v)}
          ><span class={a.cls}><Icon name={a.icon} small /></span>{$t(a.key)}{#if modus.v === a.v}<span class="cm-tick"
              ><Icon name="check" small /></span
            >{/if}</button
        >
      {/each}
      <div class="cm-sep" role="separator"></div>
      <button type="button" role="menuitem" data-action="open-settings" onclick={einstellungen}
        ><Icon name="gear" small />{$t("avail_settings")}</button
      >
    </DropMenu>
  {/if}
  <button
    type="button"
    class="pill btn-pill tb-lang"
    title={`${$t("lang_group")}: ${aktuell.name}`}
    aria-label={`${$t("lang_group")}: ${aktuell.name}`}
    aria-haspopup="menu"
    aria-expanded={sprachOffen}
    data-lang-current={aktuell.id}
    disabled={!$settings}
    bind:this={sprachKnopf}
    onclick={() => (sprachOffen = !sprachOffen)}
  >
    <Icon name="lang" small /><span>{aktuell.short}</span><Icon name="chevron-down" small />
  </button>
  {#if sprachOffen && sprachKnopf}
    <DropMenu anchor={sprachKnopf} label={$t("lang_group")} onclose={() => (sprachOffen = false)}>
      <div class="cm-sec">{$t("lang_group")}</div>
      {#each LANGS as l (l.id)}
        <button type="button" role="menuitemradio" aria-checked={$lang === l.id} data-lang-item={l.id} lang={l.id} onclick={() => sprache(l.id)}
          ><span class="lang-short">{l.short}</span>{l.name}{#if $lang === l.id}<span class="cm-tick"><Icon name="check" small /></span>{/if}</button
        >
      {/each}
    </DropMenu>
  {/if}
  <button type="button" class="icon-btn" title={themeTitel} aria-label={$t("theme_title")} onclick={naechstesTheme}>
    <Icon name={theme === "light" ? "light" : theme === "dark" ? "dark" : "auto"} />
  </button>
  <HelpButton page={viewPage($view, $settingsPanel, $monitorTab !== null)} />
</header>
