<script lang="ts">
  import DropMenu from "./DropMenu.svelte";
  import Icon from "./Icon.svelte";
  import PortPill from "./PortPill.svelte";
  import { t, lang, LANGS, type Lang } from "../lib/i18n";
  import { changeSettings, normalizeTheme, settings, settingsPanel, view } from "../lib/stores";
  import type { AcceptMode } from "../lib/api";
  import { appVersion, NO_VERSION } from "../lib/version";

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

  function naechstesTheme(): void {
    const n = themes[(themes.indexOf(theme) + 1) % themes.length];
    void changeSettings((s) => ({ ...s, ui: { ...s.ui, theme: n } }));
  }
</script>

<header class="titlebar">
  <div class="brand"><Icon name="logo" />{$t("app_name")}<small>{$appVersion === NO_VERSION ? NO_VERSION : `v${$appVersion}`}</small></div>
  <div class="tb-spacer"></div>
  {#if $settings && $settings.ports.length}
    <!-- Ein Eintrag je Port; die Adresse nur, solange es genau einen gibt. -->
    {#each $settings.ports as p (p.id)}
      <PortPill port={p} adresse={$settings.ports.length === 1} />
    {/each}
  {:else}
    <span class="pill tb-port" title={$t("port_title")}><span class="live off"></span><span>{$t("port_none")}</span></span>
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
</header>
